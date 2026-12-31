<script setup lang="ts">
import { computed, onMounted, onUnmounted, ref, watch } from 'vue'
import { listen } from '@tauri-apps/api/event'
import Sidebar from './components/Sidebar.vue'
import Conversation from './components/Conversation.vue'
import SettingsModal from './components/SettingsModal.vue'
import UpdateBanner from './components/UpdateBanner.vue'
import LinkViewer from './components/LinkViewer.vue'
import {
  api,
  onChatDelta,
  onChatDone,
  onChatReasoning,
  onModelsUpdated,
  onSystemEvent,
  onTodoUpdated,
  onAgentStatus,
  onAgentNote,
  onAgentState,
  onScheduleFired,
  onScheduleUpdated,
  onWakeSignal,
  onToolRequest,
  onToolResult,
} from './api'
import {
  buildHistory,
  insertTask,
  moveTask,
  promoteInterrupt as promoteTask,
  removeTask,
} from './queue'
import { checkForUpdate, decideUpdate } from './update'
import { sortModels } from './models'
import { buildToolStep, finalizeStepText } from './processSteps'
import type { Update } from '@tauri-apps/plugin-updater'
import type {
  AgentSessionState,
  Bootstrap,
  ChatMessageUi,
  ChatMode,

  ChatSession,
  PasteAttachment,
  ProcessStep,
  QueuedTask,
  ScheduleData,
  TodoState,
  ToolRequestPayload,
  UiChatMessage,
  Workspace,
} from './types'

const uid = () => `${Date.now()}-${Math.random().toString(36).slice(2, 8)}`
const taskAssistant = new Map<string, string>()

function messageForTask(taskId: string): ChatMessageUi | undefined {
  const id = taskAssistant.get(taskId)
  if (!id) return undefined
  for (const s of allSessions.value) {
    const m = s.messages.find((x) => x.id === id)
    if (m) return m
  }
  return undefined
}

function appendProcess(
  taskId: string,
  step: Omit<ProcessStep, 'ts'>,
) {
  const msg = messageForTask(taskId)
  if (!msg) return
  if (!msg.process) msg.process = []
  msg.process.push({ ...step, ts: Date.now() })
  if (msg.process.length > 60) msg.process.splice(0, msg.process.length - 60)
}

const DEFAULT_WORKSPACE: Workspace = { id: 'default', name: '默认空间', dirs: [] }
const makeSession = (workspaceId: string): ChatSession => ({
  id: uid(),
  workspaceId,
  title: '新对话',
  messages: [],
  updatedAt: Date.now(),
})

const config = ref<Record<string, unknown>>({})
const workspaces = ref<Workspace[]>([DEFAULT_WORKSPACE])
const activeWorkspaceId = ref(
  localStorage.getItem('xiaowen-workspace') || DEFAULT_WORKSPACE.id,
)
const allSessions = ref<ChatSession[]>([])
const activeId = ref(localStorage.getItem('xiaowen-session') || '')
const queue = ref<QueuedTask[]>([])
/** 按会话独立执行槽：不同会话可并行，同会话内串行。 */
const activeTasks = ref<Record<string, QueuedTask>>({})
const model = ref('deepseek-chat')
const models = ref<string[]>([])
const pending = ref<PasteAttachment[]>([])
const status = ref('就绪')
const health = ref('')
const settingsOpen = ref(false)
const linkUrl = ref<string | null>(null)
const CHAT_FONT_SIZES = [13, 14, 15, 16, 18, 20]

watch(
  () => config.value.fontSize,
  (v) => {
    const idx = Math.min(6, Math.max(1, typeof v === 'number' ? v : 2)) - 1
    document.documentElement.style.setProperty('--chat-font-size', `${CHAT_FONT_SIZES[idx]}px`)
  },
  { immediate: true },
)
const updateInfo = ref<{ version: string; body?: string } | null>(null)
const updateInstalling = ref(false)
const updatePercent = ref(0)
let pendingUpdate: Update | null = null
const dark = ref(localStorage.getItem('xiaowen-theme') === 'dark')
const mode = ref<ChatMode>(localStorage.getItem('xiaowen-mode') === 'qa' ? 'qa' : 'task')
const fullAccess = ref(false)
const agentState = ref<AgentSessionState | null>(null)
const agentRevisions = new Map<string, number>()
const goalActive = computed(
  () =>
    agentState.value?.mode === 'goal' &&
    agentState.value.goal.phase === 'active' &&
    ['running', 'waitingApproval', 'waitingWake'].includes(agentState.value.phase),
)
const toolRequests = ref<ToolRequestPayload[]>([])
const todoState = ref<TodoState | null>(null)
const scheduleData = ref<ScheduleData>({ items: [] })

