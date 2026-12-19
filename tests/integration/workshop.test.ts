import assert from 'node:assert/strict'
import { test } from 'node:test'
import { Workshop } from '#cli/workshop'
import type { Agent, StepProvider } from '#core'
import { job } from '../fixtures/support.js'

const fallback: Agent = { intent: 'conversation', async run() { throw new Error('inattendu') } }
const input = { ...job(), user: 'Dictée sur la deuxième carte', thinking: { mode: 'medium' as const, tokens: 256 } }
const write = { id: 'a', name: 'write_file', arguments: JSON.stringify({ path: 'apps/a.ts', content: 'abc' }) }

function harness(step: StepProvider['step'], finish = false) {
  const calls: unknown[] = []
  const controller = new AbortController()
  const workshop = new Workshop((kind, data) => {
    if (kind === 'context') workshop.receive({ drop: 0, summary: 'Données locales', finish, direct: finish })
    if (kind === 'tool') { calls.push(data); workshop.receive({ draft: true }) }
    if (kind === 'checkStep') {
      const { answer } = data as { answer: string | null }
      workshop.receive(answer === null ? { ok: true } :
        answer.startsWith('{') ? { retry: 'answer' } : { text: answer + ' · vérifié' })
    }
  })
  workshop.active = true
  const agent = workshop.agent({ engine: 'mock', step }, fallback)
  const run = () => agent.run(input, { signal: controller.signal, progress() {}, confirm: async () => true })
  return { calls, controller, workshop, run }
}

test('Atelier conserve la demande et ne rejoue ni le texte JSON ni la première écriture', async () => {
  let n = 0
  const h = harness(async request => {
    assert.equal(request.messages.filter(m => m.role === 'user').length, 1)
    assert.ok(request.messages[1]?.content.endsWith(input.user))
    n++
    if (n === 1) return { text: '', toolCalls: [write] }
    if (n === 2) throw Object.assign(new Error('Index invalide'), { name: 'MalformedToolCall' })
    assert.equal(request.thinking?.tokens, 0)
    assert.equal(request.messages.at(-1)?.role, 'tool')
    if (n === 3) {
      assert.match(request.messages[0]!.content, /appel précédent/)
      return { text: JSON.stringify({ tool: 'write_file', args: {} }), toolCalls: [] }
    }
    assert.equal(request.tools.length, 0)
    assert.doesNotMatch(request.messages[0]!.content, /appel précédent/)
    return { text: 'Bilan', toolCalls: [] }
  })
  assert.equal((await h.run()).text, 'Bilan · vérifié')
  assert.equal(n, 4)
  assert.equal(h.calls.length, 1)
})

test('Atelier interrompt seulement la génération répétitive et ignore ses appels tardifs', async () => {
  let n = 0
  const h = harness(async (request, execution) => {
    if (++n === 1) {
      h.workshop.stopThinking()
      assert.equal(execution.signal.aborted, true)
      return { text: '', toolCalls: [write] }
    }
    assert.equal(execution.signal.aborted, false)
    assert.equal(request.thinking?.tokens, 0)
    return { text: 'Bloqué', toolCalls: [] }
  })
  assert.equal((await h.run()).text, 'Bloqué · vérifié')
  assert.equal(h.calls.length, 0)
  assert.equal(n, 2)
})

test('Atelier respecte une annulation concurrente sans relance', async () => {
  let n = 0
  const h = harness(async () => {
    n++
    h.workshop.stopThinking()
    h.controller.abort()
    return { text: '', toolCalls: [write] }
  })
  await assert.rejects(h.run(), { name: 'AbortError' })
  assert.equal(n, 1)
  assert.equal(h.calls.length, 0)
})

test('Atelier refuse un outil en phase de bilan même si le fournisseur ignore la liste vide', async () => {
  const h = harness(async request => {
    assert.deepEqual(request.tools, [])
    assert.equal(request.thinking?.tokens, 0)
    return { text: '', toolCalls: [write] }
  }, true)
  await assert.rejects(h.run(), /Bilan attendu/)
  assert.equal(h.calls.length, 0)
})

test('les faux appels persistants échouent sans réponse enregistrable', async () => {
  let n = 0
  const h = harness(async () => {
    n++
    return { text: '{"tool":"write_file","args":{}}', toolCalls: [] }
  })
  await assert.rejects(h.run(), /Bilan incohérent/)
  assert.equal(n, 3)
  assert.equal(h.calls.length, 0)
})
