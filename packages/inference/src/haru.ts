import { existsSync, mkdtempSync, rmdirSync, rmSync, statSync } from 'node:fs'
import { basename, dirname, isAbsolute, join } from 'node:path'
import type { DialogueProvider, Execution, VoiceInput } from '#core'
import { voiceProcess } from './voice-process.js'

export interface HaruProfile {
  executable: string
  file: string
  liveEnabled: boolean
  voice?: { name: string, file: string, gender: 'male' | 'female' }
  ffmpeg: string
  device: string
  maxSeconds: number
}

function localFile(path: string, pattern: RegExp) {
  if (typeof path !== 'string' || !isAbsolute(path) || /^[\\/]{2}/.test(path) || !pattern.test(basename(path))
    || !statSync(path, { throwIfNoEntry: false })?.isFile()) {
    throw new Error('Fichier vocal local absent ou invalide dans config/haru.local.json')
  }
}

export class HaruDialogue implements DialogueProvider {
  readonly engine = 'speech.cpp'

  constructor(private readonly profile: HaruProfile, private readonly run = voiceProcess) {}

  get liveEnabled(): boolean { return this.profile.liveEnabled === true }

  async talk(input: VoiceInput, execution: Execution): Promise<void> {
    const { signal, onText } = execution
    signal.throwIfAborted()
    const { executable, file: model, voice, ffmpeg, device, maxSeconds } = this.profile
    if (input.mode === 'live' && !this.liveEnabled) {
      throw new Error('Direct Haru FP16 en pause. Le micro reste coupé.')
    }
    localFile(executable, /^speech(?:\.exe)?$/i)
    // speech also accepts remote model identifiers. Only ever give it a local GGUF.
    localFile(model, /\.gguf$/i)
    if (voice !== undefined) {
      if (!voice || typeof voice.name !== 'string' || !/^[a-z][a-z0-9_-]{0,31}$/i.test(voice.name)
        || (voice.gender !== 'male' && voice.gender !== 'female')) {
        throw new Error('Profil de voix Haru invalide')
      }
      localFile(voice.file, /\.voice\.gguf$/i)
    }
    if (typeof device !== 'string' || !/^[a-z][a-z0-9_-]*$/i.test(device)
      || !Number.isSafeInteger(maxSeconds) || maxSeconds < 20 || maxSeconds > 3600) {
      throw new Error('Périphérique ou durée Haru invalide (20 à 3600 s)')
    }
    if (input.mode !== 'live') {
      localFile(input.input, /\.wav$/i)
      if (!input.output || existsSync(input.output)) throw new Error('Sortie WAV indisponible')
    }
    const info = await this.run(executable, ['info', model], {
      signal: AbortSignal.any([signal, AbortSignal.timeout(15_000)]),
    })
    if (!/^haru-4b\s*$/im.test(info) || !/^task\s+dialogue at 24000 Hz/m.test(info)
      || !/^languages\s+.*\bfr\b/m.test(info)) {
      throw new Error('Modèle de dialogue Haru 4B avec français requis')
    }
    const precision = /^weight type[ \t]+([a-z0-9_]+)\s*$/im.exec(info)?.[1]
    if (precision !== 'F16') throw new Error('Haru requiert le modèle FP16 (F16)')
    const args = ['talk', model, '--device', device, '--max-seconds', String(maxSeconds),
      ...(voice ? ['--add-voice', voice.name + '=' + voice.file, '--voice', voice.name] : []),
      '--language', 'fr', '--name', 'Haru', '--gender', voice?.gender ?? 'female', '--backchannel', 'low',
      '--persona', 'Haru écoute et répond aux questions en français.',
      '--situation', 'Un appel téléphonique amical en français.', '--guidance-scale', '1.5',
      '--speak-first', '--seed', '42']
    await execution.progress([precision, voice?.name ?? 'Voix libre', device, maxSeconds + ' s maximum'].join(' · '))
    signal.throwIfAborted()
    const options = { signal, ...(onText && { onText }) }
    if (input.mode === 'live') {
      await this.run(executable, [...args, '--live'], options)
    } else if (input.mode === 'check') {
      await this.run(executable, [...args, '-o', input.output, input.input], options)
    } else {
      // Haru emits exactly one frame per frame heard. Leave room for both speakers.
      localFile(ffmpeg, /^ffmpeg(?:\.exe)?$/i)
      const tmp = mkdtempSync(join(dirname(input.output), 'audio-'))
      const padded = join(tmp, 'conversation.wav')
      try {
        await this.run(ffmpeg, ['-v', 'error', '-nostdin', '-n', '-protocol_whitelist', 'file',
          '-f', 'wav', '-i', input.input, '-af', 'adelay=5500:all=1,apad=pad_dur=10',
          '-t', String(maxSeconds), '-ar', '24000', '-ac', '1', padded], { signal })
        signal.throwIfAborted()
        await this.run(executable, [...args, '-o', input.output, padded], options)
      } finally {
        rmSync(padded, { force: true })
        rmdirSync(tmp)
      }
    }
  }
}
