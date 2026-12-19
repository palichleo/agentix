import { spawn, type ChildProcess } from 'node:child_process'
import { randomBytes } from 'node:crypto'
import { delimiter } from 'node:path'
import { createInterface } from 'node:readline'
import type { Execution, Job, StepProvider, StepRequest, TextGenerationProvider } from '#core'
import { LocalHttp, record } from '#transport'
import { LocalChatProvider, type LlamaPreset } from './chat.js'

export interface LlamaProfile {
  server: string
  file: string
  mmproj?: string
  id: string
  preset?: LlamaPreset
  cudaRuntimeDir?: string
  contextTokens: number
  outputTokens: number
  requiredMib: number
}

// [CPU prefix, cumulative primary GPU savings in MiB]. Each additional
// IQ3_XXS expert block here weighs 1176 MiB. Keep some headroom for CUDA.
function pairPlacements(vision: boolean) {
  return vision ? [[13, 0], [14, 1024], [15, 2048]] as const : [[9, 0], [10, 1024], [11, 2048]] as const
}

// These switches belong to the installed llama.cpp build. Never forward arbitrary
// command lines or inherit sampling settings from an unrelated OpenCode session.
export function llamaArguments(profile: LlamaProfile, cpuMoe?: number, draft = 2, vision = false): string[] {
  const { file, id, contextTokens } = profile
  if (vision && !profile.mmproj) throw new Error('Projecteur visuel absent')
  const common = [
    '--model', file, '--alias', id, '--host', '127.0.0.1', '--port', '0',
    '--offline', '--no-ui', '--no-agent', '--no-slots', ...(vision ? ['--mmproj', profile.mmproj!, '--image-max-tokens', '1536'] : ['--no-mmproj']),
    '--fit', 'off',
    '--parallel', '1', '--ctx-size', String(contextTokens), '--cache-ram', '0',
  ]
  if (profile.preset === 'nemochonk-iq3') {
    const placements = pairPlacements(vision)
    const layers = cpuMoe ?? placements[0][0]
    if (!placements.some(([count]) => count === layers)) throw new Error('Placement des experts invalide')
    return [
      ...common, '--device', 'CUDA0,CUDA1', '--split-mode', 'layer', '--tensor-split', '29,13',
      '--gpu-layers', 'all', '--n-cpu-moe', String(layers),
      '--flash-attn', 'on', '--batch-size', '1024', '--ubatch-size', '512',
      '--jinja', '--reasoning-format', 'deepseek', ...(vision ? ['--mmproj-device', 'CUDA0'] : []),
    ]
  }
  common.push('--device', 'CUDA0', '--split-mode', 'none')
  if (profile.preset !== 'qwen4-opencode') return [...common, '--gpu-layers', 'all', '--reasoning', 'off']
  cpuMoe ??= 32
  if (!Number.isInteger(draft) || draft < 0 || draft > 4 || !Number.isInteger(cpuMoe) || cpuMoe < 0 || cpuMoe > 40) {
    throw new Error('Placement ou compteur MTP invalide')
  }
  return [
    ...common, '--gpu-layers', '99', '--n-cpu-moe', String(cpuMoe),
    '--override-tensor', 'per_layer_token_embd=CPU', '--flash-attn', 'on',
    '--cache-type-k', 'q8_0', '--cache-type-v', 'q8_0',
    '--batch-size', '4096', '--ubatch-size', '2048',
    '--jinja', '--reasoning-format', 'deepseek', '--no-reasoning-preserve',
    '--temp', '1.0', '--top-p', '0.95', '--top-k', '20', '--min-p', '0',
    ...(draft ? ['--spec-type', 'draft-mtp', '--spec-draft-n-max', String(draft)] : []),
  ]
}

