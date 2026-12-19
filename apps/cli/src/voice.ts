import { mkdirSync, mkdtempSync, readFileSync, rmdirSync, rmSync, statSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import { stripVTControlCharacters } from 'node:util'
import type { DialogueProvider, SpeechIO, VoiceInput } from '#core'
import { HaruDialogue, type HaruProfile, WindowsSpeech } from '#inference'
import { inspectAudio } from '#native'
import type { runtime } from './runtime.js'

const root = fileURLToPath(new URL('../../../', import.meta.url))
const clean = (text: string) => stripVTControlCharacters(text).replace(/[\x00-\x09\x0b-\x1f\x7f-\x9f]/g, '')

export async function voiceInput(args: string[], signal: AbortSignal): Promise<VoiceInput> {
  const [mode = 'live', file] = args
  if (mode === 'live' && args.length <= 1) {
    if (!process.stdin.isTTY) throw new Error('Terminal interactif requis pour le micro. Utilise voice check ou voice file.')
    return { mode }
  }
  if (!(mode === 'file' && file && args.length === 2) && !(mode === 'check' && args.length === 1)) {
    throw new Error('Utilisation de voice [live | check | file chemin.wav]')
  }
  if (file && (/^[\\/]{2}/.test(file) || !/\.wav$/i.test(file) || !statSync(resolve(file), { throwIfNoEntry: false })?.isFile())) {
    throw new Error('Fichier WAV local absent ou invalide')
  }
  const base = join(root, 'data/voice')
  mkdirSync(base, { recursive: true })
  const folder = mkdtempSync(join(base, mode + '-'))
  const input = file ? resolve(file) : join(folder, 'question.wav')
  if (mode === 'check') await new WindowsSpeech().sample(input, signal)
  return { mode, input, output: join(folder, 'reponse.wav') }
}

// The synthetic Haru question ends with nine seconds reserved for the reply.
const replyWindowMs = 9000

async function report(input: VoiceInput, tailMs?: number, print = true) {
  if (input.mode === 'live') return
  const result = await inspectAudio(input.output, tailMs)
  if (print) console.log({ ...result, ...input })
  if (!result.audible) throw new Error('Aucun signal vocal détecté dans le WAV de réponse')
  if (tailMs !== undefined) {
    if (!result.tailAudible) throw new Error('Signal insuffisant après la question de contrôle')
    if (result.sustainedClipping) throw new Error('Saturation prolongée dans la réponse de Haru')
  }
}

export function haru(): HaruDialogue {
  let profile: HaruProfile
  try { profile = JSON.parse(readFileSync(join(process.env['ASSISTANT_PROFILE_ROOT'] ?? root, 'config/haru.local.json'), 'utf8')) }
  catch { throw new Error('Profil config/haru.local.json absent ou illisible. Voir config/haru.example.json') }
  if (!profile || typeof profile !== 'object') throw new Error('Profil Haru invalide')
  return new HaruDialogue(profile)
}

export async function dialogue(input: VoiceInput, signal: AbortSignal, provider: DialogueProvider = haru()) {
  await provider.talk(input, {
    signal, onText: text => process.stdout.write(clean(text)),
    progress(message) {
      console.error(clean(message))
      if (input.mode === 'live') console.error('Micro et sortie par défaut · Attends le bonjour de Haru · Ctrl+C pour arrêter')
    },
  })
  console.log()
  await report(input, input.mode === 'check' ? replyWindowMs : undefined)
}

export async function previewVoice(signal: AbortSignal, show: (kind: 'status' | 'voiceProfile', text: string) => void,
  provider: DialogueProvider = haru(), speech: Pick<WindowsSpeech, 'sample' | 'play'> = new WindowsSpeech()) {
  signal.throwIfAborted()
  const folder = mkdtempSync(join(tmpdir(), 'haru-'))
  const input = join(folder, 'question.wav')
  const output = join(folder, 'reponse.wav')
  try {
    show('status', 'Préparation de l’essai · Micro coupé')
    await speech.sample(input, signal)
    signal.throwIfAborted()
    await provider.talk({ mode: 'check', input, output }, {
      signal, progress: message => show('voiceProfile', message),
    })
    signal.throwIfAborted()
    await report({ mode: 'check', input, output }, replyWindowMs, false)
    signal.throwIfAborted()
    show('status', 'Micro coupé · Réponse à « Est-ce que tu m’entends bien ? »')
    await speech.play(output, signal)
  } finally {
    rmSync(input, { force: true })
    rmSync(output, { force: true })
    rmdirSync(folder)
  }
}

type Session = Pick<ReturnType<typeof runtime>, 'orchestrator' | 'sessionId'>

type Speaker = 'status' | 'heard' | 'reply'
function printTurn(speaker: Speaker, text: string) {
  if (speaker === 'status') console.error(text)
  else console.log((speaker === 'heard' ? 'Toi' : 'Agentix') + ' › ' + text)
}

export async function spokenTurns(app: Session, input: VoiceInput, signal: AbortSignal,
  speech: SpeechIO, show: (speaker: Speaker, text: string) => void = printTurn) {
  const wav = input.mode === 'live' ? undefined : input
  if (!wav && show === printTurn) console.error('Micro par défaut · échanges transcrits en mémoire locale · Ctrl+C pour arrêter')
  do {
    signal.throwIfAborted()
    if (!wav) show('status', 'À toi de parler…')
    const text = await speech.listen(signal, wav?.input)
    signal.throwIfAborted()
    if (!text.trim()) {
      if (wav) throw new Error('Aucune parole reconnue dans le fichier')
      continue
    }
    show('heard', clean(text))
    // No transcript goes through the command parser, even when it starts with "/code".
    const task = app.orchestrator.submit({ sessionId: app.sessionId, input: text, allowCode: false })
    const cancel = () => task.cancel()
    if (signal.aborted) cancel()
    signal.addEventListener('abort', cancel, { once: true })
    const outcome = await task.done.finally(() => signal.removeEventListener('abort', cancel))
    signal.throwIfAborted()
    if (outcome.status !== 'completed') throw new Error(outcome.status === 'failed' ? clean(outcome.error) : 'Annulé')
    const reply = clean(outcome.result.text)
    show('reply', reply)
    await speech.speak(reply, signal, wav?.output)
  } while (!wav)
  await report(input)
}
