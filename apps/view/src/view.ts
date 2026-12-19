type Model = 'simulation' | 'llama' | 'deepseek' | 'qwen4' | 'qwen4q3' | 'nemochonk' | 'haru'
type Page = 'chat' | 'voice' | 'models' | 'memory'
const tags = ['p', 'span', 'strong', 'em', 'del', 'code', 'h1', 'h2', 'h3', 'h4', 'h5', 'h6',
  'ul', 'ol', 'li', 'blockquote', 'hr', 'table', 'thead', 'tbody', 'tr', 'th', 'td'] as const
type Part = string | { tag: typeof tags[number] | 'link' | 'pre', children: Part[], value?: string }
type Entry = { id: string, source: 'user' | 'assistant', content: string, topic: string | null, verified: boolean, markdown?: Part[] }
type Snapshot = {
  hasDraft: boolean, changes: number, building: boolean, preview: boolean
  kind: 'state', page: Page, session: string, recent: { id: string, title: string }[], entries: Entry[],
  model: Model, busy: boolean, loaded: Model | null, contextTokens?: number | null, messageBytes?: number
}
type Change = { path: string, before: string | null, after: string | null }
type Proposal = { revision: string, files: Change[], tested: boolean, report: string }
type ActivityEvent =
  | { kind: 'tool', title: string }
  | { kind: 'toolResult', detail: string, display?: string, failed: boolean, changes?: number, change?: Patch | null }
  | { kind: 'workStep' }
  | { kind: 'workText' | 'reasoning', text: string }
  | { kind: 'writing', path: string, text: string, selecting: boolean }
type ArchivedEvent = ActivityEvent | { kind: 'run', prompt: string, complete: boolean }
type Packet =
  | Card
  | ActivityEvent
  | { kind: 'archiveStart' | 'archiveEnd', session: string }
  | { kind: 'archiveItem', session: string, item: ArchivedEvent }
  | { kind: 'review', draft: Proposal }
  | { kind: 'closedReview' }
  | { kind: 'version', text: string }
  | Snapshot
  | { kind: 'init', installed: Model[], vision?: Model[], name: string, liveEnabled: boolean }
  | { kind: 'markdown', parts: Part[] }
  | { kind: 'metrics', used: number, rate: number | null }
  | { kind: 'gpu', gpus: { name: string, usedMib: number, totalMib: number }[] | null }
  | { kind: 'start', text: string, image?: string | null, workshop?: boolean }
  | { kind: 'error' | 'status' | 'voiceProfile' | 'delta' | 'heard' | 'reply' | 'saved', text: string }
  | { kind: 'deleted', id: string }
  | { kind: 'dictation', id: string, text?: string, error?: string }

declare global {
  interface Window { ipc: { postMessage(message: string): void }, receive(packet: Packet): void }
}
const models = {
  simulation: { name: 'Simulation', icon: 'flask', info: 'Rejoue le message avec les souvenirs retrouvés, sans charger de modèle.' },
  llama: { name: 'MiMo 9B', icon: 'cube', info: 'Discussion écrite avec MiMo et mémoire locale.' },
  deepseek: { name: 'DeepSeek 9B', icon: 'cube', info: 'Discussion écrite avec DeepSeek et mémoire locale.' },
  qwen4: { name: 'Qwen 4 35B A3B · Q4', icon: 'cube', info: 'Abliterated · Q4_K_M · Contexte de 65 536 tokens. Discussion écrite avec mémoire locale.' },
  qwen4q3: { name: 'Qwen 4 35B A3B · Q3', icon: 'cube', info: 'Abliterated · UD-Q3_K_XL · Contexte de 131 072 tokens. Discussion écrite avec mémoire locale.' },
  nemochonk: { name: 'NemoChonk Nano 95B', icon: 'cube', info: 'A7B Heretic · IQ3_XXS · 98 304 tokens. Texte et images sur deux GPU, avec une partie des experts en RAM.' },
  haru: { name: 'Haru 4B FP16', icon: 'wave', info: 'Dialogue vocal en direct, sans accès à la mémoire.' },
}
const el = <T extends HTMLElement = HTMLElement>(id: string) => document.getElementById(id) as T
function node<K extends keyof HTMLElementTagNameMap>(tag: K, text = '', cls = '') {
  const item = document.createElement(tag)
  item.className = cls
  item.textContent = text
  return item
}
function icon(name: string) {
  const svg = document.createElementNS('http://www.w3.org/2000/svg', 'svg')
  const use = document.createElementNS(svg.namespaceURI, 'use')
  use.setAttribute('href', '#' + name)
  svg.append(use)
  svg.setAttribute('aria-hidden', 'true')
  return svg
}
function button(label: string, click: () => void, glyph?: string) {
  const b = node('button')
  b.onclick = click
  if (glyph) b.append(icon(glyph))
  b.append(node('span', label))
  return b
}
function send(op: string, data = {}) {
  if (op !== 'gpu') el('alert').hidden = true
  if (window !== window.top) return simulate(op, data)
  window.ipc.postMessage('__DESKTOP_KEY__' + JSON.stringify({ op, ...data }))
}
const page = (page: Page) => send('page', { page })
const select = (model: Model, page: Page) => send('select', { model, page })
const input = el<HTMLTextAreaElement>('prompt')
const thinking = el<HTMLSelectElement>('thinking')
function describeThinking() {
  thinking.title = thinking.selectedOptions[0]?.title ?? ''
}
thinking.onchange = describeThinking
describeThinking()
const dialog = el<HTMLDialogElement>('edit')
const topic = el<HTMLInputElement>('topic')
const content = el<HTMLTextAreaElement>('content')
const menu = el('menu')
const transcript = el('transcript')
let state: Snapshot
let installed: Model[] = []
let liveEnabled = false
let greeting = 'Bonjour'
let answer: HTMLElement | undefined
let partial = false
let removing: Entry | undefined
let editing = false
let proposal: Proposal | undefined
const review = el<HTMLDialogElement>('review')
const deleteDialog = el<HTMLDialogElement>('confirm-delete')
let deleteTarget: { id: string, title: string } | undefined
const workshopButton = el<HTMLButtonElement>('atelier')
const canEdit = (id: Model) => id !== 'simulation' && id !== 'haru'
const devices = el<HTMLDetailsElement>('devices')

type Card = { resume?: string | null, kind: 'proposal', revision: string, paths: string[], quick: boolean, tested: boolean,
  report: string, html?: string, issue?: string }

