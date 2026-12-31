import { invoke } from '@tauri-apps/api/core'
import { listen } from '@tauri-apps/api/event'
import type {
  ChatMode,
  Bootstrap,
  McpServerInfo,
  MemoryData,
  TodoState,
  TodoUpdatedPayload,
  AgentSessionState,
  AgentStatusPayload,
  AgentNotePayload,
  DeltaPayload,
  DonePayload,
  PasteAttachment,
  ReasoningPayload,
  ScheduleData,
  ScheduleFiredPayload,
  SkillEntry,
  ToolRequestPayload,
  ToolResultPayload,
  UiChatMessage,
  Workspace,
  ChatSession,
} from './types'

export const api = {
  bootstrap: () => invoke<Bootstrap>('bootstrap'),
  getConfigDir: () => invoke<string>('get_config_dir'),
  petLoaded: () => invoke<void>('pet_loaded'),
  setPetVisible: (visible: boolean, persist: boolean) =>
    invoke<Bootstrap>('set_pet_visible', { visible, persist }),
  pickDirectory: () => invoke<string | null>('pick_directory'),
  prepareWorkspaceDir: (dir: string | null) =>
    invoke<string>('prepare_workspace_dir', { dir }),
  scheduleList: () => invoke<ScheduleData>('schedule_list'),
  scheduleCreate: (patch: Record<string, unknown>) =>
    invoke<ScheduleData>('schedule_create', { patch }),
  scheduleToggle: (id: string, enabled?: boolean) =>
    invoke<ScheduleData>('schedule_toggle', { id, enabled }),
  scheduleDelete: (id: string) => invoke<ScheduleData>('schedule_delete', { id }),
  wakeTask: (taskId: string, result?: string) =>
    invoke<string>('wake_task', { taskId, result }),
  agentStateGet: (sessionId: string) =>
    invoke<AgentSessionState>('agent_state_get', { sessionId }),
  goalClear: (sessionId: string) => invoke<void>('goal_clear', { sessionId }),
  skillList: (workspaceDirs: string[]) =>
    invoke<SkillEntry[]>('skill_list', { workspaceDirs }),
  mcpStatus: () => invoke<McpServerInfo[]>('mcp_status'),
  mcpReload: (workspaceDirs: string[]) =>
    invoke<string[]>('mcp_reload', { workspaceDirs }),
  trustProjectDir: (dir: string) => invoke<void>('trust_project_dir', { dir }),
  setScopeDisabled: (kind: 'skill' | 'mcp', id: string, disabled: boolean) =>
    invoke<void>('set_scope_disabled', { kind, id, disabled }),
  enhancePrompt: (text: string) => invoke<string>('enhance_prompt', { text }),
  openExternal: (url: string) => invoke<void>('open_external', { url }),
  todoList: (sessionId: string) => invoke<TodoState>('todo_list', { sessionId }),
  todoClear: (sessionId: string) => invoke<TodoState>('todo_clear', { sessionId }),
  todoToggle: (sessionId: string, id: string) =>
    invoke<TodoState>('todo_toggle', { sessionId, id }),
  memoryList: () => invoke<MemoryData>('memory_list'),
  memoryAdd: (kind: string, content: string) =>
    invoke<MemoryData>('memory_add', { kind, content }),
  memoryDelete: (id: string) => invoke<MemoryData>('memory_delete', { id }),
  memoryClear: () => invoke<MemoryData>('memory_clear'),
  memoryFeedback: (positive: boolean, messageText: string) =>
    invoke<MemoryData>('memory_feedback', { positive, messageText }),
  getHealth: () => invoke<string>('get_health'),
  setConfig: (patch: Record<string, unknown>) =>
    invoke<Bootstrap>('set_config', { patch }),
  selectModel: (model: string) =>
    invoke<Bootstrap>('select_model', { model }),
  refreshModels: () => invoke<string[]>('refresh_models'),
  readClipboardAttachments: () =>
    invoke<PasteAttachment[]>('read_clipboard_attachments'),
  saveWorkspaceState: (workspaces: Workspace[], sessions: ChatSession[]) =>
    invoke<void>('save_workspace_state', {
      workspaces: workspaces.map(({ id, name, dirs }) => ({ id, name, dirs: dirs ?? [] })),
      sessions: sessions.map((s) => ({
        id: s.id,
        workspaceId: s.workspaceId,
        title: s.title,
        updatedAt: s.updatedAt,
        messages: s.messages.map((m) => ({
          id: m.id,
          role: m.role,
          text: m.text,
          // 图片 data URL 不落盘，避免 config.json 膨胀；保留附件名作为提示
          attachments: m.attachments.map((a) =>
            a.kind === 'image'
              ? { kind: 'image', name: a.name, dataUrl: '' }
              : { kind: 'video', name: a.name, path: a.path },
          ),
          elapsedMs: m.elapsedMs ?? null,
          error: m.error ?? false,
          interrupted: m.interrupted ?? false,
        })),
      })),
    }),
  appendHistory: (entry: Record<string, unknown>) =>
    invoke<void>('append_chat_history', { entry }),
  approveTool: (taskId: string, callId: string, approve: boolean) =>
    invoke<void>('approve_tool', { taskId, callId, approve }),
  stopChat: (sessionId: string) => invoke<void>('stop_chat', { sessionId }),
  resetStreaming: (sessionId: string) => invoke<void>('reset_streaming', { sessionId }),
  sendChat: (
    sessionId: string,
    taskId: string,
    mode: ChatMode,
    workspaceDirs: string[],
    messages: UiChatMessage[],
    attachments: PasteAttachment[],
  ) =>
    invoke<void>('send_chat', { sessionId, taskId, mode, workspaceDirs, messages, attachments }),
}

