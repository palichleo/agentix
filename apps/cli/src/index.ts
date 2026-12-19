import { createInterface } from 'node:readline'
import { stripVTControlCharacters } from 'node:util'
import type { Task, ThinkingMode } from '#core'
import { hardware } from '#native'
import { checkLocal, loadLocal, localProfile, tuneLocal } from './local.js'
import { integer, runtime, thinkingMode } from './runtime.js'
import { dialogue, voiceInput } from './voice.js'

const help = `Agentix
  demo                    Tour complet avec mémoire et simulation
  local [--profile nom]   Conversation avec un GGUF local, profil llama par défaut
        [--thinking mode] instant, medium (par défaut), high ou ultra pour ask et live
  local check             Contrôle du modèle et du rappel en mémoire temporaire
  local tune              Mesure MTP 0 à 4 et mémorise le meilleur réglage Qwen
  local ask "texte"       Réponse en continu puis libération du GPU
  voice [live]            Haru FP16 si le direct est activé dans le profil
  voice check             Essai Haru en français sans micro ni lecture sonore
  voice file WAV          Réponse de Haru à un fichier WAV local
  ask "texte"             Demande conversationnelle
  code "texte"            Analyse via le serveur OpenCode V1 configuré
  live                    Mode interactif, plusieurs tâches en parallèle
  remember clé "texte"    Note confirmée, remplace la version de même clé
  forget id --confirm     Supprime la note et ses réponses dérivées
  memory | events         Historique de la session
  models                  Inventaire configuré
  hardware [Mio]          Matériel et GPU recommandé pour le budget indiqué`

function output(value: unknown) {
  console.log(JSON.stringify(value, null, 2))
}

async function display(task: Task, interactive = false, stream?: { started: boolean }) {
  const outcome = await task.done
  const prefix = '[' + task.id.slice(0, 8) + '] '
  if (stream?.started) {
    process.stdout.write('\n')
    if (outcome.status !== 'completed') console.error(prefix + 'Réponse partielle non enregistrée')
  } else if (outcome.status === 'completed') console.log(prefix + stripVTControlCharacters(outcome.result.text))
  if (outcome.status === 'cancelled') console.error(prefix + 'Annulé')
  if (outcome.status === 'failed') {
    console.error(prefix + stripVTControlCharacters(outcome.error))
    if (!interactive) process.exitCode = 1
  }
}

async function submit(app: ReturnType<typeof runtime>, input: string, allowCode: boolean, interactive = false, thinking?: ThinkingMode) {
  const { orchestrator, sessionId } = app
  const stream = { started: false }
  // Keep overlapping turns readable. Only the first task can print fragments.
  const preview = !interactive || !orchestrator.running().length
  const task = orchestrator.submit({
    sessionId, input, allowCode,
    ...(thinking && { thinking }),
    onText(fragment) {
      if (!preview) return
      if (!stream.started) process.stdout.write('[' + task.id.slice(0, 8) + '] ')
      stream.started = true
      process.stdout.write(stripVTControlCharacters(fragment).replace(/[\x00-\x08\x0b-\x1f\x7f-\x9f]/g, ''))
    },
  })
  return display(task, interactive, stream)
}

async function live(app: ReturnType<typeof runtime>, signal: AbortSignal, thinking?: ThinkingMode) {
  const { orchestrator, sessionId } = app
  const lines = createInterface({ input: process.stdin, crlfDelay: Infinity, signal })
  console.log('Session ' + sessionId + ' | /code texte, /tasks, /cancel id, /quit')
  lines.on('SIGINT', () => {
    for (const task of orchestrator.running()) task.cancel()
    lines.close()
  })
  for await (const raw of lines) {
    const input = raw.trim()
    if (!input) continue
    if (input === '/quit') { lines.close(); return }
    if (input === '/tasks') {
      output(orchestrator.running().map(t => ({ id: t.id, status: t.status })))
    } else if (input.startsWith('/cancel ')) {
      const prefix = input.slice(8).trim()
      const matches = orchestrator.running().filter(t => t.id.startsWith(prefix))
      if (matches.length === 1 && prefix) matches[0]?.cancel()
      else console.error('Identifiant absent ou ambigu')
    } else {
      void submit(app, input, true, true, thinking).catch(console.error)
    }
  }
  await Promise.all(orchestrator.running().map(t => t.done))
}

