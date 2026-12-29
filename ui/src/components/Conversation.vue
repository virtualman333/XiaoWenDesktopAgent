<script setup lang="ts">
import { nextTick, ref, watch } from 'vue'
import { Check, Pencil, RefreshCw, Sun, Moon, X } from '@lucide/vue'
import MessageItem from './MessageItem.vue'
import Composer from './Composer.vue'
import QueuePanel from './QueuePanel.vue'
import ToolApprovalCard from './ToolApprovalCard.vue'
import type {
  ChatMode,
  ChatSession,
  PasteAttachment,
  QueuedTask,
  ToolRequestPayload,
  ToolResultPayload,
  ChatMessageUi,
  TodoState,
} from '../types'
import TodoPanel from './TodoPanel.vue'

const props = defineProps<{
  session: ChatSession
  streaming: boolean
  model: string
  models: string[]
  mode: ChatMode
  todoState: TodoState | null
  fullAccess: boolean
  toolRequests: ToolRequestPayload[]
  toolResults: ToolResultPayload[]
  pending: PasteAttachment[]
  status: string
  dark: boolean
  queue: QueuedTask[]
  activeTask: QueuedTask | null
}>()

const emit = defineEmits<{
  send: [text: string]
  interrupt: [text: string]
  stop: []
  selectModel: [model: string]
  selectMode: [mode: ChatMode]
  toggleFullAccess: []
  approveTool: [req: ToolRequestPayload, ok: boolean]
  refreshModels: []
  addAttachments: [items: PasteAttachment[]]
  removeAttachment: [index: number]
  removeQueueTask: [id: string]
  moveQueueTask: [id: string, delta: number]
  promoteInterrupt: [id: string]
  clearQueue: []
  openLink: [url: string]
  feedback: [message: ChatMessageUi, positive: boolean]
  executePlan: [text: string]
  renameSession: [id: string, title: string]
  todoToggle: [id: string]
  todoClear: []
  toggleTheme: []
  hint: [text: string]
}>()

const scroller = ref<HTMLElement | null>(null)
const editingTitle = ref(false)
const titleDraft = ref('')

function startTitleEdit() {
  titleDraft.value = props.session.title
  editingTitle.value = true
}

function commitTitle() {
  if (!editingTitle.value) return
  editingTitle.value = false
  const title = titleDraft.value.trim()
  if (title && title !== props.session.title) emit('renameSession', props.session.id, title)
}

watch(
  () => [
    props.session.id,
    props.session.messages.length,
    props.session.messages.at(-1)?.text.length,
    props.session.messages.at(-1)?.process?.length,
  ],
  async () => {
    await nextTick()
    const el = scroller.value
    if (el) el.scrollTop = el.scrollHeight
  },
  { flush: 'post' },
)
</script>

