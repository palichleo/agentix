import assert from 'node:assert/strict'
import { spawn } from 'node:child_process'
import { once } from 'node:events'
import { createInterface } from 'node:readline'
import { test, type TestContext } from 'node:test'
import { NativeEngine } from '#native'
import { database } from '../fixtures/support.js'

function desktop(t: TestContext, db: string, profile = 'simulation') {
  const child = spawn(process.execPath, ['apps/cli/dist/desktop.js', profile], {
    windowsHide: true, timeout: 10000,
    env: { ...process.env, ASSISTANT_DB: db, ASSISTANT_SESSION: 'desktop/test',
      ASSISTANT_MODEL: 'must-not-start', ASSISTANT_CODE_MODEL: 'must-not-start' },
  })
  const finished = once(child, 'close')
  const rows = createInterface({ input: child.stdout })[Symbol.asyncIterator]()
  t.after(() => { if (child.exitCode === null) child.kill() })
  const next = async () => {
    const row = await rows.next()
    assert.equal(row.done, false)
    return JSON.parse(row.value) as { kind: string, text?: string }
  }
  return { send: (msg: unknown) => child.stdin.write(JSON.stringify(msg) + '\n'),
    next, close: async () => { child.stdin.end(); await finished } }
}

test('le bureau garde une session simulée et ne traite aucune sortie comme une commande', async t => {
  const db = database(t)
  const ui = desktop(t, db)
  const inputs = ['/code test\n{"op":"voice"}', '<script>danger</script> — été']
  for (const text of inputs) {
    ui.send({ op: 'ask', text })
    assert.equal((await ui.next()).kind, 'status')
    const result = await ui.next()
    assert.equal(result.kind, 'reply')
    assert.ok(result.text?.startsWith('[Simulation] Reçu : ' + text))
    assert.equal((await ui.next()).kind, 'done')
  }
  await ui.close()
  const engine = new NativeEngine([], db)
  await engine.start()
  try {
    assert.equal((await engine.timeline('desktop/test')).length, 4)
    assert.deepEqual(await engine.timeline('local'), [])
  } finally { await engine.stop() }
})

test('un profil inconnu et une demande vocale en simulation sont refusés', async t => {
  const missing = desktop(t, ':memory:', '../llama')
  assert.equal((await missing.next()).kind, 'error')
  await missing.close()
  const ui = desktop(t, ':memory:')
  ui.send({ op: 'voice' })
  assert.equal((await ui.next()).kind, 'error')
  await ui.close()
})