async function main(signal: AbortSignal) {
  const args = process.argv.slice(2)
  const managed = args[0] === 'local'
  let profile = 'llama'
  let thinking: ThinkingMode | undefined
  if (managed) {
    args.shift()
    while (args[0] === '--profile' || args[0] === '--thinking') {
      if (args.shift() === '--profile') profile = args.shift() ?? ''
      else thinking = thinkingMode(args.shift())
    }
  }
  const command = args.shift() ?? (managed ? 'live' : 'help')
  if (thinking && command !== 'ask' && command !== 'live') throw new Error(help)
  if (!command || command === '--help' || command === 'help') return console.log(help)
  if (command === 'hardware') {
    const required = args[0] === undefined ? undefined : Number(args[0])
    return output(await hardware(integer('gpuMarginMib', 'ASSISTANT_GPU_MARGIN_MIB'), required))
  }
  if (managed && command === 'tune') {
    return output(await tuneLocal(localProfile(profile), integer('gpuMarginMib', 'ASSISTANT_GPU_MARGIN_MIB'), signal))
  }
  if (managed && !['check', 'ask', 'live', 'voice', 'memory', 'events', 'remember', 'forget', 'models'].includes(command)) {
    throw new Error(help)
  }
  if (command === 'ask' && !args.join(' ').trim()) throw new Error('Texte requis')
  if (command === 'voice') {
    if (managed) throw new Error('Lecture vocale désactivée pour les modèles texte.')
    return dialogue(await voiceInput(args, signal), signal)
  }
  const local = managed ? localProfile(profile) : undefined
  const app = runtime(command === 'demo', local, !!local && command === 'check')
  const { bus, planner, orchestrator, lifecycle, sessionId } = app
  const unsubscribe = bus.subscribe(e => {
    if (local) {
      if (command === 'live' && e.type === 'TaskCreated') console.error('Tâche ' + e.taskId.slice(0, 8))
      return
    }
    console.error('[' + e.taskId.slice(0, 8) + '] ' + e.type + ' ' + JSON.stringify(e.payload))
  })
  const cancel = () => { for (const task of orchestrator.running()) task.cancel() }
  signal.addEventListener('abort', cancel, { once: true })
  try {
    await lifecycle.start()
    if (local && ['live', 'ask', 'check'].includes(command)) {
      const loaded = await loadLocal(local, integer('gpuMarginMib', 'ASSISTANT_GPU_MARGIN_MIB'), signal)
      signal.throwIfAborted()
      if (command === 'check') return output({ ...loaded, ...await checkLocal(app) })
    }
    switch (command) {
      case 'live': return await live(app, signal, thinking)
      case 'models': return output(await planner.models())
      case 'events': return output(await planner.events(sessionId))
      case 'memory': return output(await planner.timeline(sessionId))
      case 'remember': {
        const [topic, ...body] = args
        if (!topic || !body.length) throw new Error(help)
        return output({ id: await planner.remember(sessionId, topic, body.join(' ')) })
      }
      case 'forget': {
        const [id, confirm] = args
        if (!id || confirm !== '--confirm') throw new Error('Utilise forget id --confirm')
        return output({ removed: await planner.forget(sessionId, id) })
      }
      case 'demo':
        await planner.remember(sessionId, 'projet', 'Le projet Atlas utilise Rust et TypeScript.')
        return await display(orchestrator.submit({ sessionId, input: 'Quels langages utilise Atlas ?' }))
      case 'ask':
      case 'code': {
        const text = args.join(' ').trim()
        if (!text) throw new Error('Texte requis')
        const allowCode = command === 'code'
        return await submit(app, allowCode ? '/code ' + text : text, allowCode, false, thinking)
      }
      default: throw new Error(help)
    }
  } finally {
    try { await lifecycle.stop() }
    finally {
      await local?.stop()
      unsubscribe()
      signal.removeEventListener('abort', cancel)
    }
  }
}

const interruption = new AbortController()
function interrupt() {
  process.exitCode = 130
  interruption.abort(new Error('Session interrompue'))
}
process.on('SIGINT', interrupt)
process.on('SIGTERM', interrupt)
main(interruption.signal).catch(error => {
  console.error(interruption.signal.aborted ? 'Session interrompue' : error instanceof Error ? error.message : 'Erreur de lancement')
  process.exitCode ||= 1
}).finally(() => {
  process.off('SIGINT', interrupt)
  process.off('SIGTERM', interrupt)
})