function environment(devices: string[], key: string, runtime?: string): NodeJS.ProcessEnv {
  const env: NodeJS.ProcessEnv = { CUDA_VISIBLE_DEVICES: devices.join(','), LLAMA_API_KEY: key }
  for (const name of ['PATH', 'SystemRoot', 'ProgramFiles', 'WINDIR', 'TEMP', 'TMP', 'TMPDIR', 'LANG']) {
    if (process.env[name] !== undefined) env[name] = process.env[name]
  }
  if (runtime) env['PATH'] = [runtime, env['PATH']].filter(Boolean).join(delimiter)
  return env
}

export class LlamaServer implements TextGenerationProvider, StepProvider {
  readonly engine = 'llama.cpp'
  private child: ChildProcess | undefined
  private closed: Promise<void> | undefined
  private provider: LocalChatProvider | undefined
  private http: LocalHttp | undefined
  private readonly lifetime = new AbortController()

  constructor(readonly profile: LlamaProfile) {}

  // The desktop serializes requests. Clear the attachment at the end of each turn.
  private attachment: string | undefined
  get vision() { return !!this.attachment }
  setImage(image: unknown) {
    if (image == null) { this.attachment = undefined; return }
    if (!this.profile.mmproj || typeof image !== 'string' || image.length > 4_194_304
      || !/^data:image\/jpeg;base64,\/9j\/[A-Za-z0-9+/]+={0,2}$/.test(image)) throw new Error('Image JPEG locale invalide')
    this.attachment = image
  }

  get experts() { return this.profile.preset === 'qwen4-opencode' ? this.profile : undefined }
  get pair() {
    if (this.profile.preset !== 'nemochonk-iq3') return undefined
    const placements = pairPlacements(this.vision)
    return { secondaryMib: 10000, placements: this.profile.requiredMib === 22100 ? placements : [placements[0]] }
  }

  async start(uuid: string | [string, string], interrupt: AbortSignal, cpuMoe?: number, draft?: number): Promise<void> {
    if (this.child || this.lifetime.signal.aborted) throw new Error('Serveur déjà utilisé')
    const devices = typeof uuid === 'string' ? [uuid] : uuid
    if (devices.length !== (this.pair ? 2 : 1) || new Set(devices.map(s => s.toLowerCase())).size !== devices.length
      || devices.some(s => !/^GPU-[0-9a-f-]{36}$/i.test(s))) throw new Error('Identifiant NVIDIA invalide')
    interrupt.throwIfAborted()
    const { server, id, preset } = this.profile
    const key = randomBytes(32).toString('hex')
    const child = spawn(server, llamaArguments(this.profile, cpuMoe, draft, this.vision),
      { windowsHide: true, env: environment(devices, key, this.profile.cudaRuntimeDir), stdio: ['ignore', 'pipe', 'pipe'] })
    this.child = child
    const kill = () => { if (child.exitCode === null && child.signalCode === null) child.kill() }
    process.once('exit', kill)
    const unavailable = () => this.lifetime.abort(new Error('Serveur llama.cpp arrêté'))
    child.once('error', () => this.lifetime.abort(new Error('Exécutable llama.cpp inaccessible')))
    child.once('exit', unavailable)
    this.closed = new Promise(resolve => child.once('close', () => {
      process.off('exit', kill)
      unavailable()
      resolve()
    }))
    const signal = AbortSignal.any([interrupt, this.lifetime.signal, AbortSignal.timeout(preset ? 300_000 : 120_000)])
    try {
      // The OS binds the port in the child. Never attach to a pre-existing endpoint.
      const origin = await new Promise<string>((resolve, reject) => {
        const abort = () => reject(signal.reason)
        signal.addEventListener('abort', abort, { once: true })
        const listening = (line: string) => {
          const match = /listening on http:\/\/(?:127\.0\.0\.1|localhost):(\d{1,5})\s*$/.exec(line)
          if (match) {
            signal.removeEventListener('abort', abort)
            resolve('http://127.0.0.1:' + match[1])
          }
        }
        for (const input of [child.stdout, child.stderr]) {
          createInterface({ input, crlfDelay: Infinity }).on('line', listening)
        }
      })
      const http = new LocalHttp(origin, 'Bearer ' + key)
      const health = record(await http.get('/health', signal))
      if (health['status'] !== 'ok') throw new Error('Serveur llama.cpp indisponible')
      const data = record(await http.get('/v1/models', signal))['data']
      if (!Array.isArray(data) || data.length !== 1 || record(data[0])['id'] !== id) {
        throw new Error('Modèle chargé différent du profil demandé')
      }
      signal.throwIfAborted()
      this.provider = new LocalChatProvider(origin, key, preset ? 900_000 : 120_000, preset)
      this.http = http
    } catch (error) {
      await this.stop()
      throw error
    }
  }

