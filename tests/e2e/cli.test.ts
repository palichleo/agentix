import assert from 'node:assert/strict'
import { spawnSync } from 'node:child_process'
import { test } from 'node:test'
import { database } from '../fixtures/support.js'

function run(db: string, args: string[], input?: string) {
  const env = { ...process.env }
  for (const key of Object.keys(env)) {
    if (key.startsWith('ASSISTANT_') || key.startsWith('OPENCODE_')) delete env[key]
  }
  return spawnSync(process.execPath, ['apps/cli/dist/index.js', ...args], {
    encoding: 'utf8', windowsHide: true, timeout: 8000, input,
    env: { ...env, ASSISTANT_DB: db, ASSISTANT_SESSION: 'demo' },
  })
}

test('la démo écrit les événements et les souvenirs relus par un autre processus', t => {
  const db = database(t)
  const demo = run(db, ['demo'])
  assert.equal(demo.status, 0, demo.stderr)
  assert.match(demo.stdout, /Souvenir retrouvé.*Atlas.*Rust/)
  assert.match(demo.stderr, /MemoryRetrieved/)
  assert.match(demo.stderr, /TaskCompleted/)
  const history = run(db, ['memory'])
  assert.equal(history.status, 0, history.stderr)
  const memories = JSON.parse(history.stdout)
  assert.equal(memories.length, 3)
  assert.equal(memories[0].source, 'assistant')
  assert.equal(memories[0].verified, false)
  const events = JSON.parse(run(db, ['events']).stdout)
  assert.equal(events.at(-1).type, 'TaskCompleted')
  const repeated = run(db, ['demo'])
  assert.match(repeated.stdout, /Souvenir retrouvé.*Atlas.*Rust/)
  assert.equal(repeated.status, 0)
})

test('oubli explicite uniquement, y compris depuis la CLI', t => {
  const db = database(t)
  const { id } = JSON.parse(run(db, ['remember', 'langue', 'français']).stdout)
  assert.equal(run(db, ['forget', id]).status, 1)
  assert.match(run(db, ['ask', 'français']).stdout, /Souvenir retrouvé/)
  assert.equal(JSON.parse(run(db, ['forget', id, '--confirm']).stdout).removed, 2)
  assert.equal(JSON.parse(run(db, ['memory']).stdout).length, 1)
})

test('live accepte deux demandes sans attendre la première et se ferme à EOF', t => {
  const result = run(database(t), ['live'], 'salut\nau revoir\n')
  assert.equal(result.status, 0, result.stderr)
  assert.match(result.stdout, /salut/)
  assert.match(result.stdout, /au revoir/)
  assert.equal(result.stderr.match(/TaskCompleted/g)?.length, 2)
})

test('le micro exige un terminal et une commande explicite, sans repli après erreur', () => {
  for (const args of [['voice'], ['voice', 'live'], ['voice', 'live', 'extra'], ['voice', 'unknown'],
    ['voice', 'file'], ['voice', 'file', 'inexistant.wav'], ['voice', 'file', 'https://exemple.net/q.wav']]) {
    const result = run(':memory:', args, '')
    assert.equal(result.status, 1)
    assert.match(result.stderr, /Terminal interactif|Utilisation de voice|WAV local/)
    assert.equal(result.stdout, '')
  }
})

test('les profils texte refusent la lecture Windows avant tout chargement', () => {
  for (const args of [['local', 'voice'], ['local', '--profile', 'deepseek', 'voice', 'check']]) {
    const result = run(':memory:', args, '')
    assert.equal(result.status, 1)
    assert.match(result.stderr, /Lecture vocale désactivée/)
  }
})

test('aucun repli vers une simulation ou un cloud pour une commande de code non configurée', t => {
  const result = run(database(t), ['code', 'inspecte le dépôt'])
  assert.equal(result.status, 1)
  assert.match(result.stderr, /Aucun modèle configuré/)
  assert.equal(result.stdout, '')
})

test('un profil local absent ou hors du dossier de configuration ne déclenche aucun repli', () => {
  for (const profile of ['profil-inexistant-du-test', '../autre']) {
    const result = run(':memory:', ['local', '--profile', profile, 'ask', 'bonjour'])
    assert.equal(result.status, 1)
    assert.match(result.stderr, /profil/i)
    assert.equal(result.stdout, '')
  }
  const normal = run(':memory:', ['ask', 'bonjour'])
  assert.equal(normal.status, 0)
  assert.match(normal.stdout, /\[Simulation\]/)
})
