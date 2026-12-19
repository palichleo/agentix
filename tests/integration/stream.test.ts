import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import { test, type TestContext } from 'node:test'
import { ConversationAgent, ToolLoopAgent } from '#agents'
import { EventBus, Lifecycle } from '#core'
import { LocalChatProvider, LlamaServer, llamaArguments, type LlamaProfile } from '#inference'
import { fastestDraft, NativeEngine } from '#native'
import { Orchestrator } from '#orchestrator'
import { job, model, server } from '../fixtures/support.js'

const execution = { signal: new AbortController().signal, progress() {} }
const streamingJob = () => {
  const request = job()
  request.model.streaming = true
  return request
}

function packet(delta: object, finish_reason: string | null = null) {
  return 'data: ' + JSON.stringify({ choices: [{ index: 0, delta, finish_reason }] }) + '\r\n\r\n'
}
const end = packet({}, 'stop') + 'data: [DONE]\n\n'

function response(text: string) {
  const bytes = Buffer.from(text)
  const stream = new ReadableStream<Uint8Array>({
    start(controller) {
      // Split even UTF-8 code points and CRLF so decoding cannot depend on chunk boundaries.
      for (const byte of bytes) controller.enqueue(Uint8Array.of(byte))
      controller.close()
    },
  })
  return new Response(stream, { headers: { 'content-type': 'text/event-stream; charset=utf-8' } })
}

async function setup(t: TestContext, body: string) {
  const url = await server(t, (req, data) => {
    assert.equal(req.headers.get('accept'), 'text/event-stream')
    assert.equal(data['stream'], true)
    assert.deepEqual(data['stream_options'], { include_usage: true })
    return response(body)
  })
  const chat = new LocalChatProvider(url)
  const planner = new NativeEngine([{ ...model('test', chat.engine), streaming: true }])
  const app = new Orchestrator({
    planner, agents: [new ConversationAgent([chat])], persona: 'Français', bus: new EventBus(),
  })
  const lifecycle = new Lifecycle([planner, app])
  await lifecycle.start()
  t.after(() => lifecycle.stop())
  return { app, planner }
}

test('les modes de réflexion réservent de la place à la réponse sur chaque requête NemoChonk', async t => {
  const sent: unknown[] = []
  const url = await server(t, (_, data) => {
    sent.push([data['reasoning_effort'], data['reasoning_budget_tokens'], data['max_tokens']])
    return response(packet({ content: 'ok' }) + end)
  })
  const profile: LlamaProfile = JSON.parse(readFileSync('config/nemochonk.example.json', 'utf8'))
  const chat = new LocalChatProvider(url, undefined, 120000, profile.preset)
  const planner = new NativeEngine([{ ...model('test', chat.engine), reasoning: true, streaming: true,
    outputTokens: 4096, contextTokens: 98304 }])
  const app = new Orchestrator({ planner, agents: [new ConversationAgent([chat])], persona: 'FR', bus: new EventBus() })
  const lifecycle = new Lifecycle([planner, app])
  await lifecycle.start()
  t.after(() => lifecycle.stop())
  for (const thinking of ['instant', 'medium', 'high', 'ultra'] as const) {
    const request = { sessionId: 's', input: 'test', thinking }
    assert.equal((await app.submit(request).done).status, 'completed')
  }
  assert.equal((await app.submit({ sessionId: 's', input: 'ultra' }).done).status, 'completed')
  assert.deepEqual(sent, [['low', 0, 4096], ['low', 256, 4096], ['high', 1024, 4096],
    ['max', 2048, 4096], ['low', 256, 4096]])
})

test('le budget suit les étapes avec outils et protège les petits profils', async t => {
  const sent: unknown[] = []
  const url = await server(t, (_, data) => {
    sent.push([data['reasoning_budget_tokens'], data['chat_template_kwargs'], data['max_tokens']])
    if (sent.length === 1) return response(packet({ tool_calls: [{ index: 0, id: '1', type: 'function',
      function: { name: 'read', arguments: '{}' } }] }, 'tool_calls') + 'data: [DONE]\n\n')
    return response(packet({ content: 'ok' }) + end)
  })
  const chat = new LocalChatProvider(url, undefined, 120000, 'qwen4-opencode')
  const planner = new NativeEngine([{ ...model('test', chat.engine), reasoning: true }])
  const agent = new ToolLoopAgent([chat], [{ spec: { name: 'read', description: 'Lire', parameters: {} },
    permission: 'read', async run() { return 'lu' } }])
  const app = new Orchestrator({ planner, agents: [agent], persona: 'FR', bus: new EventBus() })
  const lifecycle = new Lifecycle([planner, app])
  await lifecycle.start()
  t.after(() => lifecycle.stop())
  for (const thinking of ['ultra', 'instant'] as const) {
    const request = { sessionId: 's', input: 'test', thinking, onMetrics() {} }
    assert.equal((await app.submit(request).done).status, 'completed')
  }
  assert.deepEqual(sent, [[128, { enable_thinking: true }, 256], [128, { enable_thinking: true }, 256],
    [0, { enable_thinking: false }, 256]])
})