export function onChatDelta(fn: (p: DeltaPayload) => void) {
  return listen<DeltaPayload>('chat-delta', (e) => fn(e.payload))
}

export function onChatReasoning(fn: (p: ReasoningPayload) => void) {
  return listen<ReasoningPayload>('chat-reasoning', (e) => fn(e.payload))
}

export function onChatDone(fn: (p: DonePayload) => void) {
  return listen<DonePayload>('chat-done', (e) => fn(e.payload))
}

export function onModelsUpdated(fn: (models: string[]) => void) {
  return listen<string[]>('models-updated', (e) => fn(e.payload))
}

export function onSystemEvent(fn: (kind: string) => void) {
  return listen<string>('system-event', (e) => fn(e.payload))
}

export function onToolRequest(fn: (p: ToolRequestPayload) => void) {
  return listen<ToolRequestPayload>('tool-request', (e) => fn(e.payload))
}

export function onToolResult(fn: (p: ToolResultPayload) => void) {
  return listen<ToolResultPayload>('tool-result', (e) => fn(e.payload))
}

export function onTodoUpdated(fn: (p: TodoUpdatedPayload) => void) {
  return listen<TodoUpdatedPayload>('todo-updated', (e) => fn(e.payload))
}

export function onAgentStatus(fn: (p: AgentStatusPayload) => void) {
  return listen<AgentStatusPayload>('agent-status', (e) => fn(e.payload))
}

export function onAgentNote(fn: (p: AgentNotePayload) => void) {
  return listen<AgentNotePayload>('agent-note', (e) => fn(e.payload))
}

export function onAgentState(fn: (p: AgentSessionState) => void) {
  return listen<AgentSessionState>('agent-state', (e) => fn(e.payload))
}

export function onScheduleFired(fn: (p: ScheduleFiredPayload) => void) {
  return listen<ScheduleFiredPayload>('schedule-fired', (e) => fn(e.payload))
}

export function onScheduleUpdated(fn: (p: ScheduleData) => void) {
  return listen<ScheduleData>('schedule-updated', (e) => fn(e.payload))
}

export function onWakeSignal(fn: (p: { taskId: string; result: string }) => void) {
  return listen<{ taskId: string; result: string }>('wake-signal', (e) => fn(e.payload))
}