const card = el('draft-card')
let pending: Card | undefined
type Patch = { path: string, line: number, removed: string, added: string }
type WorkItem = {
  title: string, prompt: string, message: string, text: string, patch?: Patch, changes?: number,
  row: HTMLButtonElement, kind: 'tool' | 'reasoning' | 'text' | 'writing'
}
const stage = el('work-live')
const code = el('work-code')
const historyPanel = el('work-history')
const log = el('work-list')
const historyToggle = el('work-toggle')
const resumeLive = el('work-return')
let running = false
let completed = false
let folded = false
let question = ''
let introduction = ''
let step = 0
let current: WorkItem | undefined
let liveItem: WorkItem | undefined
let selected: WorkItem | undefined
let shown: WorkItem | undefined

function historyLayout() {
  historyToggle.hidden = state.page !== 'chat' || !log.childElementCount
  historyPanel.hidden = historyToggle.hidden || folded
  historyToggle.setAttribute('aria-expanded', String(!historyPanel.hidden))
  el('home').classList.toggle('has-history', !historyPanel.hidden)
}
historyToggle.onclick = () => {
  folded = !folded
  historyLayout()
  if (!folded && running) log.scrollTop = log.scrollHeight
}
el('work-close').onclick = () => historyToggle.click()

function follow(target: HTMLElement) {
  return target.scrollHeight - target.clientHeight - target.scrollTop < 36
}
function showWork(item?: WorkItem) {
  stage.hidden = !item
  el('home').classList.toggle('watching', !!item)
  resumeLive.hidden = !selected
  resumeLive.textContent = running ? 'Retour au direct' : 'Retour au chat'
  shown = item
  if (!item) return
  if (!running) el('work-status').textContent = 'Historique de la discussion'
  if (el('work-prompt').textContent !== item.prompt) el('work-prompt').textContent = item.prompt
  el('work-message').textContent = item.message
  el('work-file').textContent = item.title
  workCount(item.changes ?? state.changes ?? 0)
  code.replaceChildren()
  if (item.patch) {
    const patch = item.patch
    code.append(node('div', 'Ligne ' + patch.line + ' · Brouillon', 'line-label'))
    for (const [value, prefix, cls] of [[patch.removed, '− ', 'removed'], [patch.added, '+ ', 'added']] as const) {
      if (value) code.append(node('pre', value.split('\n').map(line => prefix + line).join('\n'), cls))
    }
    if (!patch.added && !patch.removed) code.append(node('p', item.text))
  } else code.append(node(item.kind === 'text' || item.kind === 'reasoning' ? 'p' : 'pre', item.text))
  code.scrollTop = 0
}
function inspectWork(item?: WorkItem) {
  selected?.row.removeAttribute('aria-current')
  selected = item
  selected?.row.setAttribute('aria-current', 'true')
  showWork(selected ?? (running ? liveItem : undefined))
  if (!selected && running) log.scrollTop = log.scrollHeight
}
resumeLive.onclick = () => inspectWork()

function workRow(kind: WorkItem['kind'], title: string, text: string, prompt: string, message: string, changes: number) {
  const row = node('button', '', 'work-item ' + kind)
  const item: WorkItem = { kind, title, prompt, message, text, row, changes }
  row.append(node('strong', title), node('span', text))
  row.onclick = () => inspectWork(item)
  return item
}
function addWork(kind: WorkItem['kind'], title: string, text: string) {
  const item = workRow(kind, title, text, question, introduction, state.changes)
  const bottom = follow(log)
  log.append(item.row)
  if (bottom && !selected) log.scrollTop = log.scrollHeight
  current = item
  if (kind !== 'reasoning') liveItem = item
  return item
}
function workCount(count: number) {
  el('work-count').textContent = count === 0 ? 'Aucun fichier modifié' :
    count === 1 ? '1 fichier modifié' : count + ' fichiers modifiés'
}
function appendFragment(target: Element, text: string) {
  const last = target.lastChild
  if (last instanceof Text) last.appendData(text)
  else target.append(text)
}
function startWork(prompt: string) {
  running = true
  completed = false
  question = prompt
  step = 0
  introduction = ''
  current = undefined
  const task = node('strong', prompt, 'work-task')
  task.title = prompt
  log.append(task)
  historyLayout()
  if (matchMedia('(max-width: 1050px)').matches && !document.body.classList.contains('compact')) el('toggle').click()
  log.scrollTop = log.scrollHeight
  el('work-status').textContent = 'Préparation…'
  liveItem = { kind: 'tool', prompt, message: '', title: 'Atelier', text: 'Préparation de la demande…', row: node('button') }
  showWork(liveItem)
}
function workText(kind: 'text' | 'reasoning', text: string) {
  if (!running) return
  const bottom = follow(log)
  if (current?.kind !== kind) {
    const item = addWork(kind, kind === 'text' ? 'Réponse' : 'Raisonnement', '')
    if (kind === 'text' && !selected) showWork(item)
  }
  const item = current!
  item.text += text
  appendFragment(item.row.lastElementChild!, text)
  if (kind === 'text') introduction = item.text
  if (shown === item) {
    const stick = follow(code)
    appendFragment(code.lastElementChild!, text)
    if (stick) code.scrollTop = code.scrollHeight
  }
  if (bottom && !selected) log.scrollTop = log.scrollHeight
  el('work-status').textContent = kind === 'text' ? 'Rédaction…' : 'Réflexion en cours…'
}
function writing(path: string, text: string, selecting: boolean) {
  if (!running) return
  const title = (selecting ? 'Passage à remplacer' : 'Proposition de code') + ' · ' + (path || 'Brouillon')
  const item = current?.kind === 'writing' ? current : addWork('writing', title, '')
  item.title = item.row.firstElementChild!.textContent = title
  item.text = text
  item.row.lastElementChild!.textContent = selecting ? 'Sélection du texte' : 'Aperçu avant vérification'
  el('work-status').textContent = 'Proposition en cours · non appliquée'
  if (selected && selected !== item) return
  const stick = shown !== item || follow(code)
  if (shown !== item) showWork(item)
  el('work-file').textContent = title
  code.lastElementChild!.textContent = text
  if (stick) code.scrollTop = code.scrollHeight
}
function beginTool(title: string) {
  if (!running) return
  const item = addWork('tool', title, 'En cours…')
  if (!selected) showWork(item)
  el('work-status').textContent = 'Exécution…'
}
function toolDetail(item: WorkItem, packet: Extract<ActivityEvent, { kind: 'toolResult' }>) {
  item.text = packet.display || packet.detail
  if (packet.change) item.patch = packet.change
  item.row.classList.add(packet.failed ? 'failed' : 'finished')
  item.row.lastElementChild!.textContent = packet.failed ? packet.detail :
    packet.change ? 'Brouillon modifié · ligne ' + packet.change.line : packet.detail.slice(0, 160)
  if (packet.changes !== undefined) item.changes = packet.changes
}
function finishTool(packet: Extract<ActivityEvent, { kind: 'toolResult' }>) {
  if (!running || current?.kind !== 'tool') return
  const item = current
  const bottom = follow(log)
  toolDetail(item, packet)
  if (bottom && !selected) log.scrollTop = log.scrollHeight
  if (packet.changes !== undefined) state.changes = packet.changes
  el('work-status').textContent = packet.failed ? 'Échec de l’action' : 'Action terminée'
  if (!selected || selected === item) showWork(item)
}

