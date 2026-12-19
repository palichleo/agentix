import type { Category, Generation, Intent, Job, Memory, Permission, ThinkingMode } from './contracts.js'

interface Payloads {
  UserMessageReceived: { bytes: number }
  IntentDetected: { intent: Intent }
  TaskCreated: Record<never, never>
  TaskStarted: { agent: Intent, model: string }
  TaskProgressUpdated: { stage: string }
  TaskCompleted: { durationMs: number } & Partial<NonNullable<Generation['usage']>>
  TaskFailed: { durationMs: number, reason: string }
  TaskCancelled: { durationMs: number }
  ModelLoading: { model: string }
  ModelReady: { model: string }
  ModelUnloaded: { model: string }
  MemoryRetrieved: { ids: string[], estimatedTokens: number }
  MemoryUpdated: { ids: string[] }
  PermissionRequested: { tool: string, permission: Permission }
  ResourcePressureDetected: { index: number, freeMib: number }
}

export type EventType = keyof Payloads
export type AssistantEvent = {
  [K in EventType]: Readonly<{
    taskId: string
    sessionId: string
    at: number
    type: K
    payload: Readonly<Payloads[K]>
  }>
}[EventType]

export interface Journal {
  remember(sessionId: string, key: string, content: string, at?: number, category?: Category): Promise<string>
  forget(sessionId: string, id: string): Promise<number>
  timeline(sessionId: string, at?: number): Promise<(Memory & { supersedes: string | null })[]>
  events(sessionId: string): Promise<AssistantEvent[]>
}

export interface Planner {
  create(taskId: string, sessionId: string, input: string, allowCode: boolean): Promise<AssistantEvent[]>
  prepare(taskId: string, persona: string, thinking?: ThinkingMode): Promise<{ job: Job, events: AssistantEvent[] }>
  progress(taskId: string, stage: string): Promise<AssistantEvent[]>
  permission(taskId: string, tool: string, permission: Permission): Promise<AssistantEvent[]>
  complete(taskId: string, result: Generation): Promise<AssistantEvent[]>
  terminate(taskId: string, failure?: string): Promise<AssistantEvent[]>
}

type Listener = (event: AssistantEvent) => void

export class EventBus {
  private readonly listeners = new Set<Listener>()

  constructor(private readonly onError: (cause: unknown) => void = console.error) {}

  subscribe(listener: Listener): () => void {
    this.listeners.add(listener)
    return () => this.listeners.delete(listener)
  }

  publish(events: readonly AssistantEvent[]): void {
    for (const event of events) {
      for (const listener of this.listeners) {
        try {
          // An observer cannot mutate persisted data or break another subscriber.
          const result = listener(structuredClone(event))
          Promise.resolve(result).catch(this.onError)
        } catch (error) { this.onError(error) }
      }
    }
  }
}
