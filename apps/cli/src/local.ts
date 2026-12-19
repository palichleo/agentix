import { createHash, randomBytes } from 'node:crypto'
import { mkdirSync, readFileSync, renameSync, statSync, writeFileSync } from 'node:fs'
import { basename, delimiter, isAbsolute, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import { LlamaServer, type LlamaProfile } from '#inference'
import { fastestDraft, gpuInventory } from '#native'
import type { runtime } from './runtime.js'

const root = fileURLToPath(new URL('../../../', import.meta.url))

export function localProfile(name: string): LlamaServer {
  if (!/^[a-zA-Z0-9_-]+$/.test(name)) throw new Error('Nom de profil invalide')
  const file = 'config/' + name + '.local.json'
  let raw: unknown
  try { raw = JSON.parse(readFileSync(resolve(process.env['ASSISTANT_PROFILE_ROOT'] ?? root, file), 'utf8')) }
  catch { throw new Error('Profil absent ou illisible dans ' + file + ' (voir config/llama.example.json)') }
  if (!raw || typeof raw !== 'object') throw new Error('Profil local invalide')
  const profile = raw as LlamaProfile
  if (profile.preset !== undefined && profile.preset !== 'qwen4-opencode' && profile.preset !== 'nemochonk-iq3') {
    throw new Error('Préréglage llama.cpp inconnu')
  }
  const { server, file: model, id, contextTokens, outputTokens, requiredMib } = profile
  if (typeof id !== 'string' || !/^[a-zA-Z0-9._-]+$/.test(id)
    || ![contextTokens, outputTokens, requiredMib].every(n => Number.isSafeInteger(n) && n > 0)
    || contextTokens - outputTokens < 256) throw new Error('Identifiant ou limites du profil invalides')
  if (profile.mmproj !== undefined && (typeof profile.mmproj !== 'string' || !profile.mmproj.toLowerCase().endsWith('.gguf'))) {
    throw new Error('Projecteur GGUF attendu')
  }
  const runtime = profile.cudaRuntimeDir
  if (runtime !== undefined && (typeof runtime !== 'string' || runtime.includes(delimiter) || !runtime)) {
    throw new Error('Dossier CUDA invalide')
  }
  for (const path of [server, model, ...(profile.mmproj ? [profile.mmproj] : []), ...(runtime ? [runtime] : [])]) {
    if (typeof path !== 'string' || !isAbsolute(path) || /^[\\/]{2}/.test(path)) {
      throw new Error('Chemin local absolu requis dans ' + file)
    }
  }
  if (!/^llama-server(?:\.exe)?$/i.test(basename(server)) || !model.toLowerCase().endsWith('.gguf')) {
    throw new Error('Exécutable llama-server et modèle GGUF attendus')
  }
  return new LlamaServer(profile)
}

async function placementFor(server: LlamaServer, margin: number) {
  const { profile } = server
  for (const file of [profile.server, profile.file, ...(server.vision ? [profile.mmproj!] : [])]) {
    if (!statSync(file, { throwIfNoEntry: false })?.isFile()) throw new Error('Fichier local absent : ' + file)
  }
  const pinned = process.env['ASSISTANT_GPU']
  if (pinned !== undefined && !/^\d+$/.test(pinned)) throw new Error('Index ASSISTANT_GPU invalide')
  if (profile.cudaRuntimeDir && !statSync(profile.cudaRuntimeDir, { throwIfNoEntry: false })?.isDirectory()) {
    throw new Error('Dossier CUDA absent : ' + profile.cudaRuntimeDir)
  }
  const pair = server.pair
  const inventory = await gpuInventory(margin + (server.vision && !pair ? 1536 : 0), profile.requiredMib,
    pinned === undefined ? undefined : Number(pinned), pair ?? server.experts)
  if (inventory.warning) throw new Error(inventory.warning)
  const gpu = inventory.gpus.find(g => g.index === inventory.recommendedIndex)
  const second = inventory.gpus.find(g => g.index === inventory.secondaryIndex)
  if (pair && (!gpu?.uuid || !second?.uuid)) {
    if (inventory.gpus.length < 2) throw new Error('Ce modèle nécessite deux GPU NVIDIA. Vérifie que les deux cartes sont détectées.')
    const free = inventory.gpus.map(g => g.name + ' · ' + g.freeMib + ' Mio libres').join('\n')
    throw new Error(`Mémoire GPU insuffisante pour charger le modèle avec ${margin} Mio de marge par carte. Ferme une application qui utilise le GPU puis réessaie.\n` + free)
  }
  if (!gpu?.uuid) {
    throw new Error('Aucun GPU NVIDIA éligible pour ' + profile.requiredMib + ' Mio et ' + margin + ' Mio de marge')
  }
  const cpuLayers = inventory.cpuLayers ?? undefined
  if ((server.experts || pair) && cpuLayers === undefined) throw new Error('Placement des experts indisponible')
  const key = createHash('sha256').update(JSON.stringify([
    'mtp-v1', inventory.fingerprint, profile.server, statSync(profile.server).mtimeMs,
    profile.contextTokens, gpu.uuid, cpuLayers,
  ])).digest('hex')
  const cache = resolve(root, 'data/tuning', key + '.json')
  return { gpu: { ...gpu, uuid: gpu.uuid }, second, cpuLayers, cache, estimatedMib: inventory.estimatedMib, pleMib: inventory.pleMib }
}

export async function tuneLocal(server: LlamaServer, margin: number, signal: AbortSignal) {
  if (!server.experts) throw new Error('Profil Qwen requis pour la calibration')
  const { gpu, cpuLayers, cache } = await placementFor(server, margin)
  const samples: number[][] = []
  for (const draft of [0, 1, 2, 3, 4]) {
    signal.throwIfAborted()
    if (draft && (await placementFor(server, margin)).cache !== cache) {
      throw new Error('Placement GPU modifié pendant la calibration, mesures ignorées')
    }
    const trial = new LlamaServer(server.profile)
    try {
      console.error('Calibration MTP ' + draft + ' sur ' + gpu.name)
      await trial.start(gpu.uuid, signal, cpuLayers, draft)
      samples.push(await trial.measure(signal))
      const loaded = (await gpuInventory(margin)).gpus.find(g => g.uuid === gpu.uuid)
      if (!loaded || loaded.freeMib < margin) throw new Error('Marge GPU insuffisante pendant la calibration')
    } finally { await trial.stop() }
  }
  const draft = await fastestDraft(samples)
  signal.throwIfAborted()
  mkdirSync(resolve(root, 'data/tuning'), { recursive: true })
  const temp = cache + '.' + randomBytes(8).toString('hex')
  writeFileSync(temp, JSON.stringify(samples), { flag: 'wx' })
  renameSync(temp, cache)
  return { gpu: gpu.name, cpuLayers, draft, millisecondsPer512Tokens: samples }
}

async function cachedDraft(cache: string) {
  try {
    if (statSync(cache).size > 1024) return undefined
    return await fastestDraft(JSON.parse(readFileSync(cache, 'utf8')))
  } catch { return undefined }
}

export async function loadLocal(server: LlamaServer, margin: number, signal: AbortSignal) {
  const { profile } = server
  const { gpu, second, cpuLayers, cache, estimatedMib, pleMib } = await placementFor(server, margin)
  const tuned = server.experts ? await cachedDraft(cache) : undefined
  const draft = server.experts ? tuned ?? 2 : undefined
  const placement = cpuLayers === undefined ? '' : ' · ' + cpuLayers + ' couches d’experts sur CPU' +
    (draft === undefined ? '' : ' · MTP ' + draft)
  const cards = second ? [gpu, second] : [gpu]
  console.error('Chargement de ' + profile.id + ' sur ' + cards.map(g => 'GPU ' + g.index + ' (' + g.name + ')').join(' + ') + placement)
  const started = performance.now()
  await server.start(second?.uuid ? [gpu.uuid, second.uuid] : gpu.uuid, signal, cpuLayers, draft)
  const loadMs = Math.round(performance.now() - started)
  const after = (await gpuInventory(margin)).gpus
  const loaded = after.find(g => g.uuid === gpu.uuid)
  const secondary = after.find(g => g.uuid === second?.uuid)
  if (second && (!loaded || !secondary || loaded.usedMib <= gpu.usedMib || secondary.usedMib <= second.usedMib)) {
    await server.stop()
    throw new Error('Chargement CUDA non confirmé sur les deux cartes. Vérifie le moteur et ses bibliothèques CUDA.')
  }
  if ((server.experts || second) && (!loaded || loaded.freeMib < margin || (secondary && secondary.freeMib < margin))) {
    await server.stop()
    throw new Error('Marge GPU indisponible après chargement. Libérez de la VRAM ou augmentez ASSISTANT_GPU_MARGIN_MIB.')
  }
  console.error('Modèle prêt en ' + loadMs + ' ms')
  return {
    model: profile.id, gpu: gpu.name, gpuIndex: gpu.index, cpuLayers, draft, estimatedMib, pleMib, loadMs,
    secondary: second && secondary ? { gpu: second.name, gpuIndex: second.index,
      freeBeforeMib: second.freeMib, freeLoadedMib: secondary.freeMib } : undefined,
    calibrated: server.experts ? tuned !== undefined : undefined,
    freeBeforeMib: gpu.freeMib, freeLoadedMib: loaded?.freeMib,
  }
}

export async function checkLocal(app: ReturnType<typeof runtime>) {
  const { sessionId, planner, orchestrator } = app
  const code = randomBytes(4).toString('hex').toUpperCase()
  const id = await planner.remember(sessionId, 'atlas', 'Le code du projet Atlas est ' + code + '.')
  const task = orchestrator.submit({
    sessionId, input: 'Quel est le code du projet Atlas ? Réponds uniquement avec le code exact.',
  })
  const outcome = await task.done
  if (outcome.status !== 'completed') throw new Error(outcome.status === 'failed' ? outcome.error : 'Essai annulé')
  const events = await planner.events(sessionId)
  const recalled = events.some(e => e.taskId === task.id && e.type === 'MemoryRetrieved' && e.payload.ids.includes(id))
  const answer = (await planner.timeline(sessionId)).find(item => item.id === task.id + '.assistant')
  if (!recalled || !answer || answer.verified || !outcome.result.text.includes(code)) {
    throw new Error('Le contrôle du rappel Atlas a échoué')
  }
  const last = events.at(-1)
  if (last?.type !== 'TaskCompleted') throw new Error('Événement de fin absent')
  return { memoryRecall: true, ...last.payload }
}