watch(dark, (v) => document.documentElement.classList.toggle('dark', v), { immediate: true })
watch(mode, (v) => localStorage.setItem('xiaowen-mode', v))
watch(activeWorkspaceId, (v) => localStorage.setItem('xiaowen-workspace', v))
watch(activeId, (v) => {
  localStorage.setItem('xiaowen-session', v)
  agentState.value = null
  void api.agentStateGet(v).then((s) => {
    if ((agentRevisions.get(s.sessionId) ?? 0) > s.revision) return
    agentRevisions.set(s.sessionId, s.revision)
    if (v === activeId.value) {
      agentState.value = s
      todoState.value = s.todos
    }
  }).catch(() => {
    void api.todoList(v).then((state) => { todoState.value = state }).catch(() => {})
  })
})

const workspaceSessions = computed(() =>
  allSessions.value
    .filter((s) => s.workspaceId === activeWorkspaceId.value)
    .sort((a, b) => b.updatedAt - a.updatedAt),
)
const activeSession = computed(
  () =>
    allSessions.value.find((s) => s.id === activeId.value) ??
    workspaceSessions.value[0] ??
    makeSession(activeWorkspaceId.value),
)
const activeQueue = computed(() =>
  queue.value.filter((t) => t.sessionId === activeSession.value.id),
)
const modelOrder = computed(() => {
  const raw = config.value.modelOrder
  return Array.isArray(raw) ? raw.filter((x): x is string => typeof x === 'string') : []
})
const sortedModels = computed(() => sortModels(models.value, modelOrder.value))
const activeWorkspaceDirs = computed(
  () => workspaces.value.find((w) => w.id === activeWorkspaceId.value)?.dirs ?? [],
)
const streaming = computed(() => Boolean(activeTasks.value[activeSession.value.id]))
const runningSessions = computed(() => Object.keys(activeTasks.value))

let unsubscribers: Array<() => void> = []
let saveTimer: number | undefined
const retriedTasks = new Set<string>()

function persistSoon() {
  if (saveTimer) clearTimeout(saveTimer)
  saveTimer = window.setTimeout(() => {
    void api.saveWorkspaceState(workspaces.value, allSessions.value).catch(() => {})
  }, 400)
}

function ensureActiveSession() {
  if (!workspaces.value.some((w) => w.id === activeWorkspaceId.value)) {
    activeWorkspaceId.value = workspaces.value[0]?.id ?? DEFAULT_WORKSPACE.id
  }
  if (!allSessions.value.some((s) => s.id === activeId.value && s.workspaceId === activeWorkspaceId.value)) {
    const first = workspaceSessions.value[0]
    if (first) activeId.value = first.id
    else {
      const s = makeSession(activeWorkspaceId.value)
      allSessions.value.push(s)
      activeId.value = s.id
      persistSoon()
    }
  }
}

function restoreWorkspaceState(cfg: Record<string, unknown>) {
  const ws = cfg.workspaces
  if (Array.isArray(ws)) {
    const parsed: Workspace[] = []
    for (const raw of ws) {
      if (!raw || typeof raw !== 'object') continue
      const w = raw as Partial<Workspace>
      if (typeof w.id !== 'string' || typeof w.name !== 'string') continue
      parsed.push({
        id: w.id,
        name: w.name,
        dirs: Array.isArray(w.dirs)
          ? w.dirs.filter((d): d is string => typeof d === 'string' && !!d.trim())
          : [],
      })
    }
    if (parsed.length) workspaces.value = parsed
  }
  const ss = cfg.sessions
  if (Array.isArray(ss)) {
    const parsed: ChatSession[] = []
    for (const raw of ss) {
      if (!raw || typeof raw !== 'object') continue
      const s = raw as Partial<ChatSession>
      if (typeof s.id !== 'string' || typeof s.workspaceId !== 'string') continue
      if (!workspaces.value.some((w) => w.id === s.workspaceId)) continue
      parsed.push({
        id: s.id,
        workspaceId: s.workspaceId,
        title: typeof s.title === 'string' ? s.title : '新对话',
        updatedAt: typeof s.updatedAt === 'number' ? s.updatedAt : Date.now(),
        messages: Array.isArray(s.messages)
          ? s.messages
              .filter((m): m is ChatMessageUi => !!m && typeof m.text === 'string' && (m.role === 'user' || m.role === 'assistant'))
              .map((m) => ({
                id: typeof m.id === 'string' ? m.id : uid(),
                role: m.role,
                text: m.text,
                attachments: Array.isArray(m.attachments) ? m.attachments : [],
                elapsedMs: m.elapsedMs ?? undefined,
                error: m.error ?? false,
                interrupted: m.interrupted ?? false,
              }))
          : [],
      })
    }
    allSessions.value = parsed
  }
  ensureActiveSession()
}

