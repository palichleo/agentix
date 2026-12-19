import assert from 'node:assert/strict'
import { test } from 'node:test'
import { EventBus, Lifecycle, type Execution, type Job, type StepProvider, type Tool } from '#core'
import { ToolLoopAgent } from '#agents'
import { LocalChatProvider, MockProvider } from '#inference'
import { NativeEngine } from '#native'
import { Orchestrator } from '#orchestrator'
import { job, model, server } from '../fixtures/support.js'

const execution = (): Execution => ({ signal: new AbortController().signal, progress() {} })

const tool = (permission: Tool<never, unknown>['permission'], output: unknown): Tool<never, unknown> => ({
  spec: { name: 'heure', description: 'Heure locale', parameters: { type: 'object' } },
  permission,
  async run() { return output },
})

function manySteps(count: number): StepProvider {
  return {
    engine: 'mock',
    async step({ messages }) {
      const n = messages.filter(m => m.role === 'tool').length
      assert.equal(messages.length, 2 + 2 * n)
      return n === count ? { text: 'Terminé', toolCalls: [] } : {
        text: '', toolCalls: [{ id: 'call-' + n, name: 'heure', arguments: '{}' }],
      }
    },
  }
}

test('la boucle conserve le contexte pendant 128 appels et rend la réponse finale', async () => {
  let runs = 0
  const read = { ...tool('read', ''), async run() { return ++runs } }
  const agent = new ToolLoopAgent([manySteps(128)], [read])
  assert.equal((await agent.run(job(), execution())).text, 'Terminé')
  assert.equal(runs, 128)
})

test('l’arrêt manuel interrompt une boucle qui ne produit jamais de réponse finale', async () => {
  const control = new AbortController()
  let runs = 0
  const read = { ...tool('read', ''), async run() { if (++runs === 17) control.abort() } }
  const agent = new ToolLoopAgent([manySteps(Infinity)], [read])
  await assert.rejects(agent.run(job(), { ...execution(), signal: control.signal }), { name: 'AbortError' })
  assert.equal(runs, 17)
})

test('LocalChatProvider.step transmet les outils et relaie les appels et résultats', async t => {
  const requests: { model: string }[] = []
  const url = await server(t, (_req, body) => {
    const messages = body['messages'] as { role: string, content: string, tool_call_id?: string, tool_calls?: unknown }[]
    requests.push({ model: String(body['model']) })
    if (!messages.some(message => message.role === 'tool')) {
      assert.equal(body['model'], 'test')
      assert.equal(body['stream'], false)
      const tools = body['tools'] as { type: string, function: { name: string } }[]
      assert.deepEqual(tools.map(entry => entry.function.name), ['heure'])
      return Response.json({
        choices: [{
          message: { content: null, tool_calls: [{ id: 'call-1', type: 'function',
            function: { name: 'heure', arguments: '{}' } }] },
          finish_reason: 'tool_calls',
        }],
        usage: { prompt_tokens: 10, completion_tokens: 2 },
      })
    }
    assert.deepEqual(messages.map(message => message.role), ['system', 'user', 'assistant', 'tool'])
    assert.equal(messages[2]?.tool_calls && (messages[2]!.tool_calls as { id: string }[])[0]!.id, 'call-1')
    assert.equal(messages[3]?.tool_call_id, 'call-1')
    assert.equal(messages[3]?.content, '12:00')
    return Response.json({ choices: [{ message: { content: 'Il est midi' }, finish_reason: 'stop' }],
      usage: { prompt_tokens: 12, completion_tokens: 3 } })
  })
  const provider = new LocalChatProvider(url)
  // Le modèle réel du test doit annoncer le moteur du fournisseur d’étapes.
  const localJob: Job = { ...job(), model: model('test', provider.engine) }
  const agent = new ToolLoopAgent([provider], [tool('read', '12:00')])
  const outcome = await agent.run(localJob, execution())
  assert.equal(outcome.text, 'Il est midi')
  assert.deepEqual(outcome.usage, { inputTokens: 12, outputTokens: 3 })
  assert.equal(requests.length, 2)
})

test('LocalChatProvider.step refuse les réponses d’outil illisibles', async t => {
  let calls = 0
  const url = await server(t, () => {
    calls += 1
    if (calls === 1) {
      return Response.json({
        choices: [{ message: { content: null, tool_calls: [] }, finish_reason: 'tool_calls' }],
      })
    }
    return Response.json({ choices: [{
      message: { content: null, tool_calls: [{ id: 'x', function: { name: 'heure', arguments: 7 } }] },
      finish_reason: 'stop',
    }] })
  })
  const provider = new LocalChatProvider(url)
  await assert.rejects(provider.step({ model: 'test', maxTokens: 8, messages: [
    { role: 'system', content: 's' }, { role: 'user', content: 'u' },
  ], tools: [{ name: 'heure', description: '', parameters: {} }] }, execution()), /Appel d’outil annoncé sans détail/)
  await assert.rejects(provider.step({ model: 'test', maxTokens: 8, messages: [
    { role: 'system', content: 's' }, { role: 'user', content: 'u' },
  ], tools: [{ name: 'heure', description: '', parameters: {} }] }, execution()), /Appel d’outil invalide/)
})

