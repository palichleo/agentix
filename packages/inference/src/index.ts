import type { Execution, Generation, Job, StepProvider, StepRequest, StepResult,
  TextGenerationProvider, ToolCall } from '#core'
export { LocalChatProvider } from './chat.js'
export { LlamaServer, llamaArguments, type LlamaProfile } from './llama.js'
export { HaruDialogue, type HaruProfile } from './haru.js'
export { WindowsSpeech } from './windows-speech.js'

export class MockProvider implements TextGenerationProvider, StepProvider {
  readonly engine = 'mock'
  async generate(job: Job, execution: Execution): Promise<Generation> {
    execution.signal.throwIfAborted()
    const excerpt = job.context.excerpt ? ' | Souvenir retrouvé : ' + job.context.excerpt : ''
    return { text: '[Simulation] Reçu : ' + job.user + excerpt }
  }

  // Deterministic loop: one tool call, then a final answer once the result came back.
  async step(request: StepRequest, execution: Execution): Promise<StepResult> {
    execution.signal.throwIfAborted()
    const tool = request.tools[0]
    if (tool && !request.messages.some(message => message.role === 'tool')) {
      const call: ToolCall = { id: 'mock-call-1', name: tool.name, arguments: '{}' }
      return { text: '', toolCalls: [call] }
    }
    const last = request.messages.at(-1)?.content ?? ''
    return { text: '[Simulation] Reçu : ' + last, toolCalls: [] }
  }
}