function applyBootstrap(b: Bootstrap) {
  config.value = b.config
  model.value = String(b.config.model ?? model.value)
  if (b.models.length) models.value = b.models
  health.value = b.health
  fullAccess.value = b.config.fullAccess === true
  restoreWorkspaceState(b.config)
  if (Object.keys(activeTasks.value).length === 0) {
    status.value = b.hotkeyError ? `热键降级：${b.hotkeyError}` : '就绪'
  }
}

onMounted(async () => {
  ensureActiveSession()
  try {
    applyBootstrap(await api.bootstrap())
    await Promise.all(allSessions.value.map((s) => api.resetStreaming(s.id).catch(() => {})))
    await syncPetWindow()
    if (status.value === '就绪') await refreshModels(true)
    const bootState = await api.agentStateGet(activeSession.value.id).catch(() => null)
    if (bootState) {
      agentRevisions.set(bootState.sessionId, bootState.revision)
      agentState.value = bootState
      todoState.value = bootState.todos
    } else {
      todoState.value = await api.todoList(activeSession.value.id).catch(() => null)
    }
    scheduleData.value = await api.scheduleList().catch(() => ({ items: [] }))
    window.setTimeout(() => void runUpdateCheck(), 2000)
  } catch (e) {
    status.value = String(e)
  }

  unsubscribers = await Promise.all([
    onChatDelta((p) => {
      const task = activeTasks.value[p.sessionId]
      const s = allSessions.value.find((x) => x.id === p.sessionId)
      const msg = s?.messages.find((m) => m.id === task?.assistantMessageId)
      if (msg) msg.text += p.delta
    }),
    onChatReasoning((p) => {
      const msg = messageForTask(p.taskId)
      if (!msg) return
      msg.reasoningChars = p.chars
      if (p.delta) msg.reasoningText = ((msg.reasoningText || '') + p.delta).slice(-6000)
    }),
    onChatDone((p) => {
      const finished = activeTasks.value[p.sessionId]
      const s = allSessions.value.find((x) => x.id === p.sessionId)
      const msg = s?.messages.find((m) => m.id === finished?.assistantMessageId)
      if (msg) {
        msg.elapsedMs = p.elapsedMs
        if (!p.ok && p.text === '已停止') {
          msg.interrupted = true
          if (!msg.text) msg.text = '（已中断）'
        } else if (!p.ok) {
          const reason = p.text.startsWith('任务未收尾') ? p.text : `请求失败：${p.text}`
          msg.text = msg.text ? `${msg.text}\n\n${reason}` : reason
          msg.error = true
        }
      }
      appendProcess(p.taskId, {
        kind: 'done',
        text: p.ok
          ? `已完成（${Math.max(1, Math.round(p.elapsedMs / 1000))} s）`
          : p.text === '已停止'
            ? '已中断'
            : `请求失败：${p.text.slice(0, 120)}`,
        ok: p.ok,
      })
      delete activeTasks.value[p.sessionId]
      const wasInterrupted = queue.value.some((t) => t.sessionId === p.sessionId && t.interrupt)
      const hasQueued = queue.value.some((t) => t.sessionId === p.sessionId)
      if (p.sessionId === activeSession.value.id) {
        if (!p.ok && p.text === '已停止' && wasInterrupted) {
          status.value = '已中断，立即执行插话…'
        } else if (p.ok) {
          status.value = hasQueued ? '已完成，继续执行队列…' : '已完成'
        } else {
          status.value = p.text
        }
      }
      persistSoon()
      if (finished && p.ok) void api.appendHistory({ role: 'assistant', content: p.text, ts: Date.now() }).catch(() => {})
      pump()
    }),
    onModelsUpdated((list) => {
      models.value = list
      status.value = `已加载 ${list.length} 个模型`
    }),
    onSystemEvent((kind) => {
      if (kind === 'settings') settingsOpen.value = true
      else if (kind === 'voice') status.value = '语音问答（P2 接入）'
      else if (kind === 'check-update') void runUpdateCheck(true)
      else if (kind === 'toggle-pet') void togglePet()
    }),
    listen('pet-click', () => {
      status.value = '小问宠物：有什么吩咐？'
    }),
    onToolRequest((p) => {
      toolRequests.value = toolRequests.value.filter(
        (x) => !(x.taskId === p.taskId && x.callId === p.callId),
      )
      toolRequests.value.push(p)
      const step = buildToolStep(p.name, p.summary, p.arguments, undefined, undefined, p.callId)
      finalizeStepText(step)
      appendProcess(p.taskId, step)
      if (p.sessionId === activeSession.value.id) status.value = `等待工具确认：${p.name}`
    }),
    onToolResult((p) => {
      const req = toolRequests.value.find(
        (x) => x.taskId === p.taskId && x.callId === p.callId,
      )
      toolRequests.value = toolRequests.value.filter(
        (x) => !(x.taskId === p.taskId && x.callId === p.callId),
      )
      const msg = messageForTask(p.taskId)
      const prev = msg?.process?.find((s) => s.callId === p.callId && s.kind === 'tool')
      const step = buildToolStep(
        p.name,
        req?.summary ?? prev?.summary,
        undefined,
        p.ok,
        p.output,
        p.callId,
      )
      if (prev) {
        if (!step.target && prev.target) step.target = prev.target
        if (step.added === undefined && prev.added !== undefined) step.added = prev.added
        if (step.removed === undefined && prev.removed !== undefined) step.removed = prev.removed
        if (msg?.process) {
          const idx = msg.process.indexOf(prev)
          if (idx >= 0) msg.process.splice(idx, 1)
        }
      }
      finalizeStepText(step, p.ok)
      appendProcess(p.taskId, step)
      if (p.sessionId === activeSession.value.id) {
        status.value = p.ok ? `工具完成：${p.name}` : `工具失败：${p.name}`
      }
    }),
    onTodoUpdated((p) => {
      if (p.sessionId === activeSession.value.id) todoState.value = p.state
    }),
    onAgentState((p) => {
      if ((agentRevisions.get(p.sessionId) ?? 0) > p.revision) return
      agentRevisions.set(p.sessionId, p.revision)
      if (p.sessionId === activeSession.value.id) {
        agentState.value = p
        todoState.value = p.todos
      }
    }),
    onAgentNote((p) => {
      const flat = p.text.replace(/\s+/g, ' ').trim()
      appendProcess(p.taskId, {
        kind: 'thinking',
        text: flat.slice(0, 80) || '继续推进',
        detail: flat.length > 80 ? flat : undefined,
      })
    }),
    onAgentStatus((p) => {
      if (p.sessionId === activeSession.value.id) status.value = p.text
      if (/重试|自动推进|已达|清单|停止|中断|阶段|唤醒/.test(p.text)) {
        appendProcess(p.taskId, { kind: 'status', text: p.text })
      }
    }),
    onScheduleUpdated((p) => {
      scheduleData.value = p
    }),
    onScheduleFired((p) => {
      status.value = `定时任务触发：${p.title}`
      enqueue(`[定时任务：${p.title}]\n${p.prompt}`, [], false)
    }),
    onWakeSignal((p) => {
      status.value = `异步唤醒：${p.taskId}`
      enqueue(`[异步唤醒：${p.taskId}]\n${p.result}`, [], false)
    }),
  ])
})

