import { randomUUID } from 'node:crypto'
import { EventBus, type Agent, type Component,
  type Generation, type Outcome, type Planner, type Task, type ThinkingMode, type TokenMetrics, type ToolPermissionRequest } from '#core'

interface Services {
  planner: Planner
  agents: readonly Agent[]
  bus: EventBus
  persona: string
  // Host policy for tool permissions. Without it only 'read' tools run automatically.
  confirm?: (request: ToolPermissionRequest) => Promise<boolean>
}

interface Request {
  thinking?: ThinkingMode
  sessionId: string
  input: string
  allowCode?: boolean
  onText?: (text: string) => void
  onMetrics?: (metrics: TokenMetrics) => void
}

export class Orchestrator implements Component {
  private readonly active = new Map<string, Task>()
  private accepting = false

  constructor(private readonly services: Services) {}

  start(): void { this.accepting = true }
  running(): Task[] { return [...this.active.values()] }

  async stop(): Promise<void> {
    this.accepting = false
    const tasks = this.running()
    for (const task of tasks) task.cancel()
    await Promise.allSettled(tasks.map(task => task.done))
  }

  submit(request: Request): Task {
    if (!this.accepting) throw new Error('Orchestrateur arrêté')
    const snapshot = { ...request }
    const { sessionId } = snapshot
    if (!sessionId.trim()) throw new Error('Session vide')
    const id = randomUUID()
    const control = new AbortController()
    let status: Task['status'] = 'queued'
    let sealed = false
    const done = Promise.resolve().then(() =>
      this.execute(id, snapshot, control.signal, next => { status = next }, () => { sealed = true })
    ).finally(() => this.active.delete(id))
    const task: Task = {
      id, sessionId, get status() { return status }, done,
      cancel() {
        if (sealed || control.signal.aborted) return false
        control.abort()
        return true
      },
    }
    this.active.set(id, task)
    return task
  }

  private async execute(taskId: string, request: Request, signal: AbortSignal,
    setStatus: (value: Task['status']) => void, seal: () => void): Promise<Outcome> {
    const { sessionId, input, allowCode } = request
    const { bus, planner, agents, persona, confirm } = this.services
    let created = false
    try {
      const initial = await planner.create(taskId, sessionId, input, allowCode === true)
      created = true
      bus.publish(initial)
      signal.throwIfAborted()
      const { job, events } = await planner.prepare(taskId, persona, request.thinking)
      setStatus('running')
      bus.publish(events)
      signal.throwIfAborted()
      const agent = agents.find(a => a.intent === job.agent)
      if (!agent) throw new Error('Agent indisponible')

      // Providers can report progress synchronously, including just before returning.
      let listening = true
      let pending = Promise.resolve()
      let failure: Error | undefined
      function progress(stage: string) {
        if (!listening) return
        const write = pending.then(async () => {
          if (failure) throw failure
          bus.publish(await planner.progress(taskId, stage))
        })
        pending = write.catch((error: unknown) => {
          failure ??= error instanceof Error ? error : new Error('Progression non enregistrée')
        })
        return write
      }
      let result: Generation
      try {
        result = await agent.run(job, {
          signal, progress,
          ...(request.onMetrics && { onMetrics(metrics: TokenMetrics) {
            if (listening && !signal.aborted) request.onMetrics?.(metrics)
          } }),
          onText(text) {
            if (listening && !signal.aborted) request.onText?.(text)
          },
          async confirm(permission) {
            signal.throwIfAborted()
            bus.publish(await planner.permission(taskId, permission.tool, permission.permission))
            signal.throwIfAborted()
            return confirm ? confirm(permission) : permission.permission === 'read'
          },
        })
      } finally {
        listening = false
        await pending
      }
      signal.throwIfAborted()
      if (failure) throw failure
      // From this point a commit may already be durable in Rust.
      seal()
      const completed = await planner.complete(taskId, result)
      setStatus('completed')
      bus.publish(completed)
      return { status: 'completed', result }
    } catch (error) {
      seal()
      const message = error instanceof Error ? error.message : 'Erreur inconnue'
      const outcome: Outcome = signal.aborted ? { status: 'cancelled' } : { status: 'failed', error: message }
      if (created) {
        const failure = signal.aborted ? undefined : error instanceof Error ? error.name : 'Error'
        try {
          const events = await planner.terminate(taskId, failure)
          setStatus(outcome.status)
          bus.publish(events)
        } catch {
          setStatus('failed')
          return { status: 'failed', error: 'Échec de journalisation : ' + message }
        }
      } else setStatus(outcome.status)
      return outcome
    }
  }
}
