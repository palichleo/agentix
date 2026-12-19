// Private JSONL transport. Only the native desktop can open a source transaction.
import { Workshop } from './workshop.js'
import { createInterface } from 'node:readline'
import { loadLocal, localProfile } from './local.js'
import { integer, runtime, thinkingMode } from './runtime.js'
import { haru, previewVoice } from './voice.js'

function emit(kind: string, text?: string | number | number[]) {
  process.stdout.write(JSON.stringify({ kind, text }) + '\n')
}

async function serve() {
  const profile = process.argv[2]
  if (!profile || !['simulation', 'llama', 'deepseek', 'qwen4', 'qwen4q3', 'nemochonk', 'haru'].includes(profile)) throw new Error('Profil inconnu')
  // An inherited provider must never turn a simulated conversation into a real one.
  delete process.env['ASSISTANT_MODEL']
  delete process.env['ASSISTANT_CODE_MODEL']
  const local = profile === 'simulation' || profile === 'haru' ? undefined : localProfile(profile)
  const workshop = new Workshop((kind, text) => {
    process.stdout.write(JSON.stringify({ kind, text }) + '\n')
  })
  const app = profile === 'haru' ? undefined : runtime(false, local, false, workshop)
  const controller = new AbortController()
  const { signal } = controller
  const lines = createInterface({ input: process.stdin, crlfDelay: Infinity })
  let current: Promise<void> | undefined
  let loaded = false
  const stop = () => {
    controller.abort()
    for (const task of app?.orchestrator.running() ?? []) task.cancel()
    lines.close()
  }
  process.stdout.on('error', stop)
  const closed = new Promise<void>(resolve => lines.once('close', () => { stop(); resolve() }))

  async function run(raw: string) {
    const request: unknown = JSON.parse(raw)
    if (!request || typeof request !== 'object' || !('op' in request)) throw new Error('Commande invalide')
    const onText = (text: string) => emit('delta', text)
    if (!app) {
      const provider = haru()
      if (!provider.liveEnabled) throw new Error('Haru FP16 est en pause.')
      if (request.op === 'preview') return previewVoice(signal, emit, provider)
      if (request.op !== 'voice') throw new Error('Haru attend une demande vocale')
      emit('status', 'Préchauffage de Haru…')
      return provider.talk({ mode: 'live' }, {
        signal, progress: message => emit('voiceProfile', message), onText,
      })
    }
    workshop.active = request.op === 'develop' && !!local
    if ((!workshop.active && request.op !== 'ask') || !('text' in request) || typeof request.text !== 'string'
      || !request.text.trim()) throw new Error('Message attendu')
    const image = 'image' in request ? request.image : undefined
    const thinking = 'thinking' in request ? { thinking: thinkingMode(request.thinking) } : {}
    if (image && !local) throw new Error('Sélectionne un modèle visuel')
    local?.setImage(image)
    if (!loaded) {
      await app.lifecycle.start()
      if (local) {
        emit('status', image ? 'Chargement du modèle et de la vision…' : 'Chargement du modèle…')
        const device = await loadLocal(local, integer('gpuMarginMib', 'ASSISTANT_GPU_MARGIN_MIB'), signal)
        emit('device', device.secondary ? [device.gpuIndex, device.secondary.gpuIndex] : [device.gpuIndex])
      }
      loaded = true
    }
    signal.throwIfAborted()
    emit('status', 'Réponse en cours…')
    const task = app.orchestrator.submit({
      sessionId: app.sessionId, input: request.text, allowCode: false, onText,
      ...thinking,
      onMetrics: text => process.stdout.write(JSON.stringify({ kind: 'metrics', text }) + '\n'),
    })
    if (workshop.active) emit('workshopTask', task.id)
    const outcome = await task.done
    if (outcome.status !== 'completed') throw new Error(outcome.status === 'failed' ? outcome.error : 'Annulé')
    emit('reply', outcome.result.text)
  }

  lines.on('line', line => {
    if (signal.aborted) return
    if (current) {
      try {
        const reply: unknown = JSON.parse(line)
        if (reply && typeof reply === 'object' && 'op' in reply && reply.op === 'stopThinking') {
          workshop.stopThinking()
          return
        }
        if (reply && typeof reply === 'object' && 'op' in reply && reply.op === 'toolResult' && 'result' in reply) {
          workshop.receive(reply.result)
        }
      } catch { stop() }
      return
    }
    current = run(line).then(() => {
      local?.setImage(undefined)
      workshop.active = false
      current = undefined
      if (!signal.aborted) emit('done')
    }, error => {
      local?.setImage(undefined)
      workshop.active = false
      if (!signal.aborted) emit('error', error instanceof Error ? error.message : 'Session interrompue')
      stop()
    })
  })
  try {
    await closed
    await current
  } finally {
    try { await app?.lifecycle.stop() }
    finally { await local?.stop() }
  }
}

serve().catch(error => {
  emit('error', error instanceof Error ? error.message : 'Chargement impossible')
  process.exitCode = 1
})