onUnmounted(() => {
  unsubscribers.forEach((fn) => fn())
  if (saveTimer) clearTimeout(saveTimer)
})

// ---- 工作空间 ----
function switchWorkspace(id: string) {
  if (!workspaces.value.some((w) => w.id === id)) return
  activeWorkspaceId.value = id
  ensureActiveSession()
  pending.value = []
  status.value = `已切换到「${workspaces.value.find((w) => w.id === id)?.name}」`
}

async function createWorkspace(payload: { name: string; dir: string }) {
  const trimmed = payload.name.trim()
  if (!trimmed) return
  const dir = await api.prepareWorkspaceDir(payload.dir.trim() || null).catch((e) => {
    status.value = String(e)
    return ''
  })
  if (!dir) return
  const ws: Workspace = { id: uid(), name: trimmed, dirs: [dir] }
  workspaces.value.push(ws)
  activeWorkspaceId.value = ws.id
  const s = makeSession(ws.id)
  allSessions.value.push(s)
  activeId.value = s.id
  pending.value = []
  status.value = `已创建工作空间「${trimmed}」，工作目录：${dir}`
  persistSoon()
}

function renameWorkspace(id: string, name: string) {
  const trimmed = name.trim()
  const ws = workspaces.value.find((w) => w.id === id)
  if (!ws || !trimmed) return
  ws.name = trimmed
  status.value = `已重命名为「${trimmed}」`
  persistSoon()
}

