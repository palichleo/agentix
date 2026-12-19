import type { Agent, Execution, Generation, Job, StepMessage, StepProvider, StepRequest, StepResult, Tool, ToolCall } from '#core'

const MAX_RESULT_BYTES = 1_048_576
const MAX_RETRIES = 2

// Only the host can request a correction. Provider errors and tool results
// must never be copied into an instruction.
export class StepCorrection extends Error {
  constructor(readonly kind: 'reasoning' | 'answer', message: string) {
    super(message)
    this.name = kind === 'reasoning' ? 'ReasoningLoop' : 'InvalidWorkshopAnswer'
  }
}

function bounded(text: string): string {
  if (Buffer.byteLength(text) <= MAX_RESULT_BYTES) return text
  const suffix = '\n[tronqué]'
  const bytes = new Uint8Array(MAX_RESULT_BYTES - Buffer.byteLength(suffix))
  const { written } = new TextEncoder().encodeInto(text, bytes)
  return new TextDecoder().decode(bytes.subarray(0, written)) + suffix
}

function parseArguments(raw: string): Record<string, unknown> {
  let value: unknown
  try { value = JSON.parse(raw) }
  catch { throw new Error('Arguments JSON invalides') }
  if (!value || typeof value !== 'object' || Array.isArray(value)) {
    throw new Error('Objet JSON attendu')
  }
  return value as Record<string, unknown>
}

export interface ToolLoopGuard {
  readonly maxCallsPerTurn?: Readonly<Record<string, number>>
  readonly maxReadCharsPerTurn?: number
  readonly dedupeTools?: readonly string[]
  readonly dedupeMinChars?: number
}

function refused(reason: string): string {
  return JSON.stringify({ status: 'refusé', raison: reason })
}

export class ToolLoopAgent implements Agent {
  readonly intent = 'conversation'

  constructor(
    private readonly providers: readonly StepProvider[],
    private readonly tools: readonly Tool<never, unknown>[],
    private readonly prepare?: (request: StepRequest, job: Job, execution: Execution, used: number, force: boolean) => Promise<readonly StepMessage[]>,
    private readonly guard?: ToolLoopGuard,
  ) {}