// Archived events are display data only. Never dispatch them to the live receiver.
class Archive {
  readonly rows = document.createDocumentFragment()
  private run?: Extract<ArchivedEvent, { kind: 'run' }>
  private message = ''
  private changes = 0
  private tool: WorkItem | undefined

  end() {
    if (this.run) this.rows.append(node('div', this.run.complete ? 'Terminé' : 'Interrompu', 'work-end'))
  }
  append(event: ArchivedEvent) {
    if (event.kind === 'run') {
      this.end()
      this.run = event
      this.message = ''
      this.changes = 0
      this.tool = undefined
      const task = node('strong', event.prompt, 'work-task')
      task.title = event.prompt
      this.rows.append(task)
      return
    }
    if (!this.run) return
    const add = (kind: WorkItem['kind'], title: string, text: string) => {
      const item = workRow(kind, title, text, this.run!.prompt, this.message, this.changes)
      this.rows.append(item.row)
      return item
    }
    switch (event.kind) {
      case 'tool': this.tool = add('tool', event.title, 'Interrompu'); break
      case 'toolResult':
        if (this.tool) toolDetail(this.tool, event)
        this.changes = event.changes ?? this.changes
        this.tool = undefined
        break
      case 'reasoning': add('reasoning', 'Raisonnement', event.text); break
      case 'workText':
        add('text', 'Réponse', event.text)
        this.message = event.text
        break
      case 'writing': {
        const title = event.selecting ? 'Passage à remplacer' : 'Proposition de code'
        const item = add('writing', title + ' · ' + (event.path || 'Brouillon'), event.text)
        item.row.lastElementChild!.textContent = 'Aperçu avant vérification'
        break
      }
    }
  }
}
let archive: Archive | undefined

function updateCard() {
  card.hidden = !pending || state.page !== 'chat' || state.busy
  if (!pending || card.hidden) return
  const p = pending
  const actions = node('div', '', 'draft-actions')
  const label = node('strong', p.resume ? 'Travail interrompu' : p.tested ? 'Tests réussis' : p.issue ? 'Aperçu indisponible' : p.html ? 'Aperçu · données fictives' : 'Brouillon')
  actions.append(label)
  if (!state.building) {
    if (p.paths.length) actions.append(button('Code', () => send('review')))
    actions.append(button('Abandonner', () => send('discard', { revision: p.revision })))
    if (p.resume) {
      const resume = button('Reprendre', () => {
        editing = true
        send('resume', { revision: p.revision, thinking: thinking.value })
      })
      resume.className = 'primary'
      actions.append(resume)
    }
    const primary = button(p.tested ? 'Appliquer à la version principale' : p.quick ? 'Appliquer' : 'Tester la copie',
      () => approve(p.tested ? 'activate' : p.quick ? 'apply' : 'testVersion', p.revision))
    primary.className = 'primary'
    if (p.paths.length && !p.resume) actions.append(primary)
  }
  const note = node('small', state.building ? 'Vérification en cours…' : p.resume ?
    'Reprendre la demande avec le brouillon actuel · ' + p.resume.slice(0, 250) : p.tested ?
    'Prêt à remplacer la version principale. L’essai dans une autre fenêtre reste possible via Code.' : p.quick ?
      'Appliquer vérifie TypeScript et remplace la version principale dans cette fenêtre avec tes droits Windows.' :
      'Le test exécute le code proposé avec tes droits Windows.')
  card.replaceChildren(actions, note)
  if (p.issue) card.append(node('p', p.issue, 'failure'))
  if (p.report && !p.tested) card.append(node('p', 'Échec de la vérification · ouvre Code pour lire le rapport.', 'failure'))
  if (p.html) {
    const frame = node('iframe')
    frame.title = 'Aperçu isolé du brouillon'
    frame.setAttribute('sandbox', 'allow-scripts')
    frame.srcdoc = p.html
    const wrap = node('div', '', 'miniature')
    wrap.append(frame)
    const expand = button('Agrandir', () => {
      const full = card.classList.toggle('expanded')
      expand.textContent = full ? 'Réduire' : 'Agrandir'
    })
    actions.insertBefore(expand, label.nextSibling)
    card.append(wrap)
  }
  card.classList.remove('expanded')
  card.append(node('div', p.paths.length ? 'Fichiers du brouillon · ' + p.paths.join(' · ') : 'Aucun fichier modifié', 'paths'))
  if (!completed) scrollLog()
}

// Inside the isolated preview, render the real view against a fictitious session.
function simulate(op: string, data: { page?: Page, model?: Model }) {
  if (op === 'ready') window.receive({ kind: 'init', installed: ['simulation', 'qwen4q3'], name: '', liveEnabled: false })
  else if (!['new', 'select', 'page'].includes(op)) return
  window.receive({ kind: 'state', busy: false, page: data.page ?? 'chat', model: data.model ?? state?.model ?? 'qwen4q3',
    loaded: null, session: 'demo', recent: [], entries: [], hasDraft: false, changes: 0, building: false, preview: true })
}

