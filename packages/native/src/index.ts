import { execFile, spawn, type ChildProcessWithoutNullStreams } from 'node:child_process'
import { once } from 'node:events'
import { createInterface } from 'node:readline'
import { fileURLToPath } from 'node:url'
import { promisify } from 'node:util'
import type { AssistantEvent, Category, Component, Generation, Job, Journal, Memory, Model, ModelRegistry, Permission, Planner, ThinkingMode } from '#core'

const binary = fileURLToPath(new URL('../../../target/debug/assistant-native' +
  (process.platform === 'win32' ? '.exe' : ''), import.meta.url))

// Do not inherit provider credentials or the CLI configuration in native processes.
function nativeEnvironment(): NodeJS.ProcessEnv {
  const env: NodeJS.ProcessEnv = {}
  // NVML needs ProgramFiles to find the driver on Windows.
  for (const key of ['PATH', 'SystemRoot', 'ProgramFiles', 'TEMP', 'TMP', 'TMPDIR', 'LANG']) {
    if (process.env[key] !== undefined) env[key] = process.env[key]
  }
  return env
}

interface Pending {
  resolve: (value: unknown) => void
  reject: (error: Error) => void
  timer: NodeJS.Timeout
}

export class NativeEngine implements Planner, Journal, ModelRegistry, Component {
  private child: ChildProcessWithoutNullStreams | undefined
  private readonly pending = new Map<number, Pending>()
  private sequence = 0

  constructor(private readonly initial: readonly Model[] = [], private readonly path = ':memory:') {}

  async start(): Promise<void> {
    if (this.child) throw new Error('Moteur déjà lancé')
    const child = spawn(binary, [], { windowsHide: true, stdio: 'pipe', env: nativeEnvironment() })
    this.child = child
    const fail = (error: Error) => {
      if (this.child !== child) return
      this.child = undefined
      child.kill()
      for (const entry of this.pending.values()) {
        clearTimeout(entry.timer)
        entry.reject(error)
      }
      this.pending.clear()
    }
    child.stderr.resume()
    child.once('error', fail)
    child.stdin.on('error', fail)
    child.once('close', () => fail(new Error('Moteur Rust arrêté')))
    createInterface({ input: child.stdout }).on('line', line => {
      try {
        const response = JSON.parse(line) as { id: number, error?: string, result?: unknown }
        const entry = this.pending.get(response.id)
        if (!entry) throw new Error(response.error ?? 'Réponse native inattendue')
        this.pending.delete(response.id)
        clearTimeout(entry.timer)
        if (response.error) entry.reject(new Error(response.error))
        else entry.resolve(response.result)
      } catch { fail(new Error('Protocole Rust invalide')) }
    })
    await once(child, 'spawn')
    try { await this.send({ op: 'open', path: this.path, models: this.initial }) }
    catch (error) {
      await this.stop()
      throw error
    }
  }

  async stop(): Promise<void> {
    const child = this.child
    if (!child) return
    const closed = once(child, 'close')
    child.stdin.end()
    const timer = setTimeout(() => child.kill(), 2000)
    try { await closed } finally { clearTimeout(timer) }
  }

  private send<T>(command: object): Promise<T> {
    const child = this.child
    if (!child) return Promise.reject(new Error('Moteur Rust indisponible'))
    const id = ++this.sequence
    const line = JSON.stringify({ id, command }) + '\n'
    return new Promise<T>((resolve, reject) => {
      const timer = setTimeout(() => {
        this.pending.delete(id)
        reject(new Error('Moteur Rust sans réponse'))
        child.kill()
      }, 10_000)
      this.pending.set(id, { resolve: value => resolve(value as T), reject, timer })
      child.stdin.write(line)
    })
  }

