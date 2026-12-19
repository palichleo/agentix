import { readFileSync } from 'node:fs'
import { fileURLToPath } from 'node:url'
import { resolve } from 'node:path'
import { EventBus, Lifecycle, type Agent, type Intent, type Model, type ThinkingMode } from '#core'
import { CodingAgent, ConversationAgent } from '#agents'
import { LocalChatProvider, MockProvider, type LlamaServer } from '#inference'
import { OpenCodeV1 } from '#integrations'
import { NativeEngine } from '#native'
import { Orchestrator } from '#orchestrator'
import type { Workshop } from './workshop.js'

const root = fileURLToPath(new URL('../../../', import.meta.url))
const defaults: Record<string, unknown> = JSON.parse(readFileSync(resolve(root, 'config/defaults.json'), 'utf8'))

function setting(name: string, env: string): string {
  const value = process.env[env] ?? defaults[name]
  if (typeof value !== 'string' || !value.trim()) throw new Error('Configuration invalide : ' + name)
  return value
}

export function thinkingMode(value: unknown): ThinkingMode {
  if (value === 'instant' || value === 'medium' || value === 'high' || value === 'ultra') return value
  throw new Error('Mode de réflexion attendu (instant, medium, high ou ultra)')
}

export function integer(name: string, env: string): number {
  const number = Number(process.env[env] ?? defaults[name])
  if (!Number.isSafeInteger(number) || number < 0) throw new Error('Configuration invalide : ' + name)
  return number
}

function descriptor(id: string, engine: string, intent: Intent, local?: LlamaServer): Model {
  return {
    id, engine, inputs: local?.profile.mmproj ? ['text', 'image'] : ['text'], outputs: ['text'], languages: [],
    capabilities: [intent], priority: 0, streaming: !!local,
    contextTokens: local?.profile.contextTokens ?? integer('contextTokens', 'ASSISTANT_CONTEXT'),
    outputTokens: local?.profile.outputTokens ?? integer('outputTokens', 'ASSISTANT_OUTPUT'),
    tools: local ? true : null,
    reasoning: local ? true : null,
    fullDuplex: null, quantization: local?.profile.preset
      ? /(?:UD-)?(?:IQ|Q)\d_[A-Z0-9_]+/i.exec(local.profile.file.split(/[\\/]/).at(-1) ?? '')?.[0] ?? null : null,
    estimatedMib: local?.profile.requiredMib ?? null, measuredMib: null, hardware: [],
  }
}

export function runtime(demo: boolean, local?: LlamaServer, check = false, workshop?: Workshop) {
  const env = process.env
  const chatModel = demo ? undefined : local?.profile.id ?? env['ASSISTANT_MODEL']?.trim()
  const chat = local ?? (chatModel ? new LocalChatProvider(setting('chatOrigin', 'ASSISTANT_URL'), env['ASSISTANT_TOKEN'])
    : new MockProvider())
  const conversation = new ConversationAgent([chat])
  const agents: Agent[] = [workshop && local ? workshop.agent(local, conversation) : conversation]
  const models = [descriptor(chatModel || 'simulation', chat.engine, 'conversation', local)]
  const codeModel = env['ASSISTANT_CODE_MODEL']?.trim()
  const provider = env['ASSISTANT_CODE_PROVIDER']?.trim()
  if (!demo && !check && codeModel && provider) {
    const password = env['OPENCODE_SERVER_PASSWORD']
    const code = new OpenCodeV1(setting('codeOrigin', 'ASSISTANT_CODE_URL'), provider,
      password ? { username: env['OPENCODE_SERVER_USERNAME'] || 'opencode', password } : undefined)
    agents.push(new CodingAgent(code))
    models.push(descriptor(codeModel, code.engine, 'coding'))
  }
  const database = check ? ':memory:' : setting('database', 'ASSISTANT_DB')
  const planner = new NativeEngine(models, database === ':memory:' ? database : resolve(root, database))
  const sessionId = check ? 'check' : demo ? 'demo' : (env['ASSISTANT_SESSION'] || (chatModel ? 'local' : 'simulation'))
  const bus = new EventBus()
  const orchestrator = new Orchestrator({
    confirm: async ({ permission, tool }) => !!workshop?.active && !!local &&
      (permission === 'read' || (permission === 'write' && ['replace_text', 'write_file', 'delete_file'].includes(tool))),
    bus, planner, agents, persona: check ? 'Réponds en français.' : setting('persona', 'ASSISTANT_PERSONA'),
  })
  const lifecycle = new Lifecycle([planner, orchestrator])
  return { bus, orchestrator, planner, sessionId, lifecycle }
}