test('la boucle d’outils transmet le résultat à la simulation', async () => {
  const agent = new ToolLoopAgent([new MockProvider()], [tool('read', '12:00')])
  const outcome = await agent.run(job(), execution())
  assert.match(outcome.text, /\[Simulation\] Reçu : 12:00/)
})

test('sans politique hôte seule la lecture passe, la confirmation gouverne le reste', async () => {
  const write = tool('write', 'écrit')
  const agent = new ToolLoopAgent([new MockProvider()], [write])
  const outcome = await agent.run(job(), execution())
  assert.match(outcome.text, /refusé/)
  const confirmed: { tool: string, permission: string }[] = []
  const allowed = await new ToolLoopAgent([new MockProvider()], [write]).run(job(), {
    ...execution(),
    confirm: async request => {
      confirmed.push({ tool: request.tool, permission: request.permission })
      return true
    },
  })
  assert.match(allowed.text, /écrit/)
  assert.deepEqual(confirmed, [{ tool: 'heure', permission: 'write' }])
  const denied = await new ToolLoopAgent([new MockProvider()], [write]).run(job(), {
    ...execution(),
    confirm: async () => false,
  })
  assert.match(denied.text, /refusé/)
})

test('l’orchestrateur journalise PermissionRequested et transmet la politique à l’agent', async t => {
  const planner = new NativeEngine([model('test', 'mock')])
  const bus = new EventBus()
  const events: string[] = []
  bus.subscribe(event => events.push(event.type))
  const app = new Orchestrator({
    planner, bus, persona: 'Français',
    agents: [new ToolLoopAgent([new MockProvider()], [tool('write', 'écrit')])],
    confirm: async ({ tool: name, permission }) => {
      assert.equal(name, 'heure')
      assert.equal(permission, 'write')
      return true
    },
  })
  const lifecycle = new Lifecycle([planner, app])
  await lifecycle.start()
  t.after(() => lifecycle.stop())
  const task = app.submit({ sessionId: 's', input: 'Quelle heure ?' })
  const outcome = await task.done
  assert.equal(outcome.status, 'completed')
  assert.match(outcome.result.text, /écrit/)
  assert.ok(events.includes('PermissionRequested'))
  const journal = await planner.events('s')
  assert.deepEqual(journal.map(event => event.type), events)
  const permission = journal.find(event => event.type === 'PermissionRequested')
  assert.deepEqual(permission?.payload, { tool: 'heure', permission: 'write' })
})

test('un provider sans outil déclaré répond directement', async () => {
  const agent = new ToolLoopAgent([new MockProvider()], [])
  const outcome = await agent.run(job(), execution())
  assert.match(outcome.text, /\[Simulation\] Reçu/)
})

test('une annulation pendant la confirmation empêche tout effet de bord', async () => {
  const control = new AbortController()
  let runs = 0
  const write = { ...tool('write', ''), async run() { runs++ } }
  const agent = new ToolLoopAgent([new MockProvider()], [write])
  await assert.rejects(agent.run(job(), {
    ...execution(), signal: control.signal, confirm: async () => { control.abort(); return true },
  }), { name: 'AbortError' })
  assert.equal(runs, 0)
})

test('la politique par défaut journalise aussi un refus et ne lance aucune écriture', async t => {
  const planner = new NativeEngine([model('test', 'mock')])
  let runs = 0
  const write = { ...tool('write', ''), async run() { runs++ } }
  const app = new Orchestrator({
    planner, bus: new EventBus(), persona: 'Français',
    agents: [new ToolLoopAgent([new MockProvider()], [write])],
  })
  const lifecycle = new Lifecycle([planner, app])
  await lifecycle.start()
  t.after(() => lifecycle.stop())
  const outcome = await app.submit({ sessionId: 's', input: 'Test' }).done
  assert.equal(outcome.status, 'completed')
  assert.match(outcome.result.text, /refusé/)
  assert.equal(runs, 0)
  assert.equal((await planner.events('s')).filter(e => e.type === 'PermissionRequested').length, 1)
})

