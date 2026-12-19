import type { Execution, Generation, Job, StepProvider, StepRequest, StepResult, TextGenerationProvider, Thinking, ToolCall } from '#core'
import { LocalHttp, record } from '#transport'

export type LlamaPreset = 'qwen4-opencode' | 'nemochonk-iq3'

function thinkingOptions(preset: LlamaPreset | undefined, thinking?: Thinking) {
  if (!thinking) return {}
  const { mode, tokens } = thinking
  // NemoChonk accepts only low/high/max and ignores enable_thinking.
  if (preset === 'nemochonk-iq3') {
    const effort = { instant: 'low', medium: 'low', high: 'high', ultra: 'max' }
    return { reasoning_effort: effort[mode], reasoning_budget_tokens: tokens }
  }
  return { chat_template_kwargs: { enable_thinking: tokens > 0 }, reasoning_budget_tokens: tokens }
}

function userContent(text: string, image?: string) {
  if (!image) return text
  if (image.length > 4_194_304 || !image.startsWith('data:image/jpeg;base64,/9j/')) throw new Error('Image locale attendue')
  return [{ type: 'image_url', image_url: { url: image } }, { type: 'text', text }]
}

export class LocalChatProvider implements TextGenerationProvider, StepProvider {
  readonly engine = 'openai-local'
  private readonly http: LocalHttp

  constructor(origin: string, token?: string, private readonly timeoutMs = 120_000, private readonly preset?: LlamaPreset) {
    this.http = new LocalHttp(origin, token ? 'Bearer ' + token : undefined)
  }

  async step(request: StepRequest, execution: Execution, image?: string): Promise<StepResult> {
    const signal = AbortSignal.any([execution.signal, AbortSignal.timeout(this.timeoutMs)])
    const body: Record<string, unknown> = {
      model: request.model, stream: false, max_tokens: request.maxTokens,
      ...thinkingOptions(this.preset, request.thinking),
      messages: request.messages.map(message => {
        const wire: Record<string, unknown> = { role: message.role, content: message.role === 'user' ? userContent(message.content, image) : message.content }
        if (message.tool_call_id !== undefined) wire['tool_call_id'] = message.tool_call_id
        if (message.tool_calls) {
          wire['tool_calls'] = message.tool_calls.map(call => ({
            id: call.id, type: 'function', function: { name: call.name, arguments: call.arguments },
          }))
        }
        return wire
      }),
    }
    if (request.tools.length) {
      body['tools'] = request.tools.map(({ name, description, parameters }) =>
        ({ type: 'function', function: { name, description, parameters } }))
    }
    if (execution.onMetrics) {
      const events = this.http.events('/v1/chat/completions', {
        ...body, stream: true, stream_options: { include_usage: true }, timings_per_token: true,
      }, signal)
      return readCompletion(events, execution, signal, true)
    }
    const response = record(await this.http.post('/v1/chat/completions', body, signal))
    const choices = response['choices']
    if (!Array.isArray(choices) || !choices.length) throw new Error('Aucun choix retourné')
    const choice = record(choices[0])
    const message = record(choice['message'])
    const content = message['content']
    if (content != null && typeof content !== 'string') throw new Error('Fragment de texte invalide')
    const reason = choice['finish_reason']
    if (reason === 'length') throw outputLimit(Array.isArray(message['tool_calls']) && message['tool_calls'].length > 0)
    const calls = toolCalls(message['tool_calls'])
    if (reason !== 'stop' && reason !== 'tool_calls') throw new Error('Fin de génération inattendue')
    if (calls.length && reason !== 'tool_calls') throw malformed('Appel d’outil inattendu')
    if (reason === 'tool_calls' && !calls.length) throw malformed('Appel d’outil annoncé sans détail')
    if (!calls.length && !(typeof content === 'string' && content.trim())) throw malformed('Réponse locale vide')
    const usage = tokenUsage(response['usage'])
    return usage ? { text: content ?? '', toolCalls: calls, usage } : { text: content ?? '', toolCalls: calls }
  }

