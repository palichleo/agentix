import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import { DatabaseSync } from 'node:sqlite'
import { test } from 'node:test'
import { NativeEngine } from '#native'
import { database, model } from '../fixtures/support.js'

// Only this compatibility fixture needs the old Node driver.
function legacy(file: string, version: 1 | 2) {
  const db = new DatabaseSync(file)
  try {
    db.exec(readFileSync('crates/memory/src/schema.sql', 'utf8'))
    db.exec(`
      INSERT INTO sessions VALUES('s',1);
      INSERT INTO events(session,task,at,type,payload) VALUES('s','t',10,'TaskCreated','{}');
      INSERT INTO memories(id,session,content,category,source,verified,created_at,topic,valid_until)
        VALUES('first','s','Paris','semantic','user',1,5,'lieu',10);
      INSERT INTO memories(id,session,content,category,source,verified,created_at,topic,supersedes)
        VALUES('note','s','Été à Nancy','semantic','user',1,10,'lieu','first');
      INSERT INTO memories(id,session,content,category,source,verified,created_at)
        VALUES('answer','s','Nancy','episodic','assistant',0,20);
      INSERT INTO sources VALUES('answer','note');
    `)
    if (version === 1) db.exec(`
      DROP TRIGGER index_memory;
      DROP TRIGGER unindex_memory;
      DROP TABLE recall;
      PRAGMA user_version=1;
    `)
  } finally { db.close() }
}

for (const version of [1, 2] as const) {
  test('base Node v' + version + ' relue en Rust avec historique, index, sources et événements', async t => {
    const file = database(t)
    legacy(file, version)
    const engine = new NativeEngine([model()], file)
    await engine.start()
    try {
      assert.equal((await engine.timeline('s', 9))[0]?.content, 'Paris')
      assert.equal((await engine.timeline('s', 10))[0]?.supersedes, 'first')
      assert.deepEqual(await engine.events('s'), [
        { sessionId: 's', taskId: 't', at: 10, type: 'TaskCreated', payload: {} },
      ])
      assert.equal(await engine.remember('s', 'Lieu', 'Été à Nancy', 21), 'note')
      await engine.create('x', 's', 'ete ?', false)
      const { job } = await engine.prepare('x', 'fr')
      assert.deepEqual(job.context.ids, ['note'])
      assert.match(job.prompt, /Été à Nancy/)
      await engine.complete('x', { text: 'réponse', usage: { inputTokens: 10, outputTokens: 2 } })
      await engine.stop()
      await engine.start()
      const last = (await engine.events('s')).at(-1)
      assert.equal(last?.type, 'TaskCompleted')
      assert.equal(last.payload.outputTokens, 2)
      assert.equal(await engine.forget('autre', 'note'), 0)
      assert.equal(await engine.forget('s', 'note'), 3)
      assert.deepEqual((await engine.timeline('s')).map(m => m.id), ['x.user'])
    } finally { await engine.stop() }

    const db = new DatabaseSync(file, { readOnly: true })
    try {
      assert.equal(db.prepare('PRAGMA user_version').get()?.['user_version'], 2)
      assert.equal(db.prepare('PRAGMA integrity_check').get()?.['integrity_check'], 'ok')
      assert.deepEqual(db.prepare('PRAGMA foreign_key_check').all(), [])
    } finally { db.close() }
  })
}

test('migration refusée sans toucher à une version inconnue', async t => {
  const file = database(t)
  const db = new DatabaseSync(file)
  try {
    db.exec('PRAGMA user_version=99; CREATE TABLE preserved(id INTEGER); INSERT INTO preserved VALUES(42);')
    const engine = new NativeEngine([], file)
    await assert.rejects(engine.start(), /Version de mémoire/)
    assert.equal(db.prepare('PRAGMA user_version').get()?.['user_version'], 99)
    assert.equal(db.prepare('SELECT id FROM preserved').get()?.['id'], 42)
    assert.equal(db.prepare("SELECT name FROM sqlite_master WHERE name='memories'").get(), undefined)
  } finally { db.close() }
})

test('une correction par un second processus invalide la génération et ses événements de succès', async t => {
  const path = database(t)
  const reader = new NativeEngine([model()], path)
  const writer = new NativeEngine([], path)
  await reader.start()
  try {
    await writer.start()
    const old = await writer.remember('s', 'gpu', '4070', 20)
    await reader.create('task', 's', 'GPU ?', false)
    const { job } = await reader.prepare('task', 'fr')
    assert.deepEqual(job.context.ids, [old])
    const current = await writer.remember('s', 'gpu', '3090')
    await assert.rejects(reader.complete('task', { text: '4070' }), /invalidée/)
    await reader.terminate('task', 'Error')
    assert.deepEqual((await writer.timeline('s')).map(m => m.id), [current])
    assert.deepEqual((await writer.events('s')).map(e => e.type), [
      'UserMessageReceived', 'TaskCreated', 'IntentDetected', 'TaskStarted', 'MemoryRetrieved', 'TaskFailed',
    ])
  } finally { await Promise.all([reader.stop(), writer.stop()]) }
})

test('une commande mal formée ne ferme pas le canal des autres tâches', async () => {
  const db = new NativeEngine()
  await db.start()
  try {
    const failed = db.remember('s', 'id', 'invalide', -1)
    const valid = db.remember('s', 'id', 'valide', 10)
    await assert.rejects(failed, /Commande native invalide/)
    assert.equal((await db.timeline('s', 11))[0]?.id, await valid)
  } finally { await db.stop() }
})

test('une écriture bloquée par SQLite laisse Node libérer le verrou', { timeout: 6000 }, async t => {
  const file = database(t)
  const engine = new NativeEngine([], file)
  await engine.start()
  const other = new DatabaseSync(file)
  try {
    other.exec('BEGIN IMMEDIATE')
    const write = engine.remember('s', 'clé', 'écriture concurrente')
    await new Promise(resolve => setTimeout(resolve, 50))
    other.exec('ROLLBACK')
    const id = await write
    assert.equal((await engine.timeline('s'))[0]?.id, id)
  } finally {
    other.close()
    await engine.stop()
  }
})
