import { test } from 'node:test'
import assert from 'node:assert/strict'
import { EventBus, Lifecycle, type AssistantEvent } from '#core'
import { LocalHttp } from '#transport'

test('arrêt en ordre inverse y compris le composant partiellement démarré', async () => {
  const calls: string[] = []
  const app = new Lifecycle(['a', 'b', 'c'].map(name => ({
    start() { calls.push(name); if (name === 'b') throw new Error('échec') },
    stop() { calls.push('-' + name) },
  })))
  await assert.rejects(app.start(), /échec/)
  assert.deepEqual(calls, ['a', 'b', '-b', '-a'])
  await app.stop()
})

test('un arrêt en erreur laisse les autres composants se fermer', async () => {
  let closed = false
  const app = new Lifecycle([
    { start() {}, stop() { closed = true } },
    { start() {}, stop() { throw new Error('échec') } },
  ])
  await app.start()
  await assert.rejects(app.start())
  await assert.rejects(app.stop(), AggregateError)
  assert.ok(closed)
})

test('un abonné défaillant ne perturbe pas les autres et peut se désinscrire', () => {
  const events: AssistantEvent[] = []
  let errors = 0
  const bus = new EventBus(() => { errors++ })
  const off = bus.subscribe(() => { throw new Error('observer') })
  bus.subscribe(event => events.push(event))
  const event: AssistantEvent = { type: 'TaskCreated', payload: {}, sessionId: 's', taskId: 't', at: 1 }
  bus.publish([event])
  off()
  bus.publish([event])
  assert.equal(errors, 1)
  assert.deepEqual(events, [event, event])
})

test('refus des destinations distantes, identifiants et changements d’origine', async () => {
  for (const url of ['https://example.org', 'http://127.0.0.1.evil.example', 'http://user@localhost',
    'ftp://localhost', 'http://127.0.0.1/v1', 'http://192.168.1.1']) assert.throws(() => new LocalHttp(url))
  const http = new LocalHttp('http://localhost:8080')
  await assert.rejects(http.post('//example.org/', {}, new AbortController().signal), /origine/)
})