  // Only for explicit calibration. No conversation, tools or persistent memory.
  async measure(interrupt: AbortSignal): Promise<number[]> {
    const http = this.http
    if (!http || !this.experts || this.profile.contextTokens < 4608) throw new Error('Profil MTP indisponible')
    const signal = AbortSignal.any([interrupt, this.lifetime.signal, AbortSignal.timeout(300_000)])
    const tokenize = async (content: string) => {
      const { tokens } = record(await http.post('/tokenize', { content }, signal))
      if (!Array.isArray(tokens) || !tokens.every(Number.isSafeInteger)) throw new Error('Tokenisation invalide')
      return tokens as number[]
    }
    const prefix = await tokenize(Array.from({ length: 256 }, (_, i) =>
      'pub fn check_' + i + '(a: u32, b: u32) -> Option<u32> { a.checked_add(b)?.checked_mul(71) }').join('\n'))
    const samples: number[] = []
    for (const question of [
      'Explique en français les risques de débordement en Rust et propose des solutions détaillées avec des exemples.',
      'Write a Rust module for managing a concurrent task queue with cancellation and tests. Include full source code.',
    ]) {
      const end = await tokenize('\nQuestion: ' + question + '\nAnswer:\n')
      const prompt = prefix.slice(0, 4096 - end.length).concat(end)
      if (prompt.length !== 4096) throw new Error('Contexte de mesure invalide')
      const response = record(await http.post('/completion', {
        prompt, n_predict: 512, ignore_eos: true, seed: 42, cache_prompt: true,
      }, signal))
      const timing = record(response['timings'])
      const ms = timing['predicted_ms']
      if (timing['predicted_n'] !== 512 || typeof ms !== 'number' || !Number.isFinite(ms) || ms <= 0) {
        throw new Error('Mesure de génération incomplète')
      }
      samples.push(ms)
    }
    return samples
  }

  async countTokens(content: string, interrupt: AbortSignal): Promise<number> {
    if (!this.http) throw new Error('Serveur absent')
    const signal = AbortSignal.any([interrupt, this.lifetime.signal, AbortSignal.timeout(30000)])
    const { tokens } = record(await this.http.post('/tokenize', { content, add_special: false, parse_special: false }, signal))
    if (!Array.isArray(tokens)) throw new Error('Tokenisation invalide')
    return tokens.length
  }

  async step(request: StepRequest, execution: Execution) {
    if (!this.provider || request.model !== this.profile.id) throw new Error('Atelier local indisponible')
    const signal = AbortSignal.any([execution.signal, this.lifetime.signal])
    return this.provider.step(request, { ...execution, signal }, this.attachment)
  }

  async generate(job: Job, execution: Execution) {
    if (!this.provider || job.model.id !== this.profile.id) throw new Error('Modèle local indisponible')
    const signal = AbortSignal.any([execution.signal, this.lifetime.signal])
    signal.throwIfAborted()
    return this.provider.generate(job, { ...execution, signal }, this.attachment)
  }

  async stop(): Promise<void> {
    this.http = undefined
    this.provider = undefined
    const child = this.child
    if (!child) return
    this.child = undefined
    if (child.exitCode === null && child.signalCode === null) child.kill()
    const timeout = setTimeout(() => child.kill('SIGKILL'), 3000)
    try { await this.closed } finally { clearTimeout(timeout) }
  }
}
