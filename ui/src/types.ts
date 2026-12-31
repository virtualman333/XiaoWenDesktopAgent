export type ChatMode = 'task' | 'goal' | 'qa'

export interface PasteAttachment {
  kind: 'image' | 'video'
  dataUrl?: string
  path?: string
  name: string
}

export interface Bootstrap {
  config: Record<string, unknown>
  health: string
  models: string[]
  streaming: boolean
  activeSessions?: string[]
  hotkeyError: string | null
  apiKeySet: boolean
}

export interface UiChatMessage {
  role: 'user' | 'assistant'
  text: string
}

export type StepAction =
  | 'read'
  | 'write'
  | 'edit'
  | 'list'
  | 'search'
  | 'run'
  | 'screenshot'
  | 'system'
  | 'todo'
  | 'status'
  | 'done'

export interface ProcessStep {
  kind: 'thinking' | 'status' | 'tool' | 'done'
  text: string
  detail?: string
  ok?: boolean
  ts: number
  action?: StepAction
  label?: string
  target?: string
  added?: number
  removed?: number
  callId?: string
  summary?: string
}

export interface ChatMessageUi {
  id: string
  role: 'user' | 'assistant'
  text: string
  attachments: PasteAttachment[]
  reasoningChars?: number
  reasoningText?: string
  process?: ProcessStep[]
  elapsedMs?: number
  error?: boolean
  interrupted?: boolean
}

export interface ChatSession {
  id: string
  workspaceId: string
  title: string
  messages: ChatMessageUi[]
  updatedAt: number
}

export interface Workspace {
  id: string
  name: string
  dirs: string[]
}

export interface QueuedTask {
  id: string
  sessionId: string
  mode: ChatMode
  text: string
  attachments: PasteAttachment[]
  userMessageId: string
  assistantMessageId: string
  interrupt?: boolean
}

export interface DeltaPayload {
  sessionId: string
  taskId: string
  delta: string
}

export interface ReasoningPayload {
  sessionId: string
  taskId: string
  delta: string
  chars: number
}

export interface DonePayload {
  sessionId: string
  taskId: string
  ok: boolean
  text: string
  elapsedMs: number
}

export interface ToolRequestPayload {
  sessionId: string
  taskId: string
  callId: string
  name: string
  arguments: Record<string, unknown>
  risk: 'low' | 'medium' | 'high'
  summary: string
}

export interface ToolResultPayload {
  sessionId: string
  taskId: string
  callId: string
  name: string
  ok: boolean
  output: string
}

export interface TodoItem {
  id: string
  text: string
  status: 'pending' | 'in_progress' | 'completed'
}

export interface TodoState {
  version: number
  items: TodoItem[]
  plan: string
  updatedAt: number
}

export interface TodoUpdatedPayload {
  sessionId: string
  state: TodoState
}

export interface AgentStatusPayload {
  sessionId: string
  taskId: string
  text: string
}

export type AgentPhase =
  | 'idle'
  | 'running'
  | 'waitingApproval'
  | 'waitingWake'
  | 'completed'
  | 'blocked'
  | 'stopped'

export interface AgentFingerprint {
  toolSig: string
  text: string
  todoSig: string
}

export interface AgentSessionState {
  sessionId: string
  revision: number
  mode: string
  phase: AgentPhase
  round: number
  completionRetries: number
  toolTurns: number
  goalStall: number
  stagnationWarned: boolean
  stagnationHits?: number
  recentRounds: AgentFingerprint[]
  todoWrites: number
  todos: TodoState
  goal: {
    objective: string
    phase: string
    rounds: number
    maxRounds: number
    blockedReason?: string | null
    consecutiveBlocked: number
    updatedAt: number
  }
  updatedAt: number
}

export interface AgentNotePayload {
  sessionId: string
  taskId: string
  text: string
}

export interface ScheduleItem {
  id: string
  title: string
  prompt: string
  kind: 'once' | 'daily' | 'weekly' | 'interval'
  date?: string | null
  time?: string | null
  weekdays: number[]
  intervalMin?: number | null
  enabled: boolean
  createdAt: number
  lastFired?: string | null
  lastFiredEpoch?: number | null
  fireCount: number
}

export interface ScheduleData {
  items: ScheduleItem[]
}

export interface SkillEntry {
  id: string
  name: string
  description: string
  path: string
  sourceDir: string
  scope: 'user' | 'project' | 'session'
  enabled: boolean
}

export interface McpServerInfo {
  id: string
  name: string
  scope?: 'user' | 'project' | 'session' | null
  connected: boolean
  toolCount: number
  error?: string | null
}

export interface ScheduleFiredPayload {
  id: string
  title: string
  prompt: string
}

export interface MemoryItem {
  id: string
  kind: string
  content: string
  source: string
  createdAt: number
  hits: number
  lastUsedAt: number | null
}

export interface MemoryData {
  version: number
  items: MemoryItem[]
  positive: number
  negative: number
  styleHint: string
}
