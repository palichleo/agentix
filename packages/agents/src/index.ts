import type { Agent, CodingEngine, Execution, Job, TextGenerationProvider } from '#core'

export { StepCorrection, ToolLoopAgent, type ToolLoopGuard } from './tools.js'

export class ConversationAgent implements Agent {
  readonly intent = 'conversation'
  constructor(private readonly providers: readonly TextGenerationProvider[]) {}

  async run(job: Job, execution: Execution) {
    const provider = this.providers.find(p => p.engine === job.model.engine)
    if (!provider) throw new Error('Fournisseur de texte non enregistré')
    await execution.progress('Génération via ' + provider.engine)
    execution.signal.throwIfAborted()
    return provider.generate(job, execution)
  }
}

export class CodingAgent implements Agent {
  readonly intent = 'coding'
  constructor(private readonly backend: CodingEngine) {}

  run(job: Job, execution: Execution) {
    if (job.model.engine !== this.backend.engine) throw new Error('Moteur de code incompatible')
    return this.backend.analyze(job, execution)
  }
}