test('le flux UTF-8 ne publie que le texte et persiste les mesures du dernier paquet', async t => {
  const { app, planner } = await setup(t, ': keepalive\r\n\r\n' +
    packet({ role: 'assistant', reasoning_content: 'privé', content: null }) +
    packet({ content: 'Été ' }) + packet({ content: '🌍' }, 'stop') +
    'data: {"choices":[], "usage":{"prompt_tokens":42,"completion_tokens":3},\n' +
    'data: "timings":{"predicted_per_second":55.5}}\n\ndata: [DONE]\n\n')
  const parts: string[] = []
  const task = app.submit({ sessionId: 's', input: 'test', onText: fragment => parts.push(fragment) })
  const result = await task.done
  assert.equal(result.status, 'completed')
  assert.deepEqual(parts, ['Été ', '🌍'])
  assert.equal(result.result.text, 'Été 🌍')
  const last = (await planner.events('s')).at(-1)
  assert.equal(last?.type, 'TaskCompleted')
  assert.equal(last.payload.inputTokens, 42)
  assert.equal(last.payload.outputTokens, 3)
  assert.equal(last.payload.outputTokensPerSecond, 55.5)
  assert.ok(Number.isInteger(last.payload.firstTextMs))
  assert.equal((await planner.timeline('s'))[0]?.content, 'Été 🌍')
})

test('les mesures arrivent avant la fin du texte et le bilan inclut déjà le cache', async t => {
  const { app } = await setup(t,
    'data: {"choices":[],"timings":{"cache_n":5,"prompt_n":20,"predicted_n":1,"predicted_per_second":12.5}}\n\n' +
    packet({ content: 'Salut' }, 'stop') +
    'data: {"choices":[],"usage":{"prompt_tokens":25,"completion_tokens":2},"timings":{"predicted_per_second":33}}\n\ndata: [DONE]\n\n')
  const seen: unknown[] = []
  const task = app.submit({ sessionId: 'live', input: 'question', onText: text => seen.push(text), onMetrics: m => seen.push(m) })
  assert.equal((await task.done).status, 'completed')
  assert.deepEqual(seen, [
    { cached: 5, prompt: 20, generated: 1, rate: 12.5 }, 'Salut',
    { cached: 0, prompt: 25, generated: 2, rate: 33 },
  ])
})

test('l’Atelier reçoit les mesures mais attend la validation complète des appels fragmentés', async t => {
  const first = packet({ tool_calls: [{ index: 0, id: 'a', type: 'function', function: { name: 'read_file', arguments: '{' } }] })
  const last = packet({ tool_calls: [{ index: 0, function: { arguments: '"path":"test"}' } }] }, 'tool_calls')
  const bodies = [
    first + last + 'data: [DONE]\n\n', first + last, first + end,
    first + packet({ tool_calls: [{ index: 0, id: 'b', function: { arguments: '}' } }] }, 'tool_calls') + 'data: [DONE]\n\n',
  ]
  const url = await server(t, (_, data) => {
    assert.equal(data['stream'], true)
    assert.equal(data['timings_per_token'], true)
    return response('data: {"choices":[],"timings":{"prompt_n":5,"predicted_n":2,"predicted_per_second":20}}\n\n' + bodies.shift())
  })
  const chat = new LocalChatProvider(url)
  let count = 0
  const step = () => chat.step({ model: 'test', messages: [], tools: [], maxTokens: 50 }, {
    ...execution, onText: () => assert.fail('fragment privé'), onMetrics: () => { count++ },
  })
  assert.deepEqual((await step()).toolCalls, [{ id: 'a', name: 'read_file', arguments: '{"path":"test"}' }])
  assert.equal(count, 1)
  await assert.rejects(step(), /interrompu/)
  await assert.rejects(step(), /inattendue/)
  await assert.rejects(step(), /invalide/)
})