  async run(job: Job, execution: Execution): Promise<Generation> {
    const provider = this.providers.find(p => p.engine === job.model.engine)
    if (!provider) throw new Error('Fournisseur d’étapes non enregistré')
    const messages: StepMessage[] = [
      { role: 'system', content: job.system },
      { role: 'user', content: job.prompt },
    ]
    let used = 0
    for (let steps = 1; ; steps++) {
      execution.signal.throwIfAborted()
      await execution.progress('Étape ' + steps + ' : génération')
      execution.signal.throwIfAborted()
      let correction = ''
      let finalOnly = false
      const step = async (force: boolean) => {
        const request = {
          model: job.model.id, maxTokens: job.model.outputTokens, messages, tools: this.tools.map(tool => tool.spec),
          ...(job.thinking && { thinking: job.thinking }),
        }
        if (this.prepare) {
          const next = await this.prepare(request, job, execution, used, force)
          execution.signal.throwIfAborted()
          if (next !== messages) messages.splice(0, messages.length, ...next)
        }
        if (!correction) return provider.step(request, execution)
        const system: StepMessage = { role: 'system', content: job.system + '\n' + correction }
        const result = await provider.step({
          ...request, messages: [system, ...messages.slice(1)],
          ...(finalOnly && { tools: [] }),
          ...(job.thinking && { thinking: { mode: 'instant' as const, tokens: 0 } }),
        }, execution)
        if (finalOnly && result.toolCalls.length) throw new Error('Bilan attendu sans outil.')
        return result
      }
      let result: StepResult
      let retries = 0
      for (;;) {
        try {
          result = await step(false).catch(error => {
            execution.signal.throwIfAborted()
            if (!this.prepare || !(error instanceof Error) || error.name !== 'ContextOverflow' || messages.length <= 2) throw error
            return step(true)
          })
          break
        } catch (error) {
          execution.signal.throwIfAborted()
          if (error instanceof StepCorrection) {
            if (retries >= MAX_RETRIES || error.kind === 'reasoning' && retries > 0) throw error
            finalOnly ||= error.kind === 'answer'
            correction = finalOnly
              ? 'Réponds uniquement en français à la demande initiale. Donne un bilan en prose fondé sur les changements réels et précise les limites. Aucun appel ni exemple JSON.'
              : 'Ne répète plus ton analyse. Reprends uniquement l’objectif initial. Agis avec les informations disponibles ou précise le blocage.'
            retries++
            await execution.progress(error.message)
            continue
          }
          if (!(error instanceof Error) || error.name !== 'MalformedToolCall' || finalOnly) throw error
          if (retries >= MAX_RETRIES) {
            const failure = new Error('Format d’appel d’outil invalide après ' + (retries + 1) + ' tentatives · ' + error.message)
            failure.name = 'MalformedToolCall'
            throw failure
          }
          retries++
          await execution.progress('Format d’appel d’outil invalide, nouvelle tentative ' + retries)
          correction = 'L’appel précédent a été écarté sans exécution. Continue uniquement la demande initiale. Si un outil est nécessaire, utilise le canal natif des outils. Ne reproduis aucun appel en texte.'
        }
      }
      used = result.usage?.inputTokens ?? 0
      execution.signal.throwIfAborted()
      const usage = result.usage
      const calls = result.toolCalls
      if (!calls.length) {
        const text = (result.text ?? '').trim()
        if (!text) throw new Error('Réponse textuelle absente')
        return usage ? { text, usage } : { text }
      }
      messages.push({ role: 'assistant', content: result.text ?? '', tool_calls: calls })
      const turnCalls = new Map<string, number>()
      let turnReadChars = 0
      for (const call of calls) {
        execution.signal.throwIfAborted()
        await execution.progress('Étape ' + steps + ' : outil ' + call.name)
        execution.signal.throwIfAborted()
        let content: string
        const maxCalls = this.guard?.maxCallsPerTurn?.[call.name]
        const count = turnCalls.get(call.name) ?? 0
        if (maxCalls !== undefined && count >= maxCalls) {
          content = refused('Garde-fou : ' + maxCalls + ' appels « ' + call.name + ' » maximum par tour.')
        } else {
          turnCalls.set(call.name, count + 1)
          content = bounded(await this.invoke(call, execution))
          const tool = this.tools.find(candidate => candidate.spec.name === call.name)
          if (tool?.permission === 'read') {
            if (this.guard?.dedupeTools?.includes(call.name)) {
              content = this.dedupe(content, messages)
            }
            const maxChars = this.guard?.maxReadCharsPerTurn
            if (maxChars !== undefined && turnReadChars > 0 && turnReadChars + content.length > maxChars) {
              content = refused('Garde-fou : volume de lecture maximal atteint pour ce tour (' + maxChars +
                ' caractères). Utilise read_lines ou search_code pour cibler les extraits.')
            } else {
              turnReadChars += content.length
            }
          }
        }
        messages.push({ role: 'tool', tool_call_id: call.id, content: bounded(content) })
      }
    }
  }

  private dedupe(content: string, messages: readonly StepMessage[]): string {
    if (content.length < (this.guard?.dedupeMinChars ?? 512)) return content
    const prior = messages.find(message => message.role === 'tool' && message.content === content)
    if (!prior) return content
    return 'Contenu identique déjà fourni dans ce contexte (appel ' + (prior.tool_call_id ?? 'précédent') +
      '). Utilise le résultat précédent au lieu de le répéter.'
  }

  private async invoke(call: ToolCall, execution: Execution): Promise<string> {
    const tool = this.tools.find(candidate => candidate.spec.name === call.name)
    if (!tool) return JSON.stringify({ status: 'refusé', raison: 'Outil inconnu : ' + call.name })
    // Without an explicit host policy only reading runs automatically.
    const allowed = execution.confirm
      ? await execution.confirm({ tool: call.name, permission: tool.permission })
      : tool.permission === 'read'
    execution.signal.throwIfAborted()
    if (allowed !== true) {
      return JSON.stringify({ status: 'refusé', raison: 'Permission refusée par l’hôte', permission: tool.permission })
    }
    try {
      const output = await tool.run(parseArguments(call.arguments) as never, execution)
      return typeof output === 'string' ? output : JSON.stringify(output) ?? 'Résultat vide'
    } catch {
      execution.signal.throwIfAborted()
      return JSON.stringify({ status: 'erreur', raison: 'Échec de l’outil ou arguments invalides' })
    }
  }
}
