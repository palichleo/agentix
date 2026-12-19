import assert from 'node:assert/strict'
import { existsSync, writeFileSync } from 'node:fs'
import { dirname, join } from 'node:path'
import { test, type TestContext } from 'node:test'
import type { DialogueProvider, Execution } from '#core'
import { previewVoice } from '#cli/voice'
import { HaruDialogue, type HaruProfile } from '#inference'
import { database } from '../fixtures/support.js'

const info = 'haru-4b\r\nweight type    F16\r\ntask    dialogue at 24000 Hz\r\nlanguages    en, fr, ja\r\n'
const execution = (): Execution => ({ signal: new AbortController().signal, progress() {} })

function files(t: TestContext) {
  const root = dirname(database(t))
  function stub(name: string) {
    const path = join(root, name)
    writeFileSync(path, '')
    return path
  }
  const profile: HaruProfile = {
    executable: stub('speech.exe'), file: stub('F16.gguf'), liveEnabled: true,
    ffmpeg: stub('ffmpeg.exe'), device: 'Vulkan0', maxSeconds: 600,
  }
  return { profile, input: stub('bonjour.wav'), output: join(root, 'sortie.wav') }
}

test('Haru réserve le micro au live, contrôle son modèle sur WAV et traite un fichier avec le F16', async t => {
  const { profile, input, output } = files(t)
  const calls: string[][] = []
  const haru = new HaruDialogue(profile, async (file, args) => {
    calls.push([file, ...args])
    return info
  })
  await haru.talk({ mode: 'live' }, execution())
  await haru.talk({ mode: 'check', input, output }, execution())
  await haru.talk({ mode: 'file', input, output }, execution())
  const talks = calls.filter(args => args[1] === 'talk')
  assert.deepEqual(talks.map(args => args[2]), [profile.file, profile.file, profile.file])
  assert.deepEqual(talks.map(args => args.includes('--live')), [true, false, false])
  assert.ok(talks.every(args => args.includes('fr') && !args.includes('--no-warmup')))
  assert.ok(talks.every(args => !args.includes('--voice') && !args.includes('--add-voice')))
  assert.deepEqual(talks[1]!.slice(-3), ['-o', output, input])
  const conversion = calls.find(args => args[0] === profile.ffmpeg)!
  assert.ok(conversion.includes(input))
  assert.equal(talks[2]!.at(-1), conversion.at(-1))
  assert.equal(existsSync(dirname(conversion.at(-1)!)), false)
})

test('le contrôle reproduit les réglages vocaux du direct et signale la précision lue dans le GGUF', async t => {
  const { profile, input, output } = files(t)
  const file = join(dirname(input), 'Paul français.voice.gguf')
  writeFileSync(file, 'voix')
  profile.voice = { name: 'Paul', gender: 'male', file }
  const calls: string[][] = []
  const progress: string[] = []
  const haru = new HaruDialogue(profile, async (_, args) => {
    if (args[0] === 'info') return info
    calls.push(args)
    return ''
  })
  const context = { ...execution(), progress(message: string) { progress.push(message) } }
  await haru.talk({ mode: 'live' }, context)
  await haru.talk({ mode: 'check', input, output }, context)
  assert.equal(calls.length, 2)
  const settings = calls[0]!.slice(0, -1)
  assert.deepEqual(settings, calls[1]!.slice(0, -3))
  for (const [flag, expected] of Object.entries({
    '--add-voice': 'Paul=' + file, '--voice': 'Paul', '--gender': 'male', '--guidance-scale': '1.5',
  })) {
    assert.ok(settings.includes(flag))
    assert.equal(settings[settings.indexOf(flag) + 1], expected)
  }
  assert.match(progress[0]!, /F16.*Paul/)
})

test('le direct en pause ne lance rien et un Q8 nommé F16 est refusé avant le micro', async t => {
  const { profile } = files(t)
  const paused = new HaruDialogue({ ...profile, liveEnabled: false }, async () => assert.fail('Lancement inattendu'))
  await assert.rejects(paused.talk({ mode: 'live' }, execution()), /pause/)
  const q8 = new HaruDialogue(profile, async (_, args) => {
    assert.deepEqual(args, ['info', profile.file])
    return info.replace('F16', 'Q8_0')
  })
  await assert.rejects(q8.talk({ mode: 'live' }, execution()), /FP16/)
})