async function updateWorkspaceDir(id: string, dir: string) {
  const ws = workspaces.value.find((w) => w.id === id)
  if (!ws) return
  const prepared = await api.prepareWorkspaceDir(dir.trim() || null).catch((e) => {
    status.value = String(e)
    return ''
  })
  if (!prepared) return
  ws.dirs = [prepared]
  persistSoon()
  status.value = `已更改「${ws.name}」的工作目录：${prepared}`
}

function deleteWorkspace(id: string) {
  if (workspaces.value.length <= 1) {
    status.value = '至少保留一个工作空间'
    return
  }
  const busy = Object.keys(activeTasks.value).some(
    (sid) => allSessions.value.find((s) => s.id === sid)?.workspaceId === id,
  )
  if (busy) {
    status.value = '该空间有任务正在生成，无法删除'
    return
  }
  const removeIds = new Set(allSessions.value.filter((s) => s.workspaceId === id).map((s) => s.id))
  queue.value = queue.value.filter((t) => !removeIds.has(t.sessionId))
  allSessions.value = allSessions.value.filter((s) => s.workspaceId !== id)
  workspaces.value = workspaces.value.filter((w) => w.id !== id)
  if (activeWorkspaceId.value === id) activeWorkspaceId.value = workspaces.value[0].id
  ensureActiveSession()
  status.value = '已删除工作空间'
  persistSoon()
}

async function addWorkspaceDir() {
  const picked = await api.pickDirectory().catch(() => null)
  if (!picked) return
  const ws = workspaces.value.find((w) => w.id === activeWorkspaceId.value)
  if (!ws) return
  if (!ws.dirs.includes(picked)) {
    ws.dirs = [...ws.dirs, picked]
    persistSoon()
  }
  status.value = `已绑定工作目录：${picked}`
}

function removeWorkspaceDir(dir: string) {
  const ws = workspaces.value.find((w) => w.id === activeWorkspaceId.value)
  if (!ws) return
  ws.dirs = ws.dirs.filter((d) => d !== dir)
  persistSoon()
  status.value = `已解绑工作目录：${dir}`
}

// ---- 会话 ----
function newSession() {
  const s = makeSession(activeWorkspaceId.value)
  allSessions.value.unshift(s)
  activeId.value = s.id
  pending.value = []
  status.value = '已新建对话'
  persistSoon()
}

function selectSession(id: string) {
  activeId.value = id
  pending.value = []
  persistSoon()
}

function renameSession(id: string, title: string) {
  const s = allSessions.value.find((x) => x.id === id)
  if (!s) return
  s.title = title.trim()
  s.updatedAt = Date.now()
  persistSoon()
  status.value = `已重命名为「${s.title}」`
}

async function setPrimaryWorkspaceDir(dir: string) {
  const ws = workspaces.value.find((w) => w.id === activeWorkspaceId.value)
  if (!ws) return
  const prepared = await api.prepareWorkspaceDir(dir.trim() || null).catch((e) => {
    status.value = String(e)
    return ''
  })
  if (!prepared) return
  ws.dirs = [prepared, ...ws.dirs.filter((d) => d !== prepared)]
  persistSoon()
  status.value = `已设置工作目录：${prepared}`
}

function removeSession(id: string) {
  if (queue.value.some((t) => t.sessionId === id) || activeTasks.value[id]) {
    status.value = '该会话有队列任务，无法删除'
    return
  }
  allSessions.value = allSessions.value.filter((s) => s.id !== id)
  ensureActiveSession()
  persistSoon()
}

async function refreshModels(silent = false) {
  if (!silent) status.value = '正在拉取模型列表…'
  try {
    const list = await api.refreshModels()
    models.value = list
    if (!silent) status.value = `已加载 ${list.length} 个模型`
  } catch (e) {
    if (!silent) status.value = String(e)
    else if (String(e).includes('API Key')) status.value = '请先在设置里配置 API Key'
  }
}

