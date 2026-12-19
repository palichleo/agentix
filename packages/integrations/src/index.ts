import type { CodingEngine, Execution, Generation, Job } from '#core'
import { LocalHttp, record } from '#transport'

// The server must echo these exact session rules before receiving any user data.
const rules = [
  { permission: '*', pattern: '*', action: 'deny' },
  ...['read', 'glob', 'grep', 'list'].map(permission => ({ permission, pattern: '*', action: 'allow' })),
  { permission: 'read', pattern: '*.env*', action: 'deny' },
]

function checkRules(value: unknown): boolean {
  return Array.isArray(value) && value.length === rules.length && rules.every((rule, i) => {
    const entry = record(value[i])
    return entry['permission'] === rule.permission && entry['pattern'] === rule.pattern && entry['action'] === rule.action
  })
}

export class OpenCodeV1 implements CodingEngine {
  readonly engine = 'opencode-v1'
  private readonly http: LocalHttp

  constructor(origin: string, private readonly providerID: string, auth?: { username: string, password: string },
    private readonly timeoutMs = 300_000) {
    if (!providerID.trim()) throw new Error('Fournisseur OpenCode local requis')
    this.http = new LocalHttp(origin, auth
      ? 'Basic ' + Buffer.from(auth.username + ':' + auth.password).toString('base64') : undefined)
  }

  async analyze(job: Job, execution: Execution): Promise<Generation> {
    const signal = AbortSignal.any([execution.signal, AbortSignal.timeout(this.timeoutMs)])
    const session = record(await this.http.post('/session', {
      title: 'Agentix — analyse', permission: rules,
    }, signal))
    const id = session['id']
    if (typeof id !== 'string' || !/^[a-zA-Z0-9_-]+$/.test(id) || !checkRules(session['permission'])) {
      throw new Error('OpenCode V1 n’a pas confirmé les restrictions de session')
    }
    const route = '/session/' + id
    await execution.progress('Session OpenCode créée : ' + id)
    signal.throwIfAborted()
    let message: unknown
    try {
      message = await this.http.post(route + '/message', {
        model: { providerID: this.providerID, modelID: job.model.id },
        agent: 'plan', system: job.system,
        parts: [{ type: 'text', text: job.prompt }],
      }, signal)
      signal.throwIfAborted()
    } catch (error) {
      // A broken HTTP connection need not stop an agent on the other side.
      try {
        const stopped = await this.http.post(route + '/abort', undefined, AbortSignal.timeout(3000))
        if (stopped !== true) throw new Error()
      } catch {
        await execution.progress('Arrêt distant non confirmé pour ' + id)
      }
      throw error
    }
    const reply = record(message)
    const info = record(reply['info'])
    if (info['error'] || info['role'] !== 'assistant') throw new Error('Échec de la tâche OpenCode')
    const parts = reply['parts']
    if (!Array.isArray(parts)) throw new Error('Message OpenCode invalide')
    const text = parts.map(record).flatMap(part => part['type'] === 'text' && typeof part['text'] === 'string'
      ? [part['text']] : []).join('\n').trim()
    if (!text) throw new Error('Réponse OpenCode sans texte')
    return { text }
  }
}
