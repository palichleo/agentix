// Only the installed compiler processes the draft. Never import draft modules here.
const ts = require('typescript')
const result = ts.transpileModule(require('node:fs').readFileSync(0, 'utf8'), {
  compilerOptions: { target: ts.ScriptTarget.ES2023, module: ts.ModuleKind.ESNext },
  reportDiagnostics: true
})
if (result.diagnostics?.length) {
  console.error(ts.flattenDiagnosticMessageText(result.diagnostics[0].messageText, '\n'))
  process.exitCode = 1
} else process.stdout.write(result.outputText)