async function selectModel(m: string) {
  try {
    applyBootstrap(await api.selectModel(m))
    status.value = `已切换模型：${m}`
  } catch (e) {
    status.value = String(e)
  }
}

// ---- 桌面宠物 ----
async function syncPetWindow() {
  try {
    const boot = await api.setPetVisible(config.value.petEnabled !== false, false)
    config.value = boot.config
  } catch {
    // 原生层兜底由 Rust setup 完成
  }
}

async function togglePet() {
  const visible = config.value.petEnabled !== false
  const next = !visible
  try {
    const boot = await api.setPetVisible(next, true)
    config.value = boot.config
    status.value = next ? '桌面宠物已显示（Ctrl+Alt+P 召唤）' : '桌面宠物已隐藏'
  } catch (e) {
    status.value = String(e)
  }
}

async function onOpenLink(url: string) {
  if (config.value.linkOpenMode === 'system') {
    try {
      await api.openExternal(url)
    } catch (e) {
      status.value = String(e)
    }
  } else {
    linkUrl.value = url
  }
}

async function onTodoToggle(id: string) {
  try {
    todoState.value = await api.todoToggle(activeSession.value.id, id)
  } catch (e) {
    status.value = String(e)
  }
}

async function onTodoClear() {
  try {
    todoState.value = await api.todoClear(activeSession.value.id)
  } catch (e) {
    status.value = String(e)
  }
}

async function onFeedback(msg: ChatMessageUi, positive: boolean) {
  try {
    await api.memoryFeedback(positive, positive ? '' : msg.text)
    status.value = positive ? '已记录正向反馈' : '已记录反馈并沉淀风格约定'
  } catch (e) {
    status.value = String(e)
  }
}

// ---- Agent 工具确认 ----
async function approveTool(req: ToolRequestPayload, ok: boolean) {
  toolRequests.value = toolRequests.value.filter((x) => x !== req)
  status.value = ok ? `正在执行：${req.name}` : `已拒绝：${req.name}`
  try {
    await api.approveTool(req.taskId, req.callId, ok)
  } catch (e) {
    status.value = String(e)
  }
}

async function toggleFullAccess() {
  try {
    const boot = await api.setConfig({ fullAccess: !fullAccess.value })
    config.value = boot.config
    fullAccess.value = boot.config.fullAccess === true
    status.value = fullAccess.value ? '已开启完全访问（高危命令仍需确认）' : '已关闭完全访问'
  } catch (e) {
    status.value = String(e)
  }
}

// ---- 自动更新 ----
async function runUpdateCheck(manual = false) {
  const decision = decideUpdate(config.value, manual)
  if (!decision.shouldCheck) return
  if (manual) status.value = '正在检查更新…'
  const u = await checkForUpdate()
  if (!u) {
    if (manual) status.value = '已是最新版本'
    return
  }
  pendingUpdate = u
  if (decision.autoInstall) {
    await installUpdate()
  } else {
    updateInfo.value = { version: u.version, body: u.body }
    status.value = `发现新版本 v${u.version}`
  }
}

async function installUpdate() {
  const u = pendingUpdate
  if (!u || updateInstalling.value) return
  updateInstalling.value = true
  updatePercent.value = 0
  updateInfo.value = { version: u.version, body: u.body }
  status.value = '正在下载更新…'
  try {
    let total = 0
    let done = 0
    await u.downloadAndInstall((ev) => {
      if (ev.event === 'Started') total = ev.data.contentLength ?? 0
      else if (ev.event === 'Progress') {
        done += ev.data.chunkLength
        updatePercent.value = total > 0 ? Math.min(99, Math.round((done / total) * 100)) : 50
      } else if (ev.event === 'Finished') {
        updatePercent.value = 100
      }
    })
  } catch (e) {
    status.value = `更新失败：${String(e)}`
    updateInstalling.value = false
    updateInfo.value = null
  }
}

function dismissUpdate() {
  updateInfo.value = null
  void pendingUpdate?.close()
  pendingUpdate = null
}

