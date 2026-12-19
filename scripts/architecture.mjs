import { readFileSync, readdirSync } from 'node:fs'
import { join, relative, resolve, sep } from 'node:path'
import ts from 'typescript'

const allowed = {
  core: [], transport: [], native: ['core'], agents: ['core'],
  inference: ['core', 'transport'], integrations: ['core', 'transport'], orchestrator: ['core'],
  cli: ['core', 'native', 'orchestrator', 'agents', 'inference', 'integrations'],
  view: [],
  tests: ['core', 'transport', 'inference', 'integrations', 'agents', 'orchestrator', 'native', 'cli'],
}
const graph = new Map()
const root = (name) => name === 'tests' ? resolve('tests') : resolve(['cli', 'view'].includes(name) ? 'apps' : 'packages', name)

for (const [name, deps] of Object.entries(allowed)) {
  const { references } = JSON.parse(readFileSync(join(root(name), 'tsconfig.json'), 'utf8'))
  const targets = references.map(({ path }) => resolve(root(name), path)).sort()
  if (targets.join() !== deps.map(root).sort().join()) throw new Error('Dépendances interdites : ' + name)
  const src = name === 'tests' ? root(name) : join(root(name), 'src')
  for (const file of readdirSync(src, { recursive: true }).filter(x => x.endsWith('.ts') && !x.startsWith('dist' + sep))) {
    const path = resolve(src, file)
    const imports = ts.preProcessFile(readFileSync(path, 'utf8'), true, true).importedFiles
    const edges = []
    for (const { fileName: spec } of imports) {
      if (spec.startsWith('node:')) {
        if (name === 'view') throw new Error('Node interdit dans la vue : ' + path)
        if (spec === 'node:sqlite' && path !== resolve('tests/integration/memory.test.ts')) {
          throw new Error('SQLite est réservé à assistant-memory : ' + path)
        }
        if (['core', 'agents', 'orchestrator'].includes(name) &&
          !['node:crypto', 'node:events'].includes(spec)) throw new Error('Import métier interdit : ' + spec)
      } else if (spec.startsWith('.')) {
        const target = resolve(path, '..', spec.replace(/\.js$/, '.ts'))
        if (!target.startsWith(src + sep)) throw new Error('Import hors module : ' + spec)
        edges.push(target)
      } else if (!deps.some(dep => spec === '#' + dep || (dep === 'cli' && ['#cli/voice', '#cli/workshop'].includes(spec)))) {
        throw new Error(relative('.', path) + ' ne peut pas importer ' + spec)
      }
    }
    graph.set(path, edges)
  }
}

const visited = new Set()
function visit(path, stack) {
  if (stack.has(path)) throw new Error('Import circulaire : ' + path)
  if (visited.has(path)) return
  stack.add(path)
  for (const next of graph.get(path) ?? []) visit(next, stack)
  stack.delete(path)
  visited.add(path)
}
for (const path of graph.keys()) visit(path, new Set())
console.log('Architecture vérifiée (' + graph.size + ' fichiers TypeScript).')