test('le résultat est borné en octets UTF-8 avec son marqueur, sans couper un caractère', async () => {
  const agent = new ToolLoopAgent([new MockProvider()], [tool('read', 'é🦀'.repeat(250_000))])
  const { text } = await agent.run(job(), execution())
  const result = text.slice('[Simulation] Reçu : '.length)
  assert.ok(Buffer.byteLength(result) <= 1_048_576)
  assert.ok(result.endsWith('[tronqué]') && !result.includes('�'))
})

test('un même appel répété dans une réponse ne peut pas exécuter deux écritures', async t => {
  const call = { id: 'a', type: 'function', function: { name: 'heure', arguments: '{}' } }
  const url = await server(t, () => Response.json({
    choices: [{ finish_reason: 'tool_calls', message: { tool_calls: [call, call] } }],
  }))
  const provider = new LocalChatProvider(url)
  await assert.rejects(provider.step({ model: 'test', maxTokens: 10, tools: [], messages: [] }, execution()), /invalide/)
})

test('le garde-fou plafonne les restaurations et le volume de lecture par tour', async () => {
  const executed: string[] = []
  let turn = 0
  const provider: StepProvider = {
    engine: 'mock',
    async step({ messages }) {
      turn++
      if (turn === 1) return {
        text: '',
        toolCalls: Array.from({ length: 20 }, (_, i) => ({ id: 'r' + i, name: 'restore_read', arguments: '{}' })),
      }
      const tools = messages.filter(message => message.role === 'tool')
      assert.equal(tools.length, 20)
      assert.equal(tools.filter(message => message.content.includes('refusé')).length, 4)
      return { text: 'Terminé', toolCalls: [] }
    },
  }
  const restore: Tool<never, unknown> = {
    spec: { name: 'restore_read', description: 'Lecture archivée', parameters: { type: 'object' } },
    permission: 'read',
    async run() { executed.push('restore'); return 'court' },
  }
  const agent = new ToolLoopAgent([provider], [restore], undefined, {
    maxCallsPerTurn: { restore_read: 16 },
    maxReadCharsPerTurn: 65_536,
    dedupeTools: ['restore_read'],
    dedupeMinChars: 512,
  })
  assert.equal((await agent.run(job(), execution())).text, 'Terminé')
  assert.equal(executed.length, 16)
})

test('le garde-fou limite le volume de lecture par tour', async () => {
  let turn = 0
  const provider: StepProvider = {
    engine: 'mock',
    async step({ messages }) {
      turn++
      if (turn === 1) return {
        text: '',
        toolCalls: [0, 1, 2].map(i => ({ id: 'l' + i, name: 'read_file', arguments: '{}' })),
      }
      const tools = messages.filter(message => message.role === 'tool')
      assert.equal(tools.length, 3)
      assert.ok(!tools[0]!.content.includes('refusé'))
      assert.ok(!tools[1]!.content.includes('refusé'))
      assert.match(tools[2]!.content, /refusé/)
      return { text: 'Terminé', toolCalls: [] }
    },
  }
  const read: Tool<never, unknown> = {
    spec: { name: 'read_file', description: 'Lecture', parameters: { type: 'object' } },
    permission: 'read',
    async run() { return 'x'.repeat(30_000) },
  }
  const agent = new ToolLoopAgent([provider], [read], undefined, { maxReadCharsPerTurn: 65_536 })
  assert.equal((await agent.run(job(), execution())).text, 'Terminé')
})

test('une première lecture plus longue que le plafond passe, les suivantes sont refusées', async () => {
  let turn = 0
  const provider: StepProvider = {
    engine: 'mock',
    async step({ messages }) {
      turn++
      if (turn === 1) return {
        text: '',
        toolCalls: [0, 1].map(i => ({ id: 'b' + i, name: 'read_file', arguments: '{}' })),
      }
      const tools = messages.filter(message => message.role === 'tool')
      assert.equal(tools[0]!.content.length, 70_000)
      assert.match(tools[1]!.content, /refusé/)
      return { text: 'Terminé', toolCalls: [] }
    },
  }
  let calls = 0
  const read: Tool<never, unknown> = {
    spec: { name: 'read_file', description: 'Lecture', parameters: { type: 'object' } },
    permission: 'read',
    async run() { return calls++ === 0 ? 'z'.repeat(70_000) : 'court' },
  }
  const agent = new ToolLoopAgent([provider], [read], undefined, { maxReadCharsPerTurn: 65_536 })
  assert.equal((await agent.run(job(), execution())).text, 'Terminé')
})