test('les fragments d’outils hors ordre ou espacés sont assemblés par leur indice', async t => {
  const body = packet({ tool_calls: [{ index: 2, id: 'c', type: 'function', function: { name: 'read_file', arguments: '{"path":' } }] }) +
    packet({ tool_calls: [{ index: 0, id: 'a', type: 'function', function: { name: 'list_files', arguments: '{}' } },
      { index: 2, function: { arguments: '"x"}' } }] }) +
    packet({ tool_calls: [{ index: 1, id: 'b', type: 'function', function: { name: 'read_file', arguments: '{"path":"y"}' } }] }, 'tool_calls') +
    'data: [DONE]\n\n'
  const url = await server(t, () => response(body))
  const result = await new LocalChatProvider(url).step(
    { model: 'test', messages: [], tools: [], maxTokens: 50 }, { ...execution, onMetrics() {} })
  assert.deepEqual(result.toolCalls, [
    { id: 'a', name: 'list_files', arguments: '{}' },
    { id: 'b', name: 'read_file', arguments: '{"path":"y"}' },
    { id: 'c', name: 'read_file', arguments: '{"path":"x"}' },
  ])
})

test('les erreurs de format d’appel portent un nom récupérable par l’agent', async t => {
  const body = packet({ tool_calls: [{ index: 128, id: 'a', type: 'function', function: { name: 'read_file', arguments: '{}' } }] }, 'tool_calls') +
    'data: [DONE]\n\n'
  const url = await server(t, () => response(body))
  await assert.rejects(
    new LocalChatProvider(url).step({ model: 'test', messages: [], tools: [], maxTokens: 50 }, { ...execution, onMetrics() {} }),
    (error: Error) => error.name === 'MalformedToolCall' && /Index d’outil invalide/.test(error.message),
  )
})

test('les aperçus Atelier séparent raisonnement, texte et écriture sans exécuter un appel interrompu', async t => {
  const args = '{"path":"x.ts","new":"const a'
  const url = await server(t, () => response(
    packet({ reasoning_content: 'analyse locale' }) + packet({ content: 'Je modifie x.ts.' }) +
    packet({ tool_calls: [{ index: 0, id: 'a', type: 'function', function: { name: 'replace_text', arguments: args } }] }),
  ))
  const seen: unknown[] = []
  await assert.rejects(new LocalChatProvider(url).step({ model: 'test', messages: [], tools: [], maxTokens: 50 }, {
    ...execution, onText: () => assert.fail('hors discussion'), onMetrics() {}, onPreview: p => seen.push(p),
  }), /interrompu/)
  assert.deepEqual(seen, [{ reasoning: 'analyse locale' }, { message: 'Je modifie x.ts.' }, { name: 'replace_text', args }])
})

test('interrompre le flux à la première partie exclut la suite et toute mémorisation', async t => {
  const { app, planner } = await setup(t, packet({ content: 'début' }) + packet({ content: 'fin' }) + end)
  const parts: string[] = []
  const task = app.submit({ sessionId: 's', input: 'test', onText(fragment) {
    parts.push(fragment)
    task.cancel()
  } })
  assert.equal((await task.done).status, 'cancelled')
  assert.deepEqual(parts, ['début'])
  assert.deepEqual(await planner.timeline('s'), [])
  assert.equal((await planner.events('s')).at(-1)?.type, 'TaskCancelled')
})

test('une fin de connexion sans [DONE] ne devient pas un échange', async t => {
  const { app, planner } = await setup(t, packet({ content: 'partiel' }, 'stop'))
  const outcome = await app.submit({ sessionId: 's', input: 'test' }).done
  assert.equal(outcome.status, 'failed')
  assert.deepEqual(await planner.timeline('s'), [])
  assert.equal((await planner.events('s')).at(-1)?.type, 'TaskFailed')
})

test('la limite de sortie refuse le texte et les outils incomplets avec un diagnostic distinct', async t => {
  const url = await server(t, (_, data) => data['stream']
    ? response(packet({ tool_calls: [{ index: 0, id: '1', type: 'function',
      function: { name: 'write_file', arguments: '{' } }] }, 'length') + 'data: [DONE]\n\n')
    : Response.json({ choices: [{ message: { content: 'coupé' }, finish_reason: 'length' }] }))
  const chat = new LocalChatProvider(url)
  await assert.rejects(chat.generate(job(), execution), { name: 'OutputLimit', message: /réponse plus courte/ })
  await assert.rejects(chat.step({ model: 'test', messages: [], tools: [], maxTokens: 50 },
    { ...execution, onMetrics() {} }), { name: 'OutputLimit', message: /outil.*non exécuté/ })
})

