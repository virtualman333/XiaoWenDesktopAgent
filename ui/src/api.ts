import { invoke } from '@tauri-apps/api/core'
import { listen } from '@tauri-apps/api/event'
import type {
  Bootstrap,
  DeltaPayload,
  DonePayload,
  PasteAttachment,
  ReasoningPayload,
  UiChatMessage,
} from './types'

export const api = {
  bootstrap: () => invoke<Bootstrap>('bootstrap'),
  getHealth: () => invoke<string>('get_health'),
  setConfig: (patch: Record<string, unknown>) =>
    invoke<Bootstrap>('set_config', { patch }),
  selectModel: (model: string) =>
    invoke<Bootstrap>('select_model', { model }),
  refreshModels: () => invoke<string[]>('refresh_models'),
  readClipboardAttachments: () =>
    invoke<PasteAttachment[]>('read_clipboard_attachments'),
  appendHistory: (entry: Record<string, unknown>) =>
    invoke<void>('append_chat_history', { entry }),
  stopChat: () => invoke<void>('stop_chat'),
  sendChat: (
    sessionId: string,
    messages: UiChatMessage[],
    attachments: PasteAttachment[],
  ) =>
    invoke<void>('send_chat', { sessionId, messages, attachments }),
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