test('le garde-fou ne renvoie pas deux fois le même contenu de restauration', async () => {
  let turn = 0
  const provider: StepProvider = {
    engine: 'mock',
    async step({ messages }) {
      turn++
      if (turn === 1) return {
        text: '',
        toolCalls: [0, 1].map(i => ({ id: 'd' + i, name: 'restore_read', arguments: '{}' })),
      }
      const tools = messages.filter(message => message.role === 'tool')
      assert.equal(tools.length, 2)
      assert.equal(tools[0]!.content.length, 1000)
      assert.match(tools[1]!.content, /déjà fourni/)
      return { text: 'Terminé', toolCalls: [] }
    },
  }
  const restore: Tool<never, unknown> = {
    spec: { name: 'restore_read', description: 'Lecture archivée', parameters: { type: 'object' } },
    permission: 'read',
    async run() { return 'y'.repeat(1000) },
  }
  const agent = new ToolLoopAgent([provider], [restore], undefined, {
    dedupeTools: ['restore_read'],
    dedupeMinChars: 512,
  })
  assert.equal((await agent.run(job(), execution())).text, 'Terminé')
})

test('une erreur de format d’appel d’outil est retentée avec un rappel au modèle', async () => {
  let attempts = 0
  const provider: StepProvider = {
    engine: 'mock',
    async step({ messages }) {
      attempts++
      if (attempts === 1) {
        const error = new Error('Index d’outil invalide')
        error.name = 'MalformedToolCall'
        throw error
      }
      if (attempts === 2) {
        assert.deepEqual(messages.filter(m => m.role === 'user').map(m => m.content), [job().prompt])
        assert.match(messages[0]!.content, /appel précédent/)
        assert.doesNotMatch(messages[0]!.content, /Index d’outil/)
        return { text: '', toolCalls: [{ id: 'c1', name: 'heure', arguments: '{}' }] }
      }
      assert.equal(messages[0]!.content, job().system)
      assert.deepEqual(messages.map(m => m.role), ['system', 'user', 'assistant', 'tool'])
      return { text: 'Rétabli', toolCalls: [] }
    },
  }
  let runs = 0
  const read = { ...tool('read', ''), async run() { runs++; return 'ok' } }
  const agent = new ToolLoopAgent([provider], [read])
  assert.equal((await agent.run(job(), execution())).text, 'Rétabli')
  assert.equal(attempts, 3)
  assert.equal(runs, 1)
})

test('après trois formats d’appel invalides la tâche échoue clairement, sans retenter les autres erreurs', async () => {
  let attempts = 0
  const malformed: StepProvider = {
    engine: 'mock',
    async step() {
      attempts++
      const error = new Error('Fragment d’outil invalide')
      error.name = 'MalformedToolCall'
      throw error
    },
  }
  const agent = new ToolLoopAgent([malformed], [tool('read', 'ok')])
  await assert.rejects(agent.run(job(), execution()), /Format d’appel d’outil invalide après 3 tentatives/)
  assert.equal(attempts, 3)
  let failures = 0
  const broken: StepProvider = {
    engine: 'mock',
    async step() {
      failures++
      throw new Error('Serveur local HTTP 500')
    },
  }
  await assert.rejects(new ToolLoopAgent([broken], [tool('read', 'ok')]).run(job(), execution()), /HTTP 500/)
  assert.equal(failures, 1)
})

test('un dépassement de contexte recompresse sans rejouer les écritures ni masquer les autres 400', async t => {
  let requests = 0, writes = 0, retries = 0
  const url = await server(t, (_req, body) => {
    requests++
    if (requests === 1) return Response.json({ choices: [{ finish_reason: 'tool_calls', message: { tool_calls: [
      { id: 'a', type: 'function', function: { name: 'heure', arguments: '{}' } },
    ] } }] })
    if (requests === 2) return Response.json({ error: { type: 'exceed_context_size_error' } }, { status: 400 })
    if (requests === 3) {
      assert.equal((body['messages'] as unknown[]).length, 2)
      return Response.json({ choices: [{ finish_reason: 'stop', message: { content: 'ok' } }] })
    }
    return Response.json({ error: { message: 'Données confidentielles' } }, { status: 400 })
  })
  const provider = new LocalChatProvider(url)
  const agent = new ToolLoopAgent([provider], [{ ...tool('write', ''), async run() { return ++writes } }],
    async (request, _job, _execution, _used, force) => {
      if (!force) return request.messages
      retries++
      return request.messages.slice(0, 2)
    })
  const input = { ...job(), model: model('test', provider.engine) }
  const run = () => agent.run(input, { ...execution(), confirm: async () => true })
  assert.equal((await run()).text, 'ok')
  assert.equal(writes, 1)
  assert.equal(retries, 1)
  await assert.rejects(run(), { message: 'Serveur local HTTP 400' })
  assert.equal(requests, 4)
})