<template>
  <main class="flex h-full min-w-0 flex-1 flex-col" style="background: var(--bg)">
    <header
      class="flex h-[54px] shrink-0 items-center justify-between border-b px-6"
      style="border-color: var(--border)"
    >
      <div class="flex min-w-0 items-center gap-2">
        <img src="../assets/logo.png" alt="" class="h-4 w-4 shrink-0 rounded-[4px] object-contain" />
        <template v-if="editingTitle">
          <input
            v-model="titleDraft"
            class="w-[200px] rounded-md border px-2 py-0.5 text-[14px] font-semibold outline-none"
            style="background: var(--bg); border-color: var(--brand); color: var(--text)"
            autofocus
            @keydown.enter.prevent="commitTitle"
            @keydown.esc.prevent="editingTitle = false"
            @blur="commitTitle"
          />
          <button class="p-0.5" style="color: var(--brand)" title="保存名称" @mousedown.prevent="commitTitle">
            <Check :size="13" />
          </button>
          <button class="p-0.5" style="color: var(--muted)" title="取消" @mousedown.prevent="editingTitle = false">
            <X :size="13" />
          </button>
        </template>
        <template v-else>
          <button
            class="truncate text-left text-[15px] font-semibold hover:underline"
            :title="`${session.title}（点击重命名）`"
            @click="startTitleEdit"
          >{{ session.title }}</button>
          <button
            class="p-0.5 hover:text-[var(--brand)]"
            style="color: var(--muted)"
            title="重命名会话"
            @click="startTitleEdit"
          >
            <Pencil :size="12" />
          </button>
        </template>
      </div>
      <div class="flex items-center gap-1">
        <button
          class="flex h-7 w-7 items-center justify-center rounded-md transition-colors hover:bg-[var(--hover)]"
          style="color: var(--muted)"
          title="刷新模型列表"
          @click="emit('refreshModels')"
        >
          <RefreshCw :size="15" />
        </button>
        <button
          class="flex h-7 w-7 items-center justify-center rounded-md transition-colors hover:bg-[var(--hover)]"
          style="color: var(--muted)"
          :title="dark ? '切换浅色主题' : '切换深色主题'"
          @click="emit('toggleTheme')"
        >
          <Sun v-if="dark" :size="15" />
          <Moon v-else :size="15" />
        </button>
      </div>
    </header>

    <div ref="scroller" class="flex-1 overflow-y-auto">
      <div class="mx-auto flex min-h-full w-full max-w-[760px] flex-col px-6">
        <div v-if="!session.messages.length" class="flex flex-1 flex-col justify-center pt-6 pb-12">
          <h1 class="text-[28px] font-semibold tracking-tight">你好，我是小问</h1>
          <p class="mt-2.5 text-[14px]" style="color: var(--muted)">
            随时吩咐。可以直接 Ctrl+V 粘贴图片或视频，Enter 加入队列。
          </p>
          <div class="mt-7 flex flex-col gap-2 text-[13px]" style="color: var(--muted)">
            <div>· 看看这张报错截图是什么原因</div>
            <div>· 把这段视频里的关键信息总结一下</div>
            <div>· 帮我梳理一下今天的任务</div>
          </div>
        </div>

        <div v-else class="flex flex-col gap-6 pt-7 pb-8">
          <MessageItem
            v-for="m in session.messages"
            :key="m.id"
            :message="m"
            :streaming="streaming && m.id === session.messages.at(-1)?.id"
            :queued="queue.some((t) => t.assistantMessageId === m.id)"
            :plan-mode="mode === 'plan'"
            @open-link="emit('openLink', $event)"
            @feedback="(msg, ok) => emit('feedback', msg, ok)"
            @execute-plan="emit('executePlan', $event)"
          />
        </div>

        <div class="sticky bottom-0 mt-auto pt-2 pb-4" style="background: var(--bg)">
          <TodoPanel
            :state="todoState"
            @toggle="emit('todoToggle', $event)"
            @clear="emit('todoClear')"
          />
          <ToolApprovalCard
            :requests="toolRequests"
            :results="toolResults"
            @approve="(req, ok) => emit('approveTool', req, ok)"
          />
          <QueuePanel
            :queue="queue"
            :active-task="activeTask"
            @remove="emit('removeQueueTask', $event)"
            @move="(id, delta) => emit('moveQueueTask', id, delta)"
            @promote-interrupt="emit('promoteInterrupt', $event)"
            @clear="emit('clearQueue')"
          />
          <Composer
            :model="model"
            :models="models"
            :mode="mode"
            :full-access="fullAccess"
            :streaming="streaming"
            :has-queue="queue.length > 0 || streaming"
            :pending="pending"
            :status="status"
            @send="emit('send', $event)"
            @interrupt="emit('interrupt', $event)"
            @stop="emit('stop')"
            @select-model="emit('selectModel', $event)"
            @select-mode="emit('selectMode', $event)"
            @toggle-full-access="emit('toggleFullAccess')"
            @add-attachments="emit('addAttachments', $event)"
            @remove-attachment="emit('removeAttachment', $event)"
            @hint="emit('hint', $event)"
          />
        </div>
      </div>
    </div>
  </main>
</template>