  async register(model: Model): Promise<void> { await this.send({ op: 'register', model }) }
  unregister(modelId: string, engine?: string): Promise<boolean> {
    return this.send({ op: 'unregister', modelId, engine })
  }
  models(): Promise<Model[]> { return this.send({ op: 'models' }) }
  create(taskId: string, sessionId: string, input: string, allowCode: boolean): Promise<AssistantEvent[]> {
    return this.send({ op: 'create', taskId, sessionId, input, allowCode })
  }
  prepare(taskId: string, persona: string, thinking?: ThinkingMode): Promise<{ job: Job, events: AssistantEvent[] }> {
    return this.send({ op: 'prepare', taskId, persona, thinking })
  }
  progress(taskId: string, stage: string): Promise<AssistantEvent[]> {
    return this.send({ op: 'progress', taskId, stage })
  }
  permission(taskId: string, tool: string, permission: Permission): Promise<AssistantEvent[]> {
    return this.send({ op: 'permission', taskId, tool, permission })
  }
  complete(taskId: string, { text, usage }: Generation): Promise<AssistantEvent[]> {
    return this.send({ op: 'complete', taskId, text, usage })
  }
  terminate(taskId: string, failure?: string): Promise<AssistantEvent[]> {
    return this.send({ op: 'terminate', taskId, failure })
  }
  remember(sessionId: string, key: string, content: string, at?: number, category: Category = 'semantic'): Promise<string> {
    return this.send({ op: 'remember', sessionId, key, content, at, category })
  }
  forget(sessionId: string, id: string): Promise<number> {
    return this.send({ op: 'forget', sessionId, id })
  }
  timeline(sessionId: string, at?: number): Promise<(Memory & { supersedes: string | null })[]> {
    return this.send({ op: 'timeline', sessionId, at })
  }
  events(sessionId: string): Promise<AssistantEvent[]> {
    return this.send({ op: 'events', sessionId })
  }
}

export interface Gpu {
  index: number
  uuid?: string
  name: string
  totalMib: number
  usedMib: number
  freeMib: number
  availableMib: number
}

interface SystemInfo {
  os: string
  architecture: string
  cpu: string | null
  threads: number
  totalRamMib: number
  freeRamMib: number
}

async function probe<T>(args: string[]): Promise<T> {
  const { stdout } = await promisify(execFile)(binary, args, {
    windowsHide: true, timeout: 5000, env: nativeEnvironment(),
  })
  return JSON.parse(stdout) as T
}

export function inspectAudio(path: string, tailMs?: number) {
  return probe<{
    sampleRate: number, peak: number, durationMs: number, audible: boolean,
    fullScaleSamples: number, longestFullScaleRun: number, sustainedClipping: boolean,
    tailAudible: boolean | null,
  }>(['audio', path, ...(tailMs === undefined ? [] : [String(tailMs)])])
}

export function fastestDraft(samples: number[][]) {
  return probe<number>(['tune', JSON.stringify(samples)])
}

export async function gpuInventory(marginMib: number, requiredMib?: number, preferred?: number,
  layout?: { file: string, contextTokens: number } | {
    secondaryMib: number, placements?: readonly (readonly [cpuLayers: number, savedMib: number])[]
  }):
  Promise<{ gpus: Gpu[], warning?: string, recommendedIndex?: number | null, secondaryIndex?: number | null, cpuLayers?: number | null,
    fingerprint?: string, estimatedMib?: number, pleMib?: number }> {
  if (requiredMib !== undefined && (!Number.isSafeInteger(requiredMib) || requiredMib <= 0)) {
    throw new Error('Budget attendu en Mio entiers positifs')
  }
  const args = ['hardware', String(marginMib)]
  if (requiredMib !== undefined) args.push(String(requiredMib))
  if (preferred !== undefined) {
    if (requiredMib === undefined || !Number.isSafeInteger(preferred) || preferred < 0) throw new Error('Index GPU invalide')
    args.push(String(preferred))
  }
  if (layout && 'secondaryMib' in layout) {
    if (!requiredMib || !Number.isSafeInteger(layout.secondaryMib) || layout.secondaryMib < 1) throw new Error('Budget GPU invalide')
    if (preferred === undefined) args.push('auto')
    args.push('pair', String(layout.secondaryMib))
    if (layout.placements) args.push(JSON.stringify(layout.placements))
  } else if (layout) {
    if (requiredMib === undefined || !Number.isSafeInteger(layout.contextTokens) || layout.contextTokens < 1) {
      throw new Error('Budget des couches invalide')
    }
    if (preferred === undefined) args.push('auto')
    args.push(String(layout.contextTokens), layout.file)
  }
  try { return await probe(args) }
  catch { return { gpus: [], warning: 'Sonde GPU indisponible ou délai dépassé' } }
}

export async function hardware(marginMib: number, requiredMib?: number) {
  const [system, devices] = await Promise.all([
    probe<SystemInfo | { systemWarning: string }>(['system'])
      .catch(() => ({ systemWarning: 'Sonde CPU et RAM indisponible ou délai dépassé' })),
    gpuInventory(marginMib, requiredMib),
  ])
  return { ...system, marginMib, requiredMib, ...devices }
}