function workshopBar() {
  el('workbar').hidden = state.preview || state.page !== 'chat'
  workshopButton.setAttribute('aria-pressed', String(editing))
  workshopButton.disabled = state.busy || state.building
  el('workspace-label').textContent = state.building ? 'Compilation et tests en cours…' :
    editing ? 'Brouillon local' : ''
  el('changes').hidden = !state.changes
  el('changes').textContent = 'Code (' + state.changes + ')'
  el<HTMLButtonElement>('changes').disabled = state.busy
  input.placeholder = editing ? 'Que veux-tu modifier dans Agentix ?' : 'Écris ton message…'
}
workshopButton.onclick = event => {
  if (!canEdit(state.model)) {
    event.stopPropagation()
    devices.open = false
    showMenu(true)
    el('hint').textContent = 'Choisis un modèle local pour utiliser l’Atelier.'
    return
  }
  editing = !editing
  workshopBar()
  input.focus()
}
el('changes').onclick = () => send('review')
el('dismiss-review').onclick = () => review.close()
el('refine').onclick = () => {
  review.close()
  if (!editing) workshopButton.click()
  input.focus()
}
function compare(file: Change) {
  const box = node('details')
  box.append(node('summary', (file.before === null ? 'Création' : file.after === null ? 'Suppression' : 'Modification') + ' · ' + file.path))
  const a = file.before?.split('\n') ?? []
  const b = file.after?.split('\n') ?? []
  let start = 0
  while (start < a.length && start < b.length && a[start] === b[start]) start++
  let end = 0
  while (end < Math.min(a.length, b.length) - start && a[a.length - end - 1] === b[b.length - end - 1]) end++
  for (const [lines, sign, cls] of [[a, '−', 'removed'], [b, '+', 'added']] as const) {
    if (lines.length > start + end) box.append(node('pre', lines.slice(start, lines.length - end)
      .map((line, i) => sign + ' ' + (start + i + 1) + '  ' + line).join('\n'), cls))
  }
  return box
}
function showReview(draft?: Proposal) {
  if (draft) proposal = draft
  el('review-error').textContent = ''
  el('review-state').textContent = state.building ? 'Vérification en cours. Tu peux fermer ce panneau.' :
    draft?.tested ? 'Tests réussis. Tu peux ouvrir la copie d’essai dans une autre fenêtre ou l’appliquer à la version principale.' :
      draft?.report ? 'La vérification a échoué. Demande au modèle de consulter le rapport et de corriger la copie.' :
        'Les sources principales sont intactes. Le brouillon est sauvegardé localement.'
  const boxes = draft?.files.map(compare) ?? []
  if (boxes[0]) boxes[0].open = true
  el('comparison').replaceChildren(...boxes)
  el('report').hidden = !draft?.report
  el('report').querySelector('pre')!.textContent = draft?.report ?? ''
  el('risk').textContent = !draft || state.building ? '' : draft.tested ?
    'L’essai utilise un historique séparé. L’application remplacera la version principale, qui aura accès à tes données habituelles et aux droits de ton compte.' :
    'Tester compile et exécute du code proposé sur ton PC avec tes droits. La copie ne constitue pas un bac à sable.'
  for (const id of ['discard', 'refine']) el(id).hidden = !draft || state.building
  el('test-version').hidden = !draft || draft.tested || state.building
  for (const id of ['try-version', 'activate']) el(id).hidden = !draft?.tested || state.building
  if (!review.open) review.showModal()
}
function approve(op: string, revision = proposal?.revision) {
  review.close()
  send(op, { revision, confirmed: true })
}
el('discard').onclick = () => send('discard', { revision: proposal?.revision })
el('test-version').onclick = () => approve('testVersion')
el('try-version').onclick = () => approve('tryVersion')
el('activate').onclick = () => approve('activate')

