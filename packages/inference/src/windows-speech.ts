import { join } from 'node:path'
import { fileURLToPath } from 'node:url'
import { voiceProcess } from './voice-process.js'

const script = fileURLToPath(new URL('../src/windows-speech.ps1', import.meta.url))

export class WindowsSpeech {
  private run(action: 'sample' | 'play', signal: AbortSignal, file: string, input = '') {
    const root = process.env['SystemRoot']
    if (process.platform !== 'win32' || !root) throw new Error('Voix française Windows requise')
    const exe = join(root, 'System32/WindowsPowerShell/v1.0/powershell.exe')
    const args = ['-NoLogo', '-NoProfile', '-NonInteractive', '-File', script, '-Action', action]
    args.push('-AudioPath', file)
    return voiceProcess(exe, args, { signal, input })
  }

  async sample(file: string, signal: AbortSignal) {
    await this.run('sample', signal, file, 'Salut Harou ! Est-ce que tu m’entends bien ?')
  }

  async play(file: string, signal: AbortSignal) {
    await this.run('play', signal, file)
  }
}
