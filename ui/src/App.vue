<script setup lang="ts">
import { computed, onMounted, onUnmounted, ref, watch } from 'vue'
import Sidebar from './components/Sidebar.vue'
import Conversation from './components/Conversation.vue'
import SettingsModal from './components/SettingsModal.vue'
import {
  api,
  onChatDelta,
  onChatDone,
  onChatReasoning,
  onModelsUpdated,
  onSystemEvent,
} from './api'
import type {
  Bootstrap,
  ChatSession,
  PasteAttachment,
  UiChatMessage,
} from './types'

const uid = () => `${Date.now()}-${Math.random().toString(36).slice(2, 8)}`
const makeSession = (): ChatSession => ({ id: uid(), title: '新对话', messages: [] })

const config = ref<Record<string, unknown>>({})
const sessions = ref<ChatSession[]>([makeSession()])
const activeId = ref(sessions.value[0].id)
const model = ref('deepseek-chat')
const models = ref<string[]>([])
const pending = ref<PasteAttachment[]>([])
const streaming = ref(false)
const status = ref('就绪')
const health = ref('')
const settingsOpen = ref(false)
const dark = ref(localStorage.getItem('xiaowen-theme') === 'dark')
watch(dark, (v) => document.documentElement.classList.toggle('dark', v), { immediate: true })

const activeSession = computed(
  () => sessions.value.find((s) => s.id === activeId.value) ?? sessions.value[0],
)

let unsubscribers: Array<() => void> = []

function applyBootstrap(b: Bootstrap) {
  config.value = b.config
  model.value = String(b.config.model ?? model.value)
  if (b.models.length) models.value = b.models
  health.value = b.health
  if (!streaming.value) status.value = b.hotkeyError ? `热键降级：${b.hotkeyError}` : '就绪'
}

onMounted(async () => {
  try {
    applyBootstrap(await api.bootstrap())
    if (status.value === '就绪') await refreshModels(true)
  } catch (e) {
    status.value = String(e)
  }

  unsubscribers = await Promise.all([
    onChatDelta((p) => {
      const s = sessions.value.find((x) => x.id === p.sessionId)
      const last = s?.messages.at(-1)
      if (s && last && last.role === 'assistant') last.text += p.delta
    }),
    onChatReasoning((p) => {
      const s = sessions.value.find((x) => x.id === p.sessionId)
      const last = s?.messages.at(-1)
      if (s && last && last.role === 'assistant') last.reasoningChars = p.chars
    }),
    onChatDone((p) => {
      streaming.value = false
      const s = sessions.value.find((x) => x.id === p.sessionId)
      const last = s?.messages.at(-1)
      if (s && last && last.role === 'assistant') {
        last.elapsedMs = p.elapsedMs
        if (!p.ok && !last.text) {
          last.text = `请求失败：${p.text}`
          last.error = true
        }
      }
      status.value = p.ok ? '已完成' : p.text
      void api.appendHistory({ role: 'assistant', content: p.text, ts: Date.now() }).catch(() => {})
    }),
    onModelsUpdated((list) => {
      models.value = list
      status.value = `已加载 ${list.length} 个模型`
    }),
    onSystemEvent((kind) => {
      if (kind === 'settings') settingsOpen.value = true
      else if (kind === 'voice') status.value = '语音问答（P2 接入）'
    }),
  ])
})

onUnmounted(() => unsubscribers.forEach((fn) => fn()))

function toggleTheme() {
  dark.value = !dark.value
  localStorage.setItem('xiaowen-theme', dark.value ? 'dark' : 'light')
}

function newSession() {
  if (streaming.value) return
  const s = makeSession()
  sessions.value.unshift(s)
  activeId.value = s.id
  pending.value = []
  status.value = '已新建对话'
}

function selectSession(id: string) {
  if (streaming.value) return
  activeId.value = id
  pending.value = []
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

async function send(text: string) {
  if (streaming.value) return
  const attachments = pending.value.splice(0)
  const body = text || '看看这个附件'
  const s = activeSession.value
  if (s.messages.length === 0) {
    s.title = (text || '多媒体对话').slice(0, 18)
  }
  const userId = uid()
  const assistantId = uid()
  s.messages.push({ id: userId, role: 'user', text: body, attachments })
  s.messages.push({ id: assistantId, role: 'assistant', text: '', attachments: [] })

  const history: UiChatMessage[] = s.messages
    .filter((m) => m.id !== assistantId && !!m.text.trim())
    .map((m) => ({ role: m.role, text: m.text }))
  void api.appendHistory({ role: 'user', content: body, ts: Date.now() }).catch(() => {})

  streaming.value = true
  status.value = '思考中…'
  try {
    await api.sendChat(s.id, history, attachments)
  } catch (e) {
    streaming.value = false
    const last = s.messages.at(-1)
    if (last && last.role === 'assistant' && !last.text) {
      last.text = `请求失败：${String(e)}`
      last.error = true
    }
    status.value = String(e)
  }
}

async function stopChat() {
  try {
    await api.stopChat()
    status.value = '正在停止…'
  } catch (e) {
    status.value = String(e)
  }
}

function addAttachments(items: PasteAttachment[]) {
  pending.value.push(...items)
  status.value = `已附加 ${pending.value.length} 个文件，按 Enter 发送`
}

function removeAttachment(idx: number) {
  pending.value.splice(idx, 1)
  status.value = pending.value.length
    ? `已附加 ${pending.value.length} 个文件，按 Enter 发送`
    : '就绪'
}
</script>

<template>
  <div :class="dark ? 'dark' : ''" class="flex h-full w-full">
    <Sidebar
      :sessions="sessions"
      :active-id="activeId"
      :dark="dark"
      :health="health"
      @new-session="newSession"
      @select="selectSession"
      @toggle-theme="toggleTheme"
      @open-settings="settingsOpen = true"
    />
    <Conversation
      :session="activeSession"
      :streaming="streaming"
      :model="model"
      :models="models"
      :pending="pending"
      :status="status"
      :dark="dark"
      @send="send"
      @stop="stopChat"
      @select-model="selectModel"
      @refresh-models="refreshModels()"
      @add-attachments="addAttachments"
      @remove-attachment="removeAttachment"
      @toggle-theme="toggleTheme"
      @hint="status = $event"
    />
    <SettingsModal
      :open="settingsOpen"
      :config="config"
      @close="settingsOpen = false"
      @saved="(c) => { config = c; void refreshModels(true) }"
    />
  </div>
</template>
