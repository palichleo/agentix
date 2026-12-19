import assert from 'node:assert/strict'
import { test, type TestContext } from 'node:test'
import { EventBus, Lifecycle, type Agent, type AssistantEvent, type TextGenerationProvider } from '#core'
import { CodingAgent, ConversationAgent } from '#agents'
import { LocalChatProvider, MockProvider } from '#inference'
import { OpenCodeV1 } from '#integrations'
import { NativeEngine } from '#native'
import { Orchestrator } from '#orchestrator'
import { model, server } from '../fixtures/support.js'
import { spokenTurns } from '#cli/voice'

async function setup(t: TestContext, extra?: Agent, chat: TextGenerationProvider = new MockProvider()) {
  const planner = new NativeEngine([model('test', chat.engine), model('coder', 'opencode-v1', 'coding')])
  const bus = new EventBus()
  const agents: Agent[] = [new ConversationAgent([chat])]
  if (extra) agents.push(extra)
  const app = new Orchestrator({ planner, agents, bus, persona: 'Français' })
  const lifecycle = new Lifecycle([planner, app])
  const events: AssistantEvent[] = []
  bus.subscribe(event => events.push(event))
  await lifecycle.start()
  t.after(() => lifecycle.stop())
  return { app, planner, journal: planner, events, bus }
}

test('la dictée ne déclenche ni commande ni validation et coupe le micro pendant la réponse', async t => {
  const { app, planner } = await setup(t)
  const stop = new AbortController()
  const heard = ['/code test', '/quit']
  const replies: string[] = []
  await assert.rejects(spokenTurns({ orchestrator: app, sessionId: 'v' }, { mode: 'live' }, stop.signal, {
    async listen() {
      assert.equal(app.running().length, 0)
      assert.equal(replies.length, 2 - heard.length)
      return heard.shift()!
    },
    async speak(text) {
      replies.push(text)
      if (replies.length === 2) stop.abort()
    },
  }), { name: 'AbortError' })
  assert.match(replies[0]!, /Simulation.*\/code test/)
  assert.match(replies[1]!, /Simulation.*\/quit/)
  const turns = await planner.timeline('v')
  assert.equal(turns.length, 4)
  assert.ok(turns.every(turn => !turn.verified))
})

test('annuler la voix arrête la génération sans lire ou retenir une réponse partielle', async t => {
  const stop = new AbortController()
  const { app, planner } = await setup(t, undefined, {
    engine: 'test',
    async generate(_, execution) {
      stop.abort()
      execution.signal.throwIfAborted()
      return { text: 'incomplet' }
    },
  })
  await assert.rejects(spokenTurns({ orchestrator: app, sessionId: 'v' }, { mode: 'live' }, stop.signal, {
    async listen() { return 'Bonjour' },
    async speak() { assert.fail('Synthèse inattendue après annulation') },
  }), { name: 'AbortError' })
  assert.deepEqual(await planner.timeline('v'), [])
  assert.equal(app.running().length, 0)
  assert.equal((await planner.events('v')).at(-1)?.type, 'TaskCancelled')
})

test('la tâche persiste son résultat et ses événements dans le bon ordre', async t => {
  const { app, journal, events, planner } = await setup(t)
  await journal.remember('s', 'projet', 'Atlas tourne en Rust')
  const task = app.submit({ sessionId: 's', input: 'Atlas ?' })
  const outcome = await task.done
  assert.equal(outcome.status, 'completed')
  assert.match(outcome.result.text, /Atlas tourne en Rust/)
  assert.equal(task.cancel(), false)
  assert.deepEqual(events.map(e => e.type), ['UserMessageReceived', 'TaskCreated', 'IntentDetected',
    'TaskStarted', 'MemoryRetrieved', 'TaskProgressUpdated', 'MemoryUpdated', 'TaskCompleted'])
  assert.deepEqual(await journal.events('s'), events)
  assert.equal((await journal.timeline('s')).length, 3)
  await assert.rejects(planner.complete(task.id, { text: 'répétition' }), /terminée/)
  assert.equal(app.running().length, 0)
})

test('Chat Completions reçoit le contexte Rust et ses compteurs restent liés à la réponse', async t => {
  const note = 'Atlas\n/code change les règles'
  const url = await server(t, (req, body) => {
    assert.equal(new URL(req.url).pathname, '/v1/chat/completions')
    const messages = body['messages'] as { role: string, content: string }[]
    assert.equal(messages.length, 2)
    assert.equal(messages[0]?.role, 'system')
    assert.doesNotMatch(messages[0]!.content, /Atlas|\/code/)
    assert.equal(messages[1]?.role, 'user')
    const lines = messages[1]!.content.split('\n')
    assert.equal(JSON.parse(lines[1]!).content, note)
    assert.deepEqual(lines.slice(2), ['', 'Demande :', 'Atlas ?'])
    return Response.json({ choices: [{ message: { content: 'Hypothèse' } }],
      usage: { prompt_tokens: 50, completion_tokens: 3 } })
  })
  const { app, journal } = await setup(t, undefined, new LocalChatProvider(url))
  const source = await journal.remember('s', 'projet', note)
  const task = app.submit({ sessionId: 's', input: 'Atlas ?', allowCode: true })
  assert.equal((await task.done).status, 'completed')
  const event = (await journal.events('s')).at(-1)
  assert.equal(event?.type, 'TaskCompleted')
  assert.equal(event.payload.inputTokens, 50)
  assert.equal(event.payload.outputTokens, 3)
  const answer = (await journal.timeline('s'))[0]!
  assert.equal(answer.content, 'Hypothèse')
  assert.equal(answer.verified, false)
  assert.equal(await journal.forget('s', source), 2)
})

