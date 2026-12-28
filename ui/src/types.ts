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
  hotkeyError: string | null
  apiKeySet: boolean
}

export interface UiChatMessage {
  role: 'user' | 'assistant'
  text: string
}

export interface ChatMessageUi {
  id: string
  role: 'user' | 'assistant'
  text: string
  attachments: PasteAttachment[]
  reasoningChars?: number
  elapsedMs?: number
  error?: boolean
}

export interface ChatSession {
  id: string
  title: string
  messages: ChatMessageUi[]
}

export interface DeltaPayload {
  sessionId: string
  delta: string
}

export interface ReasoningPayload {
  sessionId: string
  chars: number
}

export interface DonePayload {
  sessionId: string
  ok: boolean
  text: string
  elapsedMs: number
}
