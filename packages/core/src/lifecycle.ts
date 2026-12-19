export interface Component {
  start(): void | Promise<void>
  stop(): void | Promise<void>
}

export class Lifecycle implements Component {
  private readonly active: Component[] = []
  private state: 'idle' | 'starting' | 'started' | 'stopping' = 'idle'

  constructor(private readonly components: readonly Component[]) {}

  async start(): Promise<void> {
    if (this.state !== 'idle') throw new Error('Démarrage déjà effectué')
    this.state = 'starting'
    try {
      for (const component of this.components) {
        this.active.push(component)
        await component.start()
      }
      this.state = 'started'
    } catch (error) {
      try { await this.unwind() }
      catch (cleanup) { throw new AggregateError([error, cleanup], 'Démarrage et nettoyage impossibles') }
      throw error
    }
  }

  async stop(): Promise<void> {
    if (this.state === 'idle') return
    if (this.state !== 'started') throw new Error('Transition de cycle de vie en cours')
    await this.unwind()
  }

  private async unwind(): Promise<void> {
    this.state = 'stopping'
    const errors: unknown[] = []
    for (const component of this.active.splice(0).reverse()) {
      try { await component.stop() } catch (error) { errors.push(error) }
    }
    this.state = 'idle'
    if (errors.length) throw new AggregateError(errors, 'Arrêt incomplet')
  }
}