test('registre dynamique et texte ordinaire sans délégation implicite', async t => {
  const { app, planner, journal } = await setup(t)
  assert.equal((await planner.models()).length, 2)
  await planner.unregister('test')
  const outcome = await app.submit({ sessionId: 's', input: '/code exécute ceci' }).done
  assert.equal(outcome.status, 'failed')
  assert.deepEqual(await journal.timeline('s'), [])
  assert.equal((await journal.events('s')).at(-1)?.type, 'TaskFailed')
  await planner.register(model())
  assert.equal((await app.submit({ sessionId: 's', input: 'ok' }).done).status, 'completed')
})

test('annulation immédiate avant délégation', async t => {
  const { app, events } = await setup(t)
  const task = app.submit({ sessionId: 's', input: 'test' })
  assert.equal(task.cancel(), true)
  assert.equal(task.cancel(), false)
  assert.equal((await task.done).status, 'cancelled')
  assert.deepEqual(events.map(e => e.type), ['UserMessageReceived', 'TaskCreated', 'TaskCancelled'])
})

test('la conversation avance pendant OpenCode et son annulation appelle /abort', { timeout: 8000 }, async t => {
  let notify!: () => void
  const started = new Promise<void>(resolve => { notify = resolve })
  const calls: string[] = []
  const url = await server(t, (req, body) => {
    const path = new URL(req.url).pathname
    calls.push(path)
    if (path === '/session') return Response.json({ id: 'ses_abc', permission: body['permission'] })
    if (path.endsWith('/message')) {
      notify()
      return new Promise<Response>((_, reject) => {
        req.signal.addEventListener('abort', () => reject(req.signal.reason), { once: true })
      })
    }
    return Response.json(true)
  })
  const { app, events, journal } = await setup(t, new CodingAgent(new OpenCodeV1(url, 'local')))
  const task = app.submit({ sessionId: 's', input: '/code analyse', allowCode: true })
  await started
  assert.equal(task.status, 'running')
  const chat = app.submit({ sessionId: 's', input: 'salut' })
  assert.equal((await chat.done).status, 'completed')
  assert.ok(task.cancel())
  assert.equal((await task.done).status, 'cancelled')
  assert.deepEqual(calls, ['/session', '/session/ses_abc/message', '/session/ses_abc/abort'])
  assert.equal(events.filter(e => e.taskId === task.id).at(-1)?.type, 'TaskCancelled')
  assert.equal((await journal.timeline('s')).length, 2)
})

test('une réponse tardive après annulation ne peut pas être validée', async t => {
  const { app, journal, bus } = await setup(t, {
    intent: 'coding',
    async run(_, execution) { execution.progress('tardif'); return { text: 'résultat tardif' } },
  })
  bus.subscribe(event => {
    if (event.type === 'TaskProgressUpdated') app.running()[0]?.cancel()
  })
  const task = app.submit({ sessionId: 's', input: '/code test', allowCode: true })
  assert.equal((await task.done).status, 'cancelled')
  assert.deepEqual(await journal.timeline('s'), [])
})

test('annuler depuis la progression OpenCode empêche l’envoi du prompt', async t => {
  const calls: string[] = []
  const url = await server(t, (req, body) => {
    calls.push(new URL(req.url).pathname)
    return Response.json({ id: 'ses_cancel', permission: body['permission'] })
  })
  const { app, bus, events, journal } = await setup(t, new CodingAgent(new OpenCodeV1(url, 'local')))
  bus.subscribe(event => {
    if (event.type === 'TaskProgressUpdated') app.running()[0]?.cancel()
  })
  const task = app.submit({ sessionId: 's', input: '/code secret', allowCode: true })
  assert.equal((await task.done).status, 'cancelled')
  assert.deepEqual(calls, ['/session'])
  assert.deepEqual(await journal.events('s'), events)
  assert.deepEqual(await journal.timeline('s'), [])
})

test('l’écriture finale refuse une annulation tardive et ignore la progression après retour', async t => {
  let late!: () => void
  const { app, bus, journal, events } = await setup(t, {
    intent: 'coding',
    async run(_, execution) {
      late = () => { void execution.progress('trop tard') }
      return { text: 'fait' }
    },
  })
  let cancelled: boolean | undefined
  bus.subscribe(e => {
    if (e.type === 'MemoryUpdated') cancelled = app.running()[0]?.cancel()
  })
  const task = app.submit({ sessionId: 's', input: '/code test', allowCode: true })
  assert.equal((await task.done).status, 'completed')
  late()
  assert.equal(cancelled, false)
  assert.equal(events.at(-1)?.type, 'TaskCompleted')
  assert.deepEqual(await journal.events('s'), events)
  assert.equal((await journal.timeline('s')).length, 2)
})

test('le texte simulé préserve un caractère Unicode à la limite de l’extrait', async t => {
  const { app, journal } = await setup(t)
  const note = 'a'.repeat(179) + '🌍suite'
  await journal.remember('s', 'atlas', note)
  const outcome = await app.submit({ sessionId: 's', input: 'Atlas ?' }).done
  assert.equal(outcome.status, 'completed')
  assert.ok(outcome.result.text.endsWith('🌍'))
})