test('le flux refuse les erreurs, réponses tronquées et appels d’outil', async t => {
  const cases = [
    'data: {"error":"secret"}\n\n',
    'data: {secret\n\n',
    packet({ content: 'incomplet' }, 'length') + end,
    packet({ content: 'incomplet' }) + 'data: [DONE]\n\n',
    packet({ tool_calls: [{}] }, 'tool_calls') + end,
    packet({ tool_calls: [{}], content: 'texte' }, 'stop') + 'data: [DONE]\n\n',
    packet({ reasoning_content: 'secret' }) + end,
  ]
  let i = 0
  const url = await server(t, () => response(cases[i++]!))
  const chat = new LocalChatProvider(url)
  for (const _ of cases) {
    await assert.rejects(chat.generate(streamingJob(), execution),
      (error: Error) => !error.message.includes('secret'))
  }
  assert.equal(i, cases.length)
})

test('le profil Qwen reprend les paramètres OpenCode sur un seul GPU sans changer les 9B', () => {
  const profile: LlamaProfile = {
    id: 'qwen4-35b-a3b', file: 'Qwen4-35B-A3B-Abliterated-Q4_K_M.gguf', server: 'llama-server',
    preset: 'qwen4-opencode', contextTokens: 65536, outputTokens: 16384, requiredMib: 9600,
  }
  const settings = llamaArguments(profile)
  const flag = (args: string[], name: string) => {
    assert.equal(args.filter(x => x === name).length, 1, name)
    return args[args.indexOf(name) + 1]
  }
  for (const [name, value] of Object.entries({
    '--model': profile.file, '--host': '127.0.0.1', '--port': '0', '--fit': 'off', '--split-mode': 'none',
    '--device': 'CUDA0', '--parallel': '1', '--ctx-size': '65536', '--gpu-layers': '99', '--n-cpu-moe': '32',
    '--override-tensor': 'per_layer_token_embd=CPU', '--cache-type-v': 'q8_0', '--cache-type-k': 'q8_0',
    '--flash-attn': 'on', '--batch-size': '4096', '--ubatch-size': '2048',
    '--spec-type': 'draft-mtp', '--spec-draft-n-max': '2', '--reasoning-format': 'deepseek',
    '--temp': '1.0', '--top-p': '0.95', '--top-k': '20', '--min-p': '0',
  })) assert.equal(flag(settings, name), value, name)
  for (const name of ['--offline', '--no-agent', '--no-ui', '--no-mmproj', '--jinja', '--no-reasoning-preserve']) {
    assert.ok(settings.includes(name))
  }
  assert.ok(!settings.includes('--reasoning'))
  assert.equal(flag(llamaArguments(profile, 8), '--n-cpu-moe'), '8')
  assert.equal(flag(llamaArguments(profile, 0), '--n-cpu-moe'), '0')
  assert.ok(!settings.includes('--cache-reuse'))
  assert.ok(!llamaArguments(profile, 0, 0).includes('--spec-type'))
  assert.equal(flag(llamaArguments(profile, 1, 3), '--spec-draft-n-max'), '3')
  assert.throws(() => llamaArguments(profile, 41), /invalide/)
  assert.throws(() => llamaArguments(profile, 0, 5), /invalide/)
  const dense = { ...profile }
  delete dense.preset
  const original = llamaArguments(dense)
  assert.equal(flag(original, '--reasoning'), 'off')
  assert.equal(flag(original, '--gpu-layers'), 'all')
  assert.ok(!original.includes('--override-tensor') && !original.includes('--spec-type'))
})