function edit(item?: Entry, forget = false) {
  removing = forget ? item : undefined
  el('fields').hidden = forget
  topic.disabled = !!item
  content.disabled = forget
  topic.value = item?.topic ?? ''
  content.value = item?.content ?? ''
  el('modal-title').textContent = forget ? 'Oublier cette note ?' : item ? 'Modifier la note' : 'Ajouter une note'
  el('confirm').textContent = forget ? 'Oublier' : 'Enregistrer'
  el('confirm').classList.toggle('danger', forget)
  el('explain').textContent = forget
    ? 'La note « ' + topic.value + ' » et les réponses qui en dépendent seront supprimées de cette discussion.'
    : 'Tu confirmes cette note pour cette discussion. Un sujet déjà utilisé remplace la version précédente et invalide ses réponses dérivées.'
  el('form-error').textContent = ''
  dialog.showModal()
}
dialog.querySelector('form')!.onsubmit = event => {
  event.preventDefault()
  if (removing) send('forget', { id: removing.id, confirmed: true })
  else send('remember', { topic: topic.value, text: content.value })
}
el('cancel').onclick = () => dialog.close()
function askDelete(session: { id: string, title: string }) {
  deleteTarget = session
  el('delete-explain').textContent = 'La discussion « ' + session.title + ' », ses messages, ses notes et son historique Atelier seront définitivement supprimés de la mémoire locale.'
  el('delete-error').textContent = ''
  el<HTMLButtonElement>('delete-confirm').disabled = false
  deleteDialog.showModal()
}
deleteDialog.querySelector('form')!.onsubmit = event => {
  event.preventDefault()
  if (!deleteTarget) return
  el<HTMLButtonElement>('delete-confirm').disabled = true
  send('delete', { id: deleteTarget.id, confirmed: true })
}
el('delete-cancel').onclick = () => deleteDialog.close()
deleteDialog.onclose = () => { deleteTarget = undefined }
el('add').onclick = () => edit()
el('new').onclick = () => send('new')
el('speak').onclick = () => select('haru', 'voice')
const dictate = el<HTMLButtonElement>('dictate')
const dictationStatus = el('dictation-status')
type Capture = { id: string, release?: () => void, finish?: () => void }
let capture: Capture | undefined
function speechRequest(op: string, data = {}) {
  window.ipc.postMessage('__DESKTOP_KEY__dictation:' + JSON.stringify({ op, ...data }))
}
function showDictation(title: string, status = '') {
  dictate.title = title
  dictate.setAttribute('aria-label', title)
  dictate.classList.toggle('active', !!status)
  dictate.replaceChildren(icon(status ? 'stop' : 'mic'))
  dictationStatus.hidden = !status
  dictationStatus.textContent = status
  resizeInput()
}
function endDictation(error?: string) {
  capture?.release?.()
  capture = undefined
  speechRequest('cancel')
  showDictation('Dicter en français')
  if (error) window.receive({ kind: 'error', text: error })
}
dictate.onclick = async () => {
  if (capture) {
    if (capture.finish) capture.finish()
    else endDictation()
    return
  }
  if (state.busy || state.building || window !== window.top) return
  const session: Capture = { id: crypto.randomUUID() }
  capture = session
  showDictation('Annuler', 'Ouverture du micro…')
  try {
    const stream = await navigator.mediaDevices.getUserMedia({ audio: { channelCount: 1 } })
    const stop = () => stream.getTracks().forEach(track => track.stop())
    if (capture !== session) return stop()
    session.release = stop
    const context = new AudioContext({ sampleRate: 16000 })
    const timer = window.setTimeout(() => session.finish?.(), 120000)
    session.release = () => { clearTimeout(timer); stop(); void context.close() }
    const recorder = context.createScriptProcessor(1024, 1, 1)
    const chunks: string[] = []
    session.finish = () => {
      if (capture !== session) return
      session.release?.()
      capture = { id: session.id }
      showDictation('Annuler', 'Transcription sur CPU…')
      speechRequest('transcribe', { id: session.id, pcm: btoa(chunks.join('')) })
    }
    recorder.onaudioprocess = event => {
      const samples = Int16Array.from(event.inputBuffer.getChannelData(0), x => Math.max(-1, Math.min(1, x)) * 32767)
      chunks.push(String.fromCharCode(...new Uint8Array(samples.buffer)))
      if (chunks.length >= 1875) session.finish?.()
    }
    context.createMediaStreamSource(stream).connect(recorder).connect(context.destination)
    speechRequest('warm', { id: session.id })
    showDictation('Terminer la dictée', 'Écoute en cours · Clic pour terminer · Échap pour annuler')
    await context.resume()
  } catch {
    if (capture === session) endDictation('Micro indisponible. Vérifie le périphérique et l’autorisation du micro.')
  }
}
el('refresh').onclick = () => send('gpu')
devices.ontoggle = () => { if (devices.open) send('gpu') }
el('toggle').onclick = () => {
  const compact = document.body.classList.toggle('compact')
  const toggle = el('toggle')
  toggle.setAttribute('aria-expanded', String(!compact))
  toggle.title = compact ? 'Déplier la barre latérale' : 'Replier la barre latérale'
  toggle.setAttribute('aria-label', toggle.title)
}
el('alert').querySelector('button')!.onclick = () => { el('alert').hidden = true }
for (const b of document.querySelectorAll<HTMLButtonElement>('[data-page]')) {
  b.onclick = () => page(b.dataset['page'] as Page)
}
function showMenu(open: boolean) {
  menu.hidden = !open
  el('model').setAttribute('aria-expanded', String(open))
}
el('model').onclick = () => showMenu(menu.hidden)
document.addEventListener('click', e => {
  if (!el('model').contains(e.target as Node)) showMenu(false)
  if (!devices.contains(e.target as Node)) devices.open = false
})
document.addEventListener('keydown', e => {
  if (e.key === 'Escape') {
    if (capture) return endDictation()
    if (devices.open) { devices.open = false; return }
    if (!menu.hidden) { showMenu(false); el('model').focus(); return }
    if (!review.open && !card.hidden && card.classList.contains('expanded')) return card.querySelector<HTMLButtonElement>('.draft-actions button')?.click()
    if (state?.busy) send('stop')
    else if (!dialog.open && !review.open && state?.page !== 'chat') page('chat')
  }
  if (e.key === 'F5' || (e.ctrlKey && e.key === 'r')) e.preventDefault()
})
const picker = el<HTMLInputElement>('image-file')
const attach = el<HTMLButtonElement>('attach')
const thumbnail = el<HTMLImageElement>('thumbnail')
let vision: Model[] = []
let attachment: string | undefined
let reading = false
let imageTicket = 0
let sent: { text: string, url: string, previous: string | undefined } | undefined
const thumbnails = new Map<string, string>()
function clearImage() {
  imageTicket++
  attachment = undefined
  reading = false
  thumbnail.removeAttribute('src')
  el('attachment').hidden = true
  picker.value = ''
  resizeInput()
}
function canAttach() {
  if (state.busy || state.building || state.page !== 'chat' || window !== window.top) return false
  if (vision.includes(state.model)) return true
  window.receive({ kind: 'error', text: 'Choisis NemoChonk Nano ou Qwen Q3 ou Q4 avec un projecteur vision installé.' })
  return false
}
async function prepareImage(file: File) {
  if (!canAttach()) return
  clearImage()
  const ticket = ++imageTicket
  reading = true
  resizeInput()
  try {
    if (!['image/jpeg', 'image/png', 'image/webp'].includes(file.type) || file.size > 20 * 1024 * 1024)
      throw new Error('Choisis une image PNG, JPEG ou WebP de 20 Mio maximum.')
    const bitmap = await createImageBitmap(file)
    try {
      if (ticket !== imageTicket) return
      const scale = Math.min(1, 1600 / Math.max(bitmap.width, bitmap.height))
      const canvas = node('canvas')
      canvas.width = Math.max(1, Math.round(bitmap.width * scale))
      canvas.height = Math.max(1, Math.round(bitmap.height * scale))
      const ctx = canvas.getContext('2d')!
      ctx.fillStyle = '#fff'
      ctx.fillRect(0, 0, canvas.width, canvas.height)
      ctx.drawImage(bitmap, 0, 0, canvas.width, canvas.height)
      const url = canvas.toDataURL('image/jpeg', 0.9)
      if (url.length > 4194304 || !url.startsWith('data:image/jpeg;base64,')) throw new Error('Image trop volumineuse. Essaie une image plus petite.')
      attachment = thumbnail.src = url
      el('image-name').textContent = file.name || 'Capture'
      el('image-size').textContent = canvas.width + ' × ' + canvas.height + ' · Traitement local'
      el('attachment').hidden = false
      el('alert').hidden = true
      input.focus()
    } finally { bitmap.close() }
  } catch (error) {
    if (ticket === imageTicket) window.receive({ kind: 'error', text: error instanceof Error && !(error instanceof DOMException) ? error.message : 'Image illisible.' })
  } finally {
    if (ticket === imageTicket) { reading = false; resizeInput() }
  }
}
attach.onclick = () => { if (canAttach()) picker.click() }
picker.onchange = () => {
  const file = picker.files?.[0]
  picker.value = ''
  if (file) void prepareImage(file)
}
el('remove-image').onclick = () => { clearImage(); input.focus() }
document.addEventListener('paste', e => {
  if (review.open || dialog.open || state?.page !== 'chat') return
  const file = Array.from(e.clipboardData?.files ?? []).find(f => f.type.startsWith('image/'))
  if (file) { e.preventDefault(); void prepareImage(file) }
  else if (e.target === input && e.clipboardData && state.messageBytes) {
    const next = input.value.slice(0, input.selectionStart) + e.clipboardData.getData('text/plain') + input.value.slice(input.selectionEnd)
    if (next.length > input.maxLength || new TextEncoder().encode(next).length > state.messageBytes) {
      e.preventDefault()
      window.receive({ kind: 'error', text: 'Collage trop long pour un seul message. Découpe le texte en plusieurs parties.' })
    }
  }
})
function showImage(body: HTMLElement, url: string) {
  const img = node('img', '', 'sent-image')
  img.src = url
  img.alt = 'Image envoyée'
  body.before(img)
}