  async generate(job: Job, execution: Execution, image?: string): Promise<Generation> {
    const signal = AbortSignal.any([execution.signal, AbortSignal.timeout(this.timeoutMs)])
    const body = {
      model: job.model.id, stream: job.model.streaming, max_tokens: job.model.outputTokens,
      ...thinkingOptions(this.preset, job.thinking),
      messages: [
        { role: 'system', content: job.system },
        { role: 'user', content: userContent(job.prompt, image) },
      ],
    }
    const route = '/v1/chat/completions'
    if (body.stream) {
      const events = this.http.events(route, { ...body, stream_options: { include_usage: true },
        ...(execution.onMetrics && { timings_per_token: true }) }, signal)
      const { text, usage } = await readCompletion(events, execution, signal, false)
      return usage ? { text, usage } : { text }
    }
    const response = record(await this.http.post(route, body, signal))
    const choices = response['choices']
    if (!Array.isArray(choices) || !choices.length) throw new Error('Aucun choix retourné')
    const choice = record(choices[0])
    if (choice['finish_reason'] === 'length') throw outputLimit(false)
    const text = record(choice['message'])['content']
    if (typeof text !== 'string' || !text.trim()) throw new Error('Réponse textuelle absente')
    const usage = tokenUsage(response['usage'])
    return usage ? { text, usage } : { text }
  }
}

function outputLimit(tool: boolean): Error {
  const error = new Error(tool
    ? 'Limite de tokens atteinte. Appel d’outil incomplet, non exécuté. Reprends avec des modifications plus petites.'
    : 'Limite de tokens atteinte. Demande une réponse plus courte ou réduis le mode de réflexion.')
  error.name = 'OutputLimit'
  return error
}

function malformed(message: string): Error {
  const error = new Error(message)
  error.name = 'MalformedToolCall'
  return error
}

function entry(value: unknown): Record<string, unknown> {
  if (!value || typeof value !== 'object' || Array.isArray(value)) throw malformed('Appels d’outil illisibles')
  return value as Record<string, unknown>
}

function callOf(value: unknown): ToolCall {
  const call = entry(value)
  const fn = entry(call['function'])
  const { id } = call
  const { name, arguments: args } = fn
  if (call['type'] !== 'function' || typeof id !== 'string' || !id.trim()
    || typeof name !== 'string' || !name.trim() || typeof args !== 'string') {
    throw malformed('Appel d’outil invalide')
  }
  return { id, name, arguments: args }
}

function toolCalls(value: unknown): ToolCall[] {
  if (value == null || (Array.isArray(value) && !value.length)) return []
  if (!Array.isArray(value)) throw malformed('Appels d’outil illisibles')
  const calls: ToolCall[] = []
  const ids = new Set<string>()
  for (const item of value) {
    const call = callOf(item)
    if (ids.has(call.id)) throw malformed('Appel d’outil invalide')
    ids.add(call.id)
    calls.push(call)
  }
  return calls
}

function tokenUsage(value: unknown): Generation['usage'] {
  if (!value) return undefined
  const usage = record(value)
  const inputTokens = usage['prompt_tokens']
  const outputTokens = usage['completion_tokens']
  if (typeof inputTokens === 'number' && Number.isSafeInteger(inputTokens) && inputTokens >= 0
    && typeof outputTokens === 'number' && Number.isSafeInteger(outputTokens) && outputTokens >= 0) {
    return { inputTokens, outputTokens }
  }
  return undefined
}

function count(value: unknown): value is number {
  return typeof value === 'number' && Number.isSafeInteger(value) && value >= 0
}

// Only the completed, validated calls can reach the tool loop.
// Fragments are indexed by the server: tolerate gaps and out-of-order indices,
// but reject contradictory content under the same index.
function mergeCalls(calls: Map<number, ToolCall>, fragments: unknown): number | undefined {
  if (!Array.isArray(fragments)) throw malformed('Appels d’outil illisibles')
  let last: number | undefined
  for (const fragment of fragments) {
    const item = entry(fragment)
    const index = item['index']
    if (!count(index) || index >= 128) throw malformed('Index d’outil invalide')
    last = index
    const call = calls.get(index)
    if (!call) {
      calls.set(index, callOf(item))
      continue
    }
    const fn = entry(item['function'])
    const args = fn['arguments']
    if ((item['id'] != null && item['id'] !== call.id) || (fn['name'] != null && fn['name'] !== call.name)
      || (item['type'] != null && item['type'] !== 'function') || typeof args !== 'string') {
      throw malformed('Fragment d’outil invalide')
    }
    calls.set(index, { ...call, arguments: call.arguments + args })
  }
  return last
}

