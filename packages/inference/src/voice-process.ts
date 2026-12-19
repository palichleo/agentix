import { execFile } from 'node:child_process'
import { stripVTControlCharacters } from 'node:util'

interface VoiceProcess {
  signal: AbortSignal
  input?: string
  onText?: (text: string) => void
}

export function voiceProcess(file: string, args: string[], options: VoiceProcess): Promise<string> {
  const { signal, onText, input } = options
  signal.throwIfAborted()
  const env: NodeJS.ProcessEnv = {}
  for (const key of ['PATH', 'SystemRoot', 'ProgramFiles', 'WINDIR', 'TEMP', 'TMP', 'TMPDIR', 'LANG',
    'USERPROFILE', 'LOCALAPPDATA', 'APPDATA']) {
    if (process.env[key] !== undefined) env[key] = process.env[key]
  }
  return new Promise((resolve, reject) => {
    // execFile waits for close. Keep user text off the command line and out of PowerShell syntax.
    const child = execFile(file, args, { env, windowsHide: true, encoding: 'utf8', maxBuffer: 2 ** 21 },
      (error, stdout, stderr) => {
        signal.removeEventListener('abort', stop)
        process.off('exit', stop)
        if (signal.aborted) return reject(signal.reason)
        if (error) {
          const message = stripVTControlCharacters(stderr).trim().slice(-800)
          return reject(new Error(message || 'Processus vocal indisponible (' + error.code + ')'))
        }
        resolve(stdout)
      })
    function stop() {
      if (child.exitCode === null && child.signalCode === null) child.kill()
    }
    signal.addEventListener('abort', stop, { once: true })
    process.once('exit', stop)
    child.stdin?.on('error', () => stop())
    child.stdin?.end(input)
    if (onText) child.stdout?.on('data', (text: string) => {
      if (!signal.aborted) onText(text)
    })
  })
}