// ---- 发送队列 ----
function enqueue(text: string, attachments: PasteAttachment[], interrupt = false) {
  if (!config.value.apiKeySet && !String(config.value.apiKey || '').trim()) {
    status.value = '请先在设置里配置 API Key'
    return
  }
  const session = activeSession.value
  const body = text || '看看这个附件'
  if (session.messages.length === 0) {
    session.title = (text || '多媒体对话').slice(0, 18)
  }
  session.updatedAt = Date.now()
  const userMessageId = uid()
  const assistantMessageId = uid()
  const userMsg: ChatMessageUi = { id: userMessageId, role: 'user', text: body, attachments }
  const assistantMsg: ChatMessageUi = { id: assistantMessageId, role: 'assistant', text: '', attachments: [] }
  if (interrupt) {
    assistantMsg.interrupted = false
  }
  session.messages.push(userMsg, assistantMsg)

  const task: QueuedTask = {
    id: uid(),
    sessionId: session.id,
    mode: mode.value,
    text: body,
    attachments,
    userMessageId,
    assistantMessageId,
    interrupt,
  }
  taskAssistant.set(task.id, assistantMessageId)
  queue.value = insertTask(queue.value, task, interrupt)
  if (interrupt) {
    if (activeTasks.value[session.id]) void api.stopChat(session.id)
    status.value = '插话已插队，正在中断当前生成…'
  } else {
    status.value = `已加入队列（${queue.value.filter((t) => t.sessionId === session.id).length} 项）`
  }
  persistSoon()
  pump()
}

/** 按会话并行调度：每个会话独立执行槽，同会话内串行以保持上下文连续。 */
function pump() {
  if (queue.value.length === 0) return
  const bySession = new Map<string, QueuedTask>()
  for (const t of queue.value) {
    if (!bySession.has(t.sessionId) && !activeTasks.value[t.sessionId]) {
      bySession.set(t.sessionId, t)
    }
  }
  for (const [sid, task] of bySession) {
    const s = allSessions.value.find((x) => x.id === sid)
    if (!s) {
      queue.value = queue.value.filter((t) => t.id !== task.id)
      continue
    }
    queue.value = queue.value.filter((t) => t.id !== task.id)
    activeTasks.value[sid] = task
    const ws = workspaces.value.find((w) => w.id === s.workspaceId)
    const dirs = ws?.dirs ?? []
    const history: UiChatMessage[] = buildHistory(s.messages, task.assistantMessageId)
    if (sid === activeSession.value.id) status.value = task.interrupt ? '插话执行中…' : '思考中…'
    void api
      .sendChat(task.sessionId, task.id, task.mode, dirs, history, task.attachments)
      .catch((e) => handleLocalFailure(task, String(e)))
  }
}

function handleLocalFailure(task: QueuedTask, err: string) {
  if (activeTasks.value[task.sessionId]?.id !== task.id) return
  delete activeTasks.value[task.sessionId]
  // 后端会话占位残留时复位并自动重试一次，避免队列连锁失败
  if (err.includes('正在生成中') && !retriedTasks.has(task.id)) {
    retriedTasks.add(task.id)
    void api.resetStreaming(task.sessionId).finally(() => pump())
    return
  }
  const s = allSessions.value.find((x) => x.id === task.sessionId)
  const msg = s?.messages.find((m) => m.id === task.assistantMessageId)
  if (msg && !msg.text) {
    msg.text = `请求失败：${err}`
    msg.error = true
  }
  if (task.sessionId === activeSession.value.id) status.value = err
  pump()
}

function send(text: string) {
  enqueue(text, pending.value.splice(0), false)
}

function sendInterrupt(text: string) {
  enqueue(text, pending.value.splice(0), true)
}

async function clearGoal() {
  try {
    await api.goalClear(activeSession.value.id)
    status.value = '已结束当前目标，可设定新目标'
  } catch (e) {
    status.value = String(e)
  }
}

async function stopChat() {
  try {
    await api.stopChat(activeSession.value.id)
    status.value = '正在停止…'
  } catch (e) {
    status.value = String(e)
  }
}

function removeQueueTask(id: string) {
  const task = queue.value.find((t) => t.id === id)
  if (!task) return
  queue.value = removeTask(queue.value, id)
  const s = allSessions.value.find((x) => x.id === task.sessionId)
  if (s) {
    s.messages = s.messages.filter(
      (m) => m.id !== task.userMessageId && m.id !== task.assistantMessageId,
    )
  }
  status.value = `已删除队列项（剩余 ${queue.value.length} 项）`
  persistSoon()
}

function moveQueueTask(id: string, delta: number) {
  const next = moveTask(queue.value, id, delta)
  if (next === queue.value) return
  queue.value = next
  status.value = '已调整队列顺序'
}

function promoteInterrupt(id: string) {
  const next = promoteTask(queue.value, id)
  if (next === queue.value) return
  queue.value = next
  const t = queue.value.find((x) => x.id === id)
  if (t && activeTasks.value[t.sessionId]) void api.stopChat(t.sessionId)
  status.value = '已插话，正在中断当前生成…'
}

