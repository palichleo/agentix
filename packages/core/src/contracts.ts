export type Intent = 'conversation' | 'coding'
export type Modality = 'text' | 'image' | 'audio' | 'video'

export interface Model {
  id: string
  engine: string
  inputs: Modality[]
  outputs: Modality[]
  languages: string[]
  capabilities: Intent[]
  contextTokens: number
  outputTokens: number
  priority: number
  streaming: boolean
  tools: boolean | null
  reasoning: boolean | null
  fullDuplex: boolean | null
  quantization: string | null
  estimatedMib: number | null
  measuredMib: number | null
  hardware: string[]
}

export interface ModelRegistry {
  register(model: Model): Promise<void>
  unregister(modelId: string, engine?: string): Promise<boolean>
  models(): Promise<Model[]>
}

export type Category = 'working' | 'episodic' | 'semantic' | 'procedural' | 'prospective'
export interface Memory {
  id: string
  content: string
  source: 'user' | 'assistant'
  category: Category
  verified: boolean
  createdAt: number
  topic?: string | null
  lexicalRank: number | null
}

export type ThinkingMode = 'instant' | 'medium' | 'high' | 'ultra'
export interface Thinking {
  readonly mode: ThinkingMode
  readonly tokens: number
}

export interface Job {
  thinking?: Thinking
  agent: Intent
  model: Model
  user: string
  prompt: string
  system: string
  context: { ids: string[], excerpt: string | null, estimatedTokens: number }
}

export interface Generation {
  text: string
  usage?: { inputTokens: number, outputTokens: number, firstTextMs?: number, outputTokensPerSecond?: number }
}

export interface ToolPermissionRequest {
  readonly tool: string
  readonly permission: Permission
}

export interface TokenMetrics {
  cached: number
  prompt: number
  generated: number
  rate: number | null
}

export interface Execution {
  signal: AbortSignal
  progress: (stage: string) => void | Promise<void>
  onText?: (text: string) => void
  // Display only. A preview is never an authorized tool invocation.
  onPreview?: (preview: { message: string } | { reasoning: string } | { name: string, args: string }) => void
  onMetrics?: (metrics: TokenMetrics) => void
  // Absent means no host policy: only 'read' tools may then run automatically.
  confirm?: ((request: ToolPermissionRequest) => Promise<boolean>) | undefined
}

export interface Agent {
  readonly intent: Intent
  run(job: Job, execution: Execution): Promise<Generation>
}

export interface InferenceProvider { readonly engine: string }
export interface TextGenerationProvider extends InferenceProvider {
  generate(job: Job, execution: Execution): Promise<Generation>
}
export type VoiceInput = { mode: 'live' } | { mode: 'file' | 'check', input: string, output: string }

export interface DialogueProvider extends InferenceProvider {
  talk(input: VoiceInput, execution: Execution): Promise<void>
}

export interface SpeechIO {
  listen(signal: AbortSignal, file?: string): Promise<string>
  speak(text: string, signal: AbortSignal, file?: string): Promise<void>
}

export interface CodingEngine {
  readonly engine: string
  analyze(job: Job, execution: Execution): Promise<Generation>
}

export type Permission = 'read' | 'write' | 'external' | 'destructive'
export interface ToolSpec {
  readonly name: string
  readonly description: string
  readonly parameters: unknown
}
export interface ToolCall {
  readonly id: string
  readonly name: string
  readonly arguments: string
}
export interface Tool<Input, Output> {
  readonly spec: ToolSpec
  readonly permission: Permission
  run(input: Input, execution: Execution): Promise<Output>
}

export type ChatRole = 'system' | 'user' | 'assistant' | 'tool'
export interface StepMessage {
  readonly role: ChatRole
  readonly content: string
  readonly tool_call_id?: string
  readonly tool_calls?: readonly ToolCall[]
}
export interface StepRequest {
  readonly thinking?: Thinking
  readonly model: string
  readonly maxTokens: number
  readonly messages: readonly StepMessage[]
  readonly tools: readonly ToolSpec[]
}
export interface StepResult {
  text: string
  toolCalls: ToolCall[]
  usage?: Generation['usage']
}
export interface StepProvider extends InferenceProvider {
  countTokens?(text: string, signal: AbortSignal): Promise<number>
  step(request: StepRequest, execution: Execution): Promise<StepResult>
}

export type Outcome =
  | { status: 'completed', result: Generation }
  | { status: 'failed', error: string }
  | { status: 'cancelled' }

export interface Task {
  readonly id: string
  readonly sessionId: string
  readonly status: 'queued' | 'running' | Outcome['status']
  readonly done: Promise<Outcome>
  cancel(): boolean
}