test('NemoChonk utilise 98 304 tokens sans MTP sur deux GPU, en texte et en vision', async () => {
  const profile: LlamaProfile = JSON.parse(readFileSync('config/nemochonk.example.json', 'utf8'))
  assert.equal(profile.contextTokens - profile.outputTokens, 94208)
  const server = new LlamaServer(profile)
  assert.equal(server.experts, undefined)
  assert.equal(server.pair?.secondaryMib, 10000)
  const uuid = 'GPU-00000000-0000-0000-0000-000000000000'
  await assert.rejects(server.start(uuid, execution.signal), /NVIDIA/)
  await assert.rejects(server.start([uuid, uuid], execution.signal), /NVIDIA/)
  for (const vision of [false, true]) {
    const args = llamaArguments(profile, undefined, undefined, vision)
    for (const layers of vision ? [14, 15] : [10, 11]) {
      const fallback = llamaArguments(profile, layers, undefined, vision)
      assert.equal(fallback[fallback.indexOf('--n-cpu-moe') + 1], String(layers))
      assert.equal(fallback[fallback.indexOf('--ctx-size') + 1], '98304')
    }
    assert.throws(() => llamaArguments(profile, 8, undefined, vision), /invalide/)
    for (const [flag, expected] of Object.entries({
      '--host': '127.0.0.1', '--port': '0', '--device': 'CUDA0,CUDA1', '--split-mode': 'layer',
      '--tensor-split': '29,13', '--gpu-layers': 'all', '--n-cpu-moe': vision ? '13' : '9',
      '--ctx-size': '98304', '--parallel': '1', '--fit': 'off',
      ...(vision ? { '--mmproj': profile.mmproj, '--mmproj-device': 'CUDA0' } : {}),
    })) {
      assert.equal(args.filter(x => x === flag).length, 1)
      assert.equal(args[args.indexOf(flag) + 1], expected)
    }
    assert.equal(args.includes('--no-mmproj'), !vision)
    assert.equal(args.includes('--mmproj'), vision)
    assert.ok(args.includes('--offline') && args.includes('--no-agent'))
    assert.ok(!args.includes('--spec-type') && !args.includes('--override-tensor'))
    assert.ok(!args.some(arg => arg.startsWith('--spec-draft') || arg === 'draft-mtp'))
  }
})

test('la calibration native compare les mêmes volumes et refuse un cache incomplet', async () => {
  const samples = [[4547, 4518], [3944, 3679], [3462, 3490], [3835, 3502], [5183, 3864]]
  assert.equal(await fastestDraft(samples), 2)
  await assert.rejects(fastestDraft(samples.slice(1)))
  await assert.rejects(fastestDraft([[0, 0], ...samples.slice(1)]))
})

test('un serveur manquant ne lance aucune simulation et son arrêt est idempotent', async () => {
  const llama = new LlamaServer({
    file: 'missing.gguf', id: 'test', server: 'missing-test-directory/llama-server',
    contextTokens: 4096, outputTokens: 128, requiredMib: 8000,
  })
  await assert.rejects(llama.start('GPU-00000000-0000-0000-0000-000000000000', execution.signal), /inaccessible/)
  await assert.rejects(llama.generate(streamingJob(), execution), /indisponible/)
  await llama.stop()
  await llama.stop()
})

test('image locale uniquement sur le message utilisateur, en discussion et en atelier', async t => {
  const image = 'data:image/jpeg;base64,/9j/2Q=='
  const profile: LlamaProfile = { server: 'llama-server', file: 'Q.gguf', id: 'Q', contextTokens: 8192,
    outputTokens: 1024, requiredMib: 1024, mmproj: 'vision.gguf' }
  assert.ok(llamaArguments(profile).includes('--no-mmproj'))
  const args = llamaArguments(profile, 0, 0, true)
  assert.ok(!args.includes('--no-mmproj'))
  assert.equal(args[args.indexOf('--mmproj') + 1], profile.mmproj)
  const local = new LlamaServer(profile)
  assert.throws(() => local.setImage('file:///etc/secret'), /invalide/)
  assert.throws(() => local.setImage('https://example.com/image.jpg'), /invalide/)
  local.setImage(image)
  assert.ok(local.vision)
  local.setImage(undefined)
  assert.ok(!local.vision)
  let calls = 0
  const url = await server(t, (_req, body) => {
    const messages = body['messages'] as { role: string, content: unknown }[]
    const user = messages.find(m => m.role === 'user')!
    if (++calls < 3) assert.deepEqual(user.content, [
      { type: 'image_url', image_url: { url: image } }, { type: 'text', text: job().prompt },
    ])
    else assert.equal(user.content, job().prompt)
    assert.ok(messages.filter(m => m.role !== 'user').every(m => typeof m.content === 'string'))
    return Response.json({ choices: [{ finish_reason: 'stop', message: { content: 'ok' } }] })
  })
  const chat = new LocalChatProvider(url)
  await chat.generate(job(), execution, image)
  await chat.step({ model: 'Q', maxTokens: 512, tools: [], messages: [
    { role: 'system', content: 'Test' }, { role: 'user', content: job().prompt },
  ] }, execution, image)
  await chat.generate(job(), execution)
  assert.equal(calls, 3)
})
