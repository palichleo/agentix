import assert from 'node:assert/strict'
import type { Intent, Job, Model } from '#core'
import { createServer } from 'node:http'
import { once } from 'node:events'
import type { TestContext } from 'node:test'
import { mkdtempSync, rmSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'

export function model(id = 'test', engine = 'mock', intent: Intent = 'conversation'): Model {
  return {
    id, engine, inputs: ['text'], outputs: ['text'], languages: ['fr'], capabilities: [intent],
    contextTokens: 4096, outputTokens: 256, priority: 1, tools: null, streaming: false,
    reasoning: null, fullDuplex: null, estimatedMib: null, measuredMib: null, quantization: null, hardware: [],
  }
}

export function job(): Job {
  return {
    agent: 'conversation', model: model(), system: 'Français', user: 'Test',
    prompt: 'Souvenirs JSON :\n{"content":"souvenir"}\n\nDemande :\nTest',
    context: { ids: ['abc'], excerpt: 'souvenir', estimatedTokens: 23 },
  }
}

export function database(t: TestContext): string {
  const temp = mkdtempSync(join(tmpdir(), 'assistant-test-'))
  t.after(() => rmSync(temp, { recursive: true, force: true, maxRetries: 3 }))
  return join(temp, 'memory.sqlite')
}

type Handler = (req: Request, body: Record<string, unknown>) => Response | Promise<Response>

export async function server(t: TestContext, handle: Handler) {
  async function respond(req: Request) {
    const raw = await req.text()
    return handle(req, raw ? JSON.parse(raw) : {})
  }
  if (process.env['ASSISTANT_TEST_TCP'] !== '1') {
    const url = 'http://127.0.0.1:4096'
    t.mock.method(globalThis, 'fetch', async (input: string | URL | Request, options: RequestInit) => {
      const req = new Request(input, options)
      assert.equal(new URL(req.url).origin, url)
      assert.equal(req.method, 'POST')
      assert.equal(req.redirect, 'error')
      req.signal.throwIfAborted()
      return respond(req)
    })
    return url
  }
  const errors: unknown[] = []
  const fixture = createServer(async (req, res) => {
    try {
      let body = ''
      req.setEncoding('utf8')
      for await (const chunk of req) body += chunk
      const controller = new AbortController()
      res.on('close', () => controller.abort())
      const request = new Request('http://' + req.headers.host + req.url, {
        method: req.method ?? 'POST', headers: new Headers(req.headers as Record<string, string>),
        signal: controller.signal, body,
      })
      const response = await respond(request)
      res.writeHead(response.status, Object.fromEntries(response.headers.entries()))
      if (response.body) {
        for await (const chunk of response.body) {
          if (res.destroyed) break
          res.write(chunk)
        }
      }
      res.end()
    } catch (error) {
      if (!res.destroyed) {
        errors.push(error)
        res.writeHead(500).end()
      }
    }
  })
  fixture.listen(0, '127.0.0.1')
  await once(fixture, 'listening')
  t.after(() => {
    fixture.close()
    fixture.closeAllConnections()
    if (errors.length) throw new AggregateError(errors)
  })
  const address = fixture.address()
  if (!address || typeof address === 'string') throw new Error('Port absent')
  return 'http://127.0.0.1:' + address.port
}