function resizeInput() {
  input.style.height = 'auto'
  input.style.height = input.scrollHeight + 'px'
  el<HTMLButtonElement>('submit').disabled = !!capture || state?.building || reading || (!state?.busy && !input.value.trim() && !attachment)
  attach.disabled = !!state?.busy || !!state?.building || reading
  attach.hidden = window !== window.top
}
function submit() {
  if (capture) return
  if (state.busy) return send('stop')
  if (state.building || reading || (!input.value.trim() && !attachment) || (attachment && !canAttach())) return
  const text = input.value.trim() || (editing ? 'Décris cette image sans modifier les fichiers.' : 'Décris cette image.')
  if (state.messageBytes && new TextEncoder().encode(text).length > state.messageBytes) {
    window.receive({ kind: 'error', text: 'Message trop long. Limite de ' + state.messageBytes.toLocaleString('fr-FR') + ' octets UTF-8.' })
    return
  }
  send(editing ? 'develop' : 'ask', { text, image: attachment, thinking: thinking.value })
}
input.oninput = resizeInput
input.onkeydown = e => {
  if (e.key === 'Enter' && !e.shiftKey && !e.isComposing) {
    e.preventDefault()
    if (!state.busy) submit()
  }
}
el('submit').onclick = submit
el('call').onclick = () => send(state.busy ? 'stop' : 'call')
el('preview').onclick = () => send('preview')

function renderLibrary(s: Snapshot) {
  const list = el('list')
  const notes = s.page === 'memory'
  el('heading').textContent = notes ? 'Mémoire' : 'Modèles locaux'
  el('add').hidden = !notes
  el('intro').textContent = notes ? 'Notes que tu as confirmées pour cette discussion.' : 'Choisis un profil. Le modèle se charge au premier message.'
  list.replaceChildren()
  list.className = notes ? '' : 'cards'
  if (notes) {
    for (const item of s.entries.filter(e => e.verified && e.topic).reverse()) {
      const row = node('div', '', 'row')
      const tools = node('footer')
      tools.append(button('Modifier', () => edit(item)), button('Oublier', () => edit(item, true)))
      row.append(node('strong', item.topic!), tools)
      const card = node('article', '', 'card')
      card.append(row, node('p', item.content))
      list.append(card)
    }
    if (!list.children.length) {
      const empty = node('div', 'Aucune note pour le moment.', 'empty')
      empty.prepend(icon('memory'))
      list.append(empty)
    }
    return
  }
  for (const id of Object.keys(models) as Model[]) {
    const m = models[id]
    const card = node('article', '', 'card')
    const row = node('div', '', 'row')
    const badge = node('span', '', 'badge')
    badge.append(icon(m.icon))
    const ok = installed.includes(id)
    const paused = id === 'haru' && !liveEnabled
    row.append(badge, node('small', !ok ? 'Profil absent' : paused ? 'En pause' : id === s.loaded && id !== 'simulation' ? 'En mémoire' : 'Disponible'))
    const actions = node('footer')
    if (ok) {
      if (id !== 'haru') actions.append(button('Discuter', () => select(id, 'chat'), 'chat'))
      if (id === 'haru' && !paused) actions.append(button('Voix', () => select(id, 'voice'), 'wave'))
      if (s.loaded === id && id !== 'simulation') actions.append(button('Libérer', () => send('stop')))
    } else actions.append(node('small', 'Vérifie config/' + id + '.local.json'))
    card.append(row, node('strong', m.name), node('p', paused ? 'Direct désactivé dans le profil Haru.' : m.info), actions)
    list.append(card)
  }
}
function copyButton(label: string, read: () => string) {
  const b = node('button', 'Copier', 'copy')
  b.setAttribute('aria-label', label)
  b.onclick = async () => {
    try {
      await navigator.clipboard.writeText(read())
      b.textContent = 'Copié'
    } catch { b.textContent = 'Copie impossible' }
    setTimeout(() => { b.textContent = 'Copier' }, 1800)
  }
  return b
}

// Only the Rust renderer chooses the structure. Strings remain DOM text nodes.
function formatted(part: Part): Node {
  if (typeof part === 'string') return document.createTextNode(part)
  const { tag, children, value } = part
  if (tag === 'pre') {
    const wrap = node('div', '', 'code-block')
    const bar = node('div', '', 'code-bar')
    const pre = node('pre')
    const code = node('code')
    code.append(...children.map(formatted))
    pre.append(code)
    bar.append(node('span', value || 'Code'), copyButton('Copier le code', () => code.textContent ?? ''))
    wrap.append(bar, pre)
    return wrap
  }
  if (tag === 'link') {
    // Keep WebView navigation closed. Expose the address for reading and copying.
    const link = node('span', '', 'link')
    link.append(...children.map(formatted))
    if (value && value !== link.textContent) link.append(node('span', ' (' + value + ')', 'url'))
    return link
  }
  if (!tags.includes(tag)) return document.createTextNode('')
  const item = node(tag)
  if (tag === 'ol' && value) item.setAttribute('start', value)
  if ((tag === 'td' || tag === 'th') && value) item.style.textAlign = value
  item.append(...children.map(formatted))
  if (tag === 'blockquote') {
    const quote = node('div')
    quote.append(...item.childNodes)
    item.append(quote, copyButton('Copier la citation', () => quote.innerText))
  }
  if (tag === 'table') {
    const wrap = node('div', '', 'table-wrap')
    wrap.append(item)
    return wrap
  }
  return item
}