function clearQueue() {
  for (const task of queue.value) {
    const s = allSessions.value.find((x) => x.id === task.sessionId)
    if (s) {
      s.messages = s.messages.filter(
        (m) => m.id !== task.userMessageId && m.id !== task.assistantMessageId,
      )
    }
  }
  queue.value = []
  status.value = '已清空队列'
  persistSoon()
}

function addAttachments(items: PasteAttachment[]) {
  pending.value.push(...items)
  status.value = `已附加 ${pending.value.length} 个文件，按 Enter 加入队列`
}

function removeAttachment(idx: number) {
  pending.value.splice(idx, 1)
  status.value = pending.value.length
    ? `已附加 ${pending.value.length} 个文件，按 Enter 加入队列`
    : '就绪'
}
</script>

<template>
  <div :class="dark ? 'dark' : ''" class="flex h-full w-full">
    <Sidebar
      :workspaces="workspaces"
      :active-workspace-id="activeWorkspaceId"
      :sessions="workspaceSessions"
      :active-id="activeSession.id"
      :running-sessions="runningSessions"
      :dark="dark"
      :health="health"
      @switch-workspace="switchWorkspace"
      @create-workspace="createWorkspace"
      @rename-workspace="renameWorkspace"
      @delete-workspace="deleteWorkspace"
      @set-workspace-dir="setPrimaryWorkspaceDir"
      @update-workspace-dir="updateWorkspaceDir"
      @rename-session="renameSession"
      @new-session="newSession"
      @select="selectSession"
      @remove-session="removeSession"
      @toggle-theme="dark = !dark"
      @open-settings="settingsOpen = true"
      @check-update="runUpdateCheck(true)"
    />
    <Conversation
      :session="activeSession"
      :streaming="streaming"
      :model="model"
      :models="sortedModels"
      :mode="mode"
      :todo-state="todoState"
      :full-access="fullAccess"
      :goal-active="goalActive"
      :tool-requests="toolRequests"
      :pending="pending"
      :status="status"
      :dark="dark"
      :queue="activeQueue"
      :active-task="activeTasks[activeSession.id] ?? null"
      @send="send"
      @interrupt="sendInterrupt"
      @stop="stopChat"
      @select-model="selectModel"
      @select-mode="mode = $event; status = $event === 'qa' ? '问答模式：快速响应' : $event === 'goal' ? '目标模式：持续自主执行直到目标达成' : '任务模式：调用工具，交付产物'"
      @toggle-full-access="toggleFullAccess"
      @clear-goal="clearGoal"
      @approve-tool="approveTool"
      @refresh-models="refreshModels()"
      @add-attachments="addAttachments"
      @remove-attachment="removeAttachment"
      @remove-queue-task="removeQueueTask"
      @move-queue-task="moveQueueTask"
      @promote-interrupt="promoteInterrupt"
      @clear-queue="clearQueue"
      @open-link="onOpenLink"
      @feedback="onFeedback"
      @rename-session="renameSession"
      @todo-toggle="onTodoToggle"
      @todo-clear="onTodoClear"
      @toggle-theme="dark = !dark"
      @hint="status = $event"
    />
    <SettingsModal
      :open="settingsOpen"
      :config="config"
      :models="models"
      :current-model="model"
      :pet-enabled="config.petEnabled !== false"
      :workspace-name="workspaces.find((w) => w.id === activeWorkspaceId)?.name || '默认空间'"
      :workspace-dirs="activeWorkspaceDirs"
      :schedule-data="scheduleData"
      @close="settingsOpen = false"
      @saved="(c) => { config = c }"
      @models-updated="(list) => { models = list; status = `已加载 ${list.length} 个模型` }"
      @select-model="selectModel"
      @check-update="runUpdateCheck(true)"
      @toggle-pet="togglePet"
      @toggle-full-access="toggleFullAccess"
      @add-workspace-dir="addWorkspaceDir"
      @remove-workspace-dir="removeWorkspaceDir"
      @schedule-updated="(d) => { scheduleData = d }"
    />
    <UpdateBanner
      v-if="updateInfo"
      :version="updateInfo.version"
      :body="updateInfo.body"
      :percent="updatePercent"
      :installing="updateInstalling"
      @install="installUpdate"
      @dismiss="dismissUpdate"
    />
    <LinkViewer :url="linkUrl" @close="linkUrl = null" />
  </div>
</template>