test('une référence invalide interrompt Haru avant le lancement, sans repli silencieux', async t => {
  const { profile, input } = files(t)
  const valid = { name: 'Paul', gender: 'male', file: input } as const
  for (const voice of [{ ...valid, file: '//serveur/voix.voice.gguf' },
    { ...valid, file: input + '.voice.gguf' }, { ...valid, file: profile.file },
    { ...valid, name: 'A=B' }, { ...valid, gender: 'inconnu' }, null]) {
    const haru = new HaruDialogue({ ...profile, voice } as HaruProfile, async () => assert.fail('Lancement inattendu'))
    await assert.rejects(haru.talk({ mode: 'live' }, execution()), /voix|local absent/i)
  }
})

test('aucun téléchargement, aucun autre modèle ni écrasement de fichier sur erreur du profil', async t => {
  const { profile, input, output } = files(t)
  let calls = 0
  for (const file of ['haru-4b', '//partage/haru.gguf', input, output]) {
    const haru = new HaruDialogue({ ...profile, file }, async () => { calls++; return info })
    await assert.rejects(haru.talk({ mode: 'live' }, execution()), /local absent/)
  }
  assert.equal(calls, 0)
  const bad = new HaruDialogue(profile, async () => { calls++; return info.replace('fr', 'ru') })
  await assert.rejects(bad.talk({ mode: 'live' }, execution()), /français/)
  await assert.rejects(bad.talk({ mode: 'check', input, output: input }, execution()), /Sortie/)
  assert.equal(calls, 1)
})

test('un échec pendant la conversion ne démarre pas la conversation et ne laisse pas de copie', async t => {
  const { profile, input, output } = files(t)
  let temporary = ''
  const haru = new HaruDialogue(profile, async (file, args) => {
    if (args[0] === 'info') return info
    assert.equal(file, profile.ffmpeg)
    temporary = args.at(-1)!
    writeFileSync(temporary, 'incomplet')
    throw new Error('Conversion interrompue')
  })
  await assert.rejects(haru.talk({ mode: 'file', input, output }, execution()), /Conversion interrompue/)
  assert.ok(temporary)
  assert.equal(existsSync(temporary), false)
  assert.equal(existsSync(input), true)
  assert.equal(existsSync(output), false)
})

test('une annulation pendant le contrôle Haru interdit le démarrage du micro', async t => {
  const { profile } = files(t)
  const abort = new AbortController()
  const haru = new HaruDialogue(profile, async (_, args) => {
    assert.equal(args[0], 'info')
    abort.abort()
    return info
  })
  await assert.rejects(haru.talk({ mode: 'live' }, { ...execution(), signal: abort.signal }), { name: 'AbortError' })
})

test('l’aperçu utilise le contrôle sur WAV, refuse les défauts et nettoie les fichiers même après annulation', async () => {
  for (const mode of ['ok', 'silence', 'saturation', 'annulation']) {
    const abort = new AbortController()
    let question = ''
    let reply = ''
    let played = false
    const provider: DialogueProvider = {
      engine: 'test',
      async talk(input, context) {
        assert.equal(input.mode, 'check')
        assert.equal(input.input, question)
        assert.equal(context.signal, abort.signal)
        assert.equal(context.onText, undefined)
        reply = input.output
        // Ten seconds of 24 kHz mono PCM. A greeting alone must never pass the check.
        const wav = Buffer.alloc(44 + 480000)
        Buffer.from('524946460000000057415645666d74201000000001000100c05d000080bb0000020010006461746100000000', 'hex').copy(wav)
        wav.writeUInt32LE(wav.length - 8, 4)
        wav.writeUInt32LE(wav.length - 44, 40)
        wav.fill(4, 44, 8044)
        if (mode !== 'silence') wav.fill(4, 96044, 104044)
        if (mode === 'saturation') wav.fill(Buffer.from([0xff, 0x7f]), 96044, 96444)
        writeFileSync(reply, wav)
        if (mode === 'annulation') abort.abort()
      },
    }
    const preview = previewVoice(abort.signal, () => {}, provider, {
      async sample(path) { question = path; writeFileSync(path, 'synthèse') },
      async play(path, signal) {
        assert.equal(path, reply)
        assert.equal(signal, abort.signal)
        assert.ok(existsSync(path))
        played = true
      },
    })
    if (mode === 'ok') await preview
    else if (mode === 'annulation') await assert.rejects(preview, { name: 'AbortError' })
    else await assert.rejects(preview, mode === 'silence' ? /insuffisant/ : /Saturation/)
    assert.equal(played, mode === 'ok')
    assert.ok(reply)
    assert.equal(existsSync(dirname(question)), false)
  }
})
