export function record(value: unknown): Record<string, unknown> {
  if (!value || typeof value !== 'object' || Array.isArray(value)) throw new Error('Objet JSON attendu')
  return value as Record<string, unknown>
}

export class LocalHttp {
  private readonly origin: string
  constructor(endpoint: string, private readonly authorization?: string) {
    const url = new URL(endpoint)
    if (!['http:', 'https:'].includes(url.protocol) || !['127.0.0.1', '[::1]', 'localhost'].includes(url.hostname)
      || url.username || url.password || url.pathname !== '/' || url.search || url.hash) {
      throw new Error('Origine locale attendue, sans chemin ni identifiants')
    }
    if (url.hostname === 'localhost') url.hostname = '127.0.0.1'
    this.origin = url.origin
  }

  private async request(method: 'POST' | 'GET', path: string, body: unknown, signal: AbortSignal,
    accept = 'application/json'): Promise<Response> {
    const url = new URL(path, this.origin)
    if (url.origin !== this.origin) throw new Error('Changement d’origine refusé')
    const response = await fetch(url, {
      method, signal, redirect: 'error',
      headers: { 'Content-Type': 'application/json', Accept: accept,
        ...(this.authorization ? { Authorization: this.authorization } : {}) },
      body: JSON.stringify(body),
    }).catch(() => {
      signal.throwIfAborted()
      throw new Error('Connexion locale impossible ou redirection refusée (' + this.origin + ')')
    })
    if (!response.ok) {
      if (response.status === 400 && response.body) {
        const reader = response.body.getReader()
        let detail = ''
        try {
          while (detail.length < 4096) {
            const chunk = await reader.read()
            if (chunk.done) break
            detail += new TextDecoder().decode(chunk.value.subarray(0, 4096 - detail.length))
          }
        } finally { await reader.cancel() }
        // Never forward server text, which may contain model input.
        if (/exceed_context_size|context_length_exceeded|exceeds? (?:the )?(?:available )?context|context (?:window|size|length).{0,50}(?:exceed|too small)|too many tokens/i.test(detail)) {
          const error = new Error('Serveur local HTTP 400 · contexte saturé')
          error.name = 'ContextOverflow'
          throw error
        }
      } else await response.body?.cancel()
      throw new Error('Serveur local HTTP ' + response.status)
    }
    return response
  }

  private async json(method: 'POST' | 'GET', path: string, body: unknown, signal: AbortSignal): Promise<unknown> {
    const response = await this.request(method, path, body, signal)
    try { return await response.json() as unknown }
    catch {
      signal.throwIfAborted()
      throw new Error('Réponse JSON locale invalide')
    }
  }

  get(path: string, signal: AbortSignal): Promise<unknown> {
    return this.json('GET', path, undefined, signal)
  }

  post(path: string, body: unknown, signal: AbortSignal): Promise<unknown> {
    return this.json('POST', path, body, signal)
  }

  async *events(path: string, body: unknown, signal: AbortSignal): AsyncGenerator<string> {
    const response = await this.request('POST', path, body, signal, 'text/event-stream')
    if (!response.body || !/^text\/event-stream(?:;|$)/i.test(response.headers.get('content-type') ?? '')) {
      await response.body?.cancel()
      throw new Error('Flux SSE attendu')
    }
    const reader = response.body.getReader()
    const decoder = new TextDecoder('utf-8', { fatal: true })
    const cancel = () => { void reader.cancel().catch(() => {}) }
    signal.addEventListener('abort', cancel, { once: true })
    let remaining = 16 * 1024 * 1024
    let buffer = ''
    let scanned = 0
    let data: string[] = []
    try {
      while (true) {
        signal.throwIfAborted()
        const { done, value } = await reader.read()
        signal.throwIfAborted()
        if (value) remaining -= value.byteLength
        if (remaining < 0) throw new Error('Flux SSE trop volumineux')
        buffer += decoder.decode(value, { stream: !done })
        // A CRLF delimiter and a UTF-8 character may both span two network chunks.
        let start = 0
        for (let i = scanned; i < buffer.length; i++) {
          if (buffer[i] !== '\n' && buffer[i] !== '\r') continue
          if (!done && buffer[i] === '\r' && i + 1 === buffer.length) break
          const line = buffer.slice(start, i)
          if (buffer[i] === '\r' && buffer[i + 1] === '\n') i++
          start = i + 1
          if (line === '' && data.length) {
            yield data.join('\n')
            data = []
          } else if (line.startsWith('data:')) data.push(line.slice(5).replace(/^ /, ''))
        }
        buffer = buffer.slice(start)
        scanned = buffer.endsWith('\r') ? buffer.length - 1 : buffer.length
        if (buffer.length > 1024 * 1024) throw new Error('Ligne SSE trop longue')
        if (done) return
      }
    } finally {
      signal.removeEventListener('abort', cancel)
      await reader.cancel().catch(() => {})
      reader.releaseLock()
    }
  }
}
