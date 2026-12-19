import assert from 'node:assert/strict'
import { test } from 'node:test'
import { LocalChatProvider } from '#inference'
import { OpenCodeV1 } from '#integrations'
import { job, server } from '../fixtures/support.js'

const execution = { signal: new AbortController().signal, progress() {} }

test('Chat Completions local envoie les rôles, la limite et les souvenirs', async t => {
  const url = await server(t, (req, body) => {
    assert.equal(req.method, 'POST')
    assert.equal(new URL(req.url).pathname, '/v1/chat/completions')
    assert.equal(req.headers.get('authorization'), 'Bearer local-test')
    assert.equal(body['model'], 'test')
    assert.equal(body['max_tokens'], 256)
    assert.equal(body['stream'], false)
    const messages = body['messages'] as { role: string, content: string }[]
    assert.deepEqual(messages.map(x => x.role), ['system', 'user'])
    assert.equal(messages[1]!.content, job().prompt)
    return Response.json({ choices: [{ message: { content: 'Réponse' } }],
      usage: { prompt_tokens: 40, completion_tokens: 2 } })
  })
  const result = await new LocalChatProvider(url, 'local-test').generate(job(), execution)
  assert.deepEqual(result, { text: 'Réponse', usage: { inputTokens: 40, outputTokens: 2 } })
})

test('réponse vide, redirection et erreur HTTP sont refusées sans exposer le corps', async t => {
  let calls = 0
  const url = await server(t, () => {
    calls++
    if (calls === 1) return Response.json({ choices: [] })
    if (calls === 2) return new Response(null, { status: 307, headers: { location: '/elsewhere' } })
    return new Response('secret', { status: 500 })
  })
  const provider = new LocalChatProvider(url)
  await assert.rejects(provider.generate(job(), execution), /Aucun choix/)
  await assert.rejects(provider.generate(job(), execution))
  await assert.rejects(provider.generate(job(), execution), { message: 'Serveur local HTTP 500' })
  assert.equal(calls, 3)
})

test('OpenCode V1 crée une session restreinte et extrait uniquement les parties texte', async t => {
  const paths: string[] = []
  const url = await server(t, (req, body) => {
    paths.push(new URL(req.url).pathname)
    assert.equal(req.headers.get('authorization'), 'Basic ' + Buffer.from('opencode:test').toString('base64'))
    if (new URL(req.url).pathname === '/session') {
      assert.deepEqual((body['permission'] as unknown[])[0], { permission: '*', pattern: '*', action: 'deny' })
      return Response.json({ id: 'ses_123', permission: body['permission'] })
    } else {
      assert.equal(body['agent'], 'plan')
      assert.deepEqual(body['parts'], [{ type: 'text', text: job().prompt }])
      assert.deepEqual(body['model'], { providerID: 'local', modelID: 'test' })
      return Response.json({ info: { role: 'assistant' }, parts: [
        { type: 'reasoning', text: 'privé' }, { type: 'text', text: 'Plan' }, { type: 'text', text: 'fin' },
      ] })
    }
  })
  const code = new OpenCodeV1(url, 'local', { username: 'opencode', password: 'test' })
  assert.equal((await code.analyze(job(), execution)).text, 'Plan\nfin')
  assert.deepEqual(paths, ['/session', '/session/ses_123/message'])
})

test('un serveur OpenCode qui ignore les permissions ne reçoit pas le prompt', async t => {
  let calls = 0
  const url = await server(t, req => {
    calls++
    assert.equal(new URL(req.url).pathname, '/session')
    return Response.json({ id: 'ses_123' })
  })
  await assert.rejects(new OpenCodeV1(url, 'local').analyze(job(), execution), /restrictions/)
  assert.equal(calls, 1)
})

test('une erreur applicative OpenCode dans un HTTP 200 ne devient pas un résultat', async t => {
  const url = await server(t, (req, body) => {
    return Response.json(new URL(req.url).pathname === '/session' ? { id: 'ses_x', permission: body['permission'] } :
      { info: { role: 'assistant', error: { name: 'APIError' } }, parts: [{ type: 'text', text: 'partiel' }] })
  })
  await assert.rejects(new OpenCodeV1(url, 'local').analyze(job(), execution), /Échec/)
})