function message(user: boolean, text: string, parts?: Part[]) {
  const wrap = node('div', '', 'message ' + (user ? 'user' : 'assistant'))
  if (!user) {
    const title = node('strong', 'Agentix')
    title.prepend(icon('logo'))
    wrap.append(title)
  }
  const body = user ? node('p', text) : node('div', '', 'markdown')
  if (parts) body.replaceChildren(...parts.map(formatted))
  else body.textContent = text
  wrap.append(body)
  el('messages').append(wrap)
  return body
}
function scrollLog() {
  const area = state.page === 'voice' ? transcript : el('chatlog')
  area.scrollTop = area.scrollHeight
}
function activity(busy: boolean) {
  thinking.disabled = busy || state.building
  const voice = state.page === 'voice'
  state.busy = busy
  workshopBar()
  document.body.classList.toggle('in-call', voice && busy)
  for (const b of document.querySelectorAll<HTMLButtonElement>('[data-page],#recent button,#new,#speak,#model')) b.disabled = busy || state.building
  const send = el<HTMLButtonElement>('submit')
  dictate.disabled = busy || state.building || window !== window.top
  send.title = busy ? 'Arrêter (Échap)' : 'Envoyer'
  send.setAttribute('aria-label', send.title)
  send.replaceChildren(icon(busy ? 'stop' : 'send'))
  const call = el('call')
  call.replaceChildren(icon(busy ? 'stop' : 'mic'), node('span', busy ? 'Arrêter' : 'Démarrer la conversation'))
  call.classList.toggle('danger', busy)
  el('preview').hidden = busy || !voice || !liveEnabled || !installed.includes('haru')
  resizeInput()
}
function metrics(used?: number, rate?: number | null) {
  const limit = state.contextTokens
  el('metrics').hidden = !limit || !canEdit(state.model)
  el('speed').hidden = !rate
  el('speed').textContent = rate ? rate.toLocaleString('fr-FR', { maximumFractionDigits: 1 }) + ' tok/s' : ''
  const capacity = limit?.toLocaleString('fr-FR') ?? ''
  el('context').textContent = 'Contexte ' + (used === undefined ? capacity + ' tokens' : used.toLocaleString('fr-FR') + ' / ' + capacity)
}
function render(s: Snapshot) {
  if (capture && (state.session !== s.session || state.model !== s.model || s.page !== 'chat' || s.busy || s.building)) endDictation()
  const reset = state?.session !== s.session || state.model !== s.model || (!s.loaded && state.loaded)
  if (state?.session !== s.session || !canEdit(s.model) || s.page !== 'chat') editing = false
  if (state?.session !== s.session) {
    log.replaceChildren()
    folded = false
    archive = undefined
    completed = false
    input.value = ''
    clearImage()
    sent = undefined
    thumbnails.clear()
  } else if (state.model !== s.model) clearImage()
  const keepTranscript = state?.page === 'voice' && s.page === 'voice' && state.model === s.model
  if (running && !s.busy) {
    running = false
    liveItem = undefined
    el('work-status').textContent = completed ? 'Terminé' : 'Interrompu'
    log.append(node('div', completed ? 'Terminé' : 'Interrompu', 'work-end'))
    current = undefined
  }
  inspectWork()
  state = s
  historyLayout()
  const voice = s.page === 'voice'
  const chat = s.page === 'chat'
  input.maxLength = s.model === 'nemochonk' && s.messageBytes ? s.messageBytes : 16000
  if (reset) metrics()
  el('back').hidden = chat
  el('settings').setAttribute('aria-current', s.page === 'memory' ? 'page' : 'false')
  el('recent').replaceChildren()
  for (const session of s.recent) {
    const row = node('div', '', 'recent-item')
    const b = button(session.title, () => send('open', { id: session.id }), 'chat')
    b.classList.add('session')
    b.classList.toggle('active', s.session === session.id)
    b.title = session.title
    const remove = node('button', '', 'remove')
    remove.title = 'Supprimer la discussion'
    remove.setAttribute('aria-label', 'Supprimer la discussion « ' + session.title + ' »')
    remove.append(icon('trash'))
    remove.onclick = () => askDelete(session)
    row.append(b, remove)
    el('recent').append(row)
  }
  if (!s.recent.length) el('recent').append(node('p', 'Aucune discussion récente'))
  el('home').hidden = !voice && !chat
  el('library').hidden = chat || voice
  el('model-name').textContent = models[s.model].name
  el('thinking-picker').hidden = s.page !== 'chat' || !canEdit(s.model)
  el('model').title = models[s.model].name + (s.loaded === s.model && canEdit(s.model) ? ' · En mémoire' : '')
  showMenu(false)
  menu.replaceChildren()
  for (const id of installed.filter(m => m !== 'haru')) {
    const b = button(models[id].name, () => select(id, 'chat'), models[id].icon)
    if (s.model === id) b.append(icon('check'))
    menu.append(b)
  }
  const manage = button('Gérer les modèles', () => page('models'), 'cube')
  manage.className = 'manage'
  menu.append(manage)
  el('compose').hidden = !chat
  el('speak').hidden = !liveEnabled || !installed.includes('haru')
  el('call-controls').hidden = !voice
  el('greet').textContent = voice ? models[s.model].name : greeting
  el('subtitle').textContent = voice ? liveEnabled ? 'Micro coupé' : 'Direct en pause · Micro coupé' : 'Comment puis-je t’aider aujourd’hui ?'
  el('call').hidden = !liveEnabled
  el<HTMLButtonElement>('call').disabled = !installed.includes(s.model)
  el('call-help').textContent = !installed.includes(s.model) ? 'Profil vocal absent. Consulte la page Modèles.' :
    liveEnabled ? 'Dialogue simultané · Sans historique · Casque conseillé' : 'Direct désactivé dans le profil vocal.'
  if (!keepTranscript) transcript.textContent = ''
  transcript.hidden = !voice || !transcript.textContent
  const simulated = s.model === 'simulation'
  el('hint').textContent = simulated ? 'Choisis un modèle local pour générer une réponse.' : 'Maj + Entrée pour une nouvelle ligne'
  const turns = s.entries.filter(e => !e.verified)
  el('messages').replaceChildren()
  el('chatlog').hidden = !chat || (!turns.length && !s.hasDraft)
  el('welcome').hidden = chat && (!!turns.length || s.hasDraft)
  if (sent) {
    const last = turns.findLast(e => e.source === 'user')
    if (last && last.content === sent.text && last.id !== sent.previous) {
      thumbnails.set(last.id, sent.url)
      if (thumbnails.size > 8) thumbnails.delete(thumbnails.keys().next().value!)
    }
    sent = undefined
  }
  if (chat) for (const e of turns) {
    const body = message(e.source === 'user', e.content, e.markdown)
    const url = thumbnails.get(e.id)
    if (url) showImage(body, url)
  }
  if (!chat && !voice) renderLibrary(s)
  activity(s.busy)
  if (!s.hasDraft) {
    card.replaceChildren()
    pending = proposal = undefined
  }
  updateCard()
  answer = undefined
  if (completed && chat) {
    const last = el('messages').lastElementChild
    if (last) last.scrollIntoView({ block: 'start' })
  } else scrollLog()
}
window.receive = packet => {
  switch (packet.kind) {
    case 'dictation': {
      if (capture?.id !== packet.id) return
      const text = packet.text?.trim()
      endDictation(packet.error)
      if (!text) return
      const start = input.selectionStart
      const end = input.selectionEnd
      const before = /\S$/.test(input.value.slice(0, start)) ? ' ' : ''
      const after = /^\S/.test(input.value.slice(end)) ? ' ' : ''
      const insert = before + text + after
      if (input.value.length + insert.length - (end - start) > input.maxLength) {
        window.receive({ kind: 'error', text: 'Message trop long. Dictée à recopier · ' + text })
        return
      }
      input.setRangeText(insert, start, end, 'end')
      resizeInput()
      input.focus()
      return
    }
    case 'archiveStart':
      if (state.session === packet.session && !running) archive = new Archive()
      return
    case 'archiveItem':
      if (state.session === packet.session) archive?.append(packet.item)
      return
    case 'archiveEnd':
      if (state.session === packet.session && archive && !running) {
        archive.end()
        log.replaceChildren(archive.rows)
        folded = log.childElementCount > 0
        archive = undefined
        historyLayout()
        log.scrollTop = log.scrollHeight
      }
      return
    case 'workStep':
      if (running) {
        current = undefined
        el('work-status').textContent = 'Étape ' + (++step) + ' · Analyse…'
        if (step === 1 && !selected) code.textContent = 'En attente du premier outil…'
      }
      return
    case 'workText': workText('text', packet.text); return
    case 'reasoning': workText('reasoning', packet.text); return
    case 'writing': writing(packet.path, packet.text, packet.selecting); return
    case 'tool': beginTool(packet.title); return
    case 'toolResult': finishTool(packet); return
    case 'proposal':
      pending = packet
      if (packet.resume && canEdit(state.model)) {
        editing = true
        workshopBar()
      }
      updateCard()
      return
    case 'review': showReview(packet.draft); return
    case 'closedReview': review.close(); return
    case 'version': review.close(); window.alert(packet.text); return
    case 'init':
      installed = packet.installed
      vision = packet.vision ?? []
      liveEnabled = packet.liveEnabled
      if (/^[\p{L}-]{1,20}$/u.test(packet.name)) greeting = 'Bonjour, ' + packet.name
      return
    case 'state':
      if (state && (state.loaded !== packet.loaded || state.busy)) send('gpu')
      render(packet)
      return
    case 'metrics':
      metrics(packet.used, packet.rate)
      return
    case 'gpu': {
      const [gpu, second] = packet.gpus ?? []
      const gib = (n: number) => (n / 1024).toLocaleString('fr-FR', { maximumFractionDigits: 1 })
      const show = (card: typeof gpu, suffix: string) => {
        el('gpu' + suffix).textContent = card ? card.name.replace(/^NVIDIA (GeForce )?/, '') : 'GPU indisponible'
        el('usage' + suffix).textContent = card ? gib(card.usedMib) + ' / ' + gib(card.totalMib) + ' Gio' : '—'
        el('fill' + suffix).style.width = (card ? 100 * card.usedMib / card.totalMib : 0) + '%'
      }
      show(gpu, '')
      el('secondary').hidden = !second
      if (second) show(second, '2')
      return
    }
    case 'error':
      if (review.open) el('review-error').textContent = packet.text
      else if (dialog.open) el('form-error').textContent = packet.text
      else if (deleteDialog.open) {
        el('delete-error').textContent = packet.text
        el<HTMLButtonElement>('delete-confirm').disabled = false
      }
      else {
        el('alert').querySelector('span')!.textContent = packet.text
        el('alert').hidden = false
      }
      return
    case 'saved': dialog.close(); return
    case 'deleted': deleteDialog.close(); return
    case 'start':
      inspectWork()
      completed = false
      metrics()
      showMenu(false)
      card.hidden = true
      partial = false
      if (state.page === 'voice') {
        transcript.textContent = ''
        transcript.hidden = true
        el('subtitle').textContent = 'Démarrage…'
      } else {
        input.value = ''
        el('welcome').hidden = true
        el('chatlog').hidden = false
        const body = message(true, packet.text)
        if (packet.image) {
          showImage(body, packet.image)
          sent = { text: packet.text, url: packet.image, previous: state.entries.findLast(e => e.source === 'user')?.id }
          clearImage()
        }
        if (packet.workshop) startWork(packet.text)
        else {
          answer = message(false, 'Préparation…')
          scrollLog()
        }
      }
      activity(true)
      return
    case 'voiceProfile':
      el('call-help').textContent = packet.text
      return
    case 'markdown':
      if (running) {
        completed = true
        answer = message(false, '')
        if (!selected) showWork()
      }
      if (answer) {
        answer.replaceChildren(...packet.parts.map(formatted))
        partial = true
        scrollLog()
      }
      return
    case 'status':
      if (state.page === 'voice') el('subtitle').textContent = packet.text
      else if (running) el('work-status').textContent = packet.text
      else if (answer && !partial) answer.textContent = packet.text
      return
    case 'heard':
    case 'reply':
    case 'delta':
      if (state.page === 'voice') {
        el('subtitle').textContent = packet.kind === 'heard' ? 'Réponse en cours…' : state.model === 'haru' ? 'En direct · Micro actif' : 'Lecture…'
        transcript.hidden = false
        if (packet.kind !== 'delta') transcript.append(packet.kind === 'heard' ? '\nToi · ' : '\nAgentix · ')
        transcript.append(packet.text)
      }
      scrollLog()
  }
}
send('ready')