async function readCompletion(events: AsyncIterable<string>, execution: Execution, signal: AbortSignal, workshop: boolean): Promise<StepResult> {
  const started = performance.now()
  const calls = new Map<number, ToolCall>()
  let lastReport = -Infinity
  let lastPreview = -Infinity
  let text = ''
  let bytes = 0
  let stopped = false
  let firstTextMs: number | undefined
  let rate: number | undefined
  let usage: Generation['usage']
  for await (const event of events) {
    signal.throwIfAborted()
    if (event === '[DONE]') {
      if (!stopped || (!text.trim() && !calls.size)) throw malformed('Réponse locale incomplète ou vide')
      const toolCalls = [...calls.entries()].sort(([a], [b]) => a - b).map(([, call]) => call)
      if (new Set(toolCalls.map(call => call.id)).size !== toolCalls.length) throw malformed('Identifiant d’outil dupliqué')
      if (usage && firstTextMs !== undefined) usage.firstTextMs = firstTextMs
      if (usage && rate !== undefined) usage.outputTokensPerSecond = rate
      return { text, toolCalls, usage }
    }
    let parsed: unknown
    try { parsed = JSON.parse(event) }
    catch { throw new Error('Événement JSON local invalide') }
    const packet = record(parsed)
    const choices = packet['choices']
    if (packet['error'] || !Array.isArray(choices)) throw new Error('Erreur du flux de génération')
    usage = tokenUsage(packet['usage']) ?? usage
    if (packet['timings']) {
      const timing = record(packet['timings'])
      const speed = timing['predicted_per_second']
      if (typeof speed === 'number' && Number.isFinite(speed) && speed > 0) rate = speed
      const cached = timing['cache_n'] ?? 0
      const prompt = timing['prompt_n']
      const generated = timing['predicted_n']
      if (!usage && execution.onMetrics && count(cached) && count(prompt) && count(generated)
        && performance.now() - lastReport >= 100) {
        execution.onMetrics({ cached, prompt, generated, rate: rate ?? null })
        lastReport = performance.now()
      }
    }
    // Final usage already includes the cached prefix.
    if (usage) execution.onMetrics?.({ cached: 0, prompt: usage.inputTokens, generated: usage.outputTokens, rate: rate ?? null })
    signal.throwIfAborted()
    if (!choices.length) continue
    const choice = record(choices[0])
    if (stopped || choices.length !== 1 || (choice['index'] ?? 0) !== 0) throw new Error('Choix de génération inattendu')
    const delta = record(choice['delta'])
    if (workshop && typeof delta['reasoning_content'] === 'string' && delta['reasoning_content']) {
      execution.onPreview?.({ reasoning: delta['reasoning_content'] })
      signal.throwIfAborted()
    }
    if (delta['function_call'] != null || (!workshop && delta['tool_calls'] != null)) {
      throw malformed('Appel d’outil inattendu dans la réponse textuelle')
    }
    if (delta['tool_calls'] != null) {
      bytes += Buffer.byteLength(JSON.stringify(delta['tool_calls']))
      if (bytes > 1_048_576) throw new Error('Résultat supérieur à 1 Mio')
      const index = mergeCalls(calls, delta['tool_calls'])
      const call = index === undefined ? undefined : calls.get(index)
      if (call && (call.name === 'write_file' || call.name === 'replace_text')
        && performance.now() - lastPreview >= 80) {
        execution.onPreview?.({ name: call.name, args: call.arguments })
        lastPreview = performance.now()
      }
    }
    const content = delta['content']
    if (content != null && typeof content !== 'string') throw new Error('Fragment de texte invalide')
    if (content) {
      firstTextMs ??= Math.round(performance.now() - started)
      bytes += Buffer.byteLength(content)
      if (bytes > 1_048_576) throw new Error('Résultat supérieur à 1 Mio')
      text += content
      if (workshop) execution.onPreview?.({ message: content })
      else execution.onText?.(content)
      signal.throwIfAborted()
    }
    const reason = choice['finish_reason']
    if (reason === 'length') throw outputLimit(calls.size > 0)
    if (reason != null && reason !== (calls.size ? 'tool_calls' : 'stop')) throw new Error('Fin de génération inattendue')
    stopped = reason != null
  }
  throw new Error('Flux local interrompu avant [DONE]')
}
