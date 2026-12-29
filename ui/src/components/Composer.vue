<script setup lang="ts">
import { ref, watch } from 'vue'
import {
  ArrowUp,
  Boxes,
  Check,
  ChevronDown,
  ChevronUp,
  Film,
  MessageCircleQuestion,
  Plus,
  ShieldAlert,
  ShieldCheck,
  Sparkles,
  Square,
  Target,
  X,
  Zap,
} from '@lucide/vue'
import { api } from '../api'
import type { ChatMode, PasteAttachment } from '../types'

const props = defineProps<{
  model: string
  models: string[]
  mode: ChatMode
  fullAccess: boolean
  streaming: boolean
  hasQueue: boolean
  pending: PasteAttachment[]
  status: string
  goalActive?: boolean
}>()

const emit = defineEmits<{
  send: [text: string]
  interrupt: [text: string]
  stop: []
  selectModel: [model: string]
  selectMode: [mode: ChatMode]
  toggleFullAccess: []
  clearGoal: []
  addAttachments: [items: PasteAttachment[]]
  removeAttachment: [index: number]
  hint: [text: string]
}>()

const draft = ref('')
const open = ref(false)
const modeOpen = ref(false)
const enhancing = ref(false)

async function enhanceDraft() {
  const text = draft.value.trim()
  if (!text || enhancing.value) return
  enhancing.value = true
  try {
    const out = await api.enhancePrompt(text)
    if (out) draft.value = out
    emit('hint', '提示词已增强')
  } catch (e) {
    emit('hint', String(e))
  } finally {
    enhancing.value = false
  }
}

const MODES: Array<{ id: ChatMode; title: string; desc: string }> = [
  { id: 'task', title: '任务', desc: '调用工具，交付产物' },
  { id: 'goal', title: '目标', desc: '定一个目标，持续自主执行直到完成' },
  { id: 'qa', title: '问答', desc: '询问答疑，快速响应' },
]

function modeIcon(id: ChatMode) {
  return id === 'task' ? Boxes : id === 'goal' ? Target : MessageCircleQuestion
}

async function onPaste(e: ClipboardEvent) {
  e.preventDefault()
  const text = e.clipboardData?.getData('text/plain') ?? ''
  const items = await api.readClipboardAttachments()
  if (items.length) {
    emit('addAttachments', items)
  } else if (text) {
    draft.value += text
  }
}

function onSubmit() {
  const text = draft.value.trim()
  if (!text && !props.pending.length) return
  draft.value = ''
  emit('send', text)
}

function onInterrupt() {
  const text = draft.value.trim()
  if (!text && !props.pending.length) return
  draft.value = ''
  emit('interrupt', text)
}

function onKeydown(e: KeyboardEvent) {
  if (e.key === 'Enter' && !e.shiftKey && !e.isComposing) {
    e.preventDefault()
    onSubmit()
  }
}

watch(
  () => props.streaming,
  (s) => {
    if (s) open.value = false
  },
)
</script>

<template>
  <div class="w-full">
    <div
      v-if="pending.length"
      class="mb-2 flex flex-wrap gap-2 rounded-[10px] border p-2"
      style="background: var(--sidebar); border-color: var(--border)"
    >
      <div
        v-for="(a, idx) in pending"
        :key="idx"
        class="relative group flex flex-col items-start gap-1"
      >
        <img
          v-if="a.kind === 'image' && a.dataUrl"
          :src="a.dataUrl"
          :alt="a.name"
          class="h-[76px] w-auto max-w-[180px] rounded-[7px] object-contain"
        />
        <div
          v-else
          class="flex h-[76px] min-w-[140px] flex-col justify-center gap-1 rounded-[7px] border px-3"
          style="background: var(--code-bg); border-color: var(--border)"
        >
          <span class="flex items-center gap-1 text-[11px]" style="color: var(--brand)">
            <Film :size="12" /> 视频附件
          </span>
          <span class="max-w-[130px] truncate text-[12px]">{{ a.name }}</span>
        </div>
        <button
          class="absolute -right-1.5 -top-1.5 flex h-5 w-5 items-center justify-center rounded-full border text-[11px] opacity-0 transition-opacity group-hover:opacity-100"
          style="background: var(--surface); border-color: var(--border)"
          title="移除"
          @click="emit('removeAttachment', idx)"
        >
          <X :size="11" />
        </button>
      </div>
    </div>

    <div
      class="rounded-[16px] border px-4 pt-3 pb-2.5"
      style="background: var(--surface); border-color: var(--border); box-shadow: var(--shadow)"
    >
      <textarea
        v-model="draft"
        rows="2"
        class="w-full resize-none bg-transparent text-[14px] leading-relaxed outline-none placeholder:text-[var(--muted)]"
        placeholder="今天帮你做些什么？Ctrl+V 粘贴图片或视频，Enter 加入队列"
        @keydown="onKeydown"
        @paste="onPaste"
      />

      <div class="mt-1 flex items-center justify-between">
        <div class="flex items-center gap-1.5">
          <button
            class="flex h-7 w-7 items-center justify-center rounded-md transition-colors hover:bg-[var(--hover)]"
            style="color: var(--muted)"
            title="直接 Ctrl+V 粘贴图片；在资源管理器复制视频后 Ctrl+V 即可"
            @click="emit('hint', '直接按 Ctrl+V 粘贴图片或视频文件')"
          >
            <Plus :size="17" />
          </button>
          <div class="relative">
            <button
              class="flex h-7 items-center gap-1.5 rounded-full px-2.5 text-[12px] font-medium transition-colors hover:opacity-85"
              style="background: var(--hover); color: var(--text)"
              title="切换任务 / 目标 / 问答模式"
              @click="modeOpen = !modeOpen; open = false"
            >
              <component :is="modeIcon(mode)" :size="14" />
              <span>{{ MODES.find((m) => m.id === mode)?.title || '任务' }}</span>
              <ChevronUp :size="12" style="color: var(--muted)" />
            </button>

            <div
              v-if="modeOpen"
              class="absolute bottom-9 left-0 z-30 w-[248px] rounded-[14px] border p-1.5"
              style="background: var(--surface); border-color: var(--border); box-shadow: var(--shadow)"
            >
              <button
                v-for="item in MODES"
                :key="item.id"
                class="flex w-full items-center gap-2 rounded-[10px] px-3 py-2 text-left transition-colors hover:bg-[var(--hover)]"
                @click="emit('selectMode', item.id); modeOpen = false"
              >
                <component
                  :is="modeIcon(item.id)"
                  :size="18"
                  style="color: var(--secondary)"
                />
                <div class="min-w-0 flex-1">
                  <div class="text-[14px] font-semibold" style="color: var(--text)">{{ item.title }}</div>
                  <div class="mt-0.5 text-[12px]" style="color: var(--muted)">{{ item.desc }}</div>
                </div>
                <Check
                  v-if="mode === item.id"
                  :size="15"
                  :stroke-width="2.5"
                  style="color: var(--ok)"
                />
              </button>
            </div>
          </div>

          <button
            v-if="mode === 'task' || mode === 'goal'"
            class="flex h-7 items-center gap-1 rounded-lg px-2 text-[11px] transition-colors hover:opacity-80"
            :style="{ color: fullAccess ? 'var(--danger)' : 'var(--muted)' }"
            :title="fullAccess ? '完全访问已开启：工具调用直接执行，不再逐条询问（点击关闭）' : '点击开启完全访问：工具调用直接执行，不再逐条询问'"
            @click="emit('toggleFullAccess')"
          >
            <ShieldCheck v-if="fullAccess" :size="13" />
            <ShieldAlert v-else :size="13" />
            <span>允许完全访问</span>
          </button>
          <button
            v-if="mode === 'goal' && goalActive"
            class="flex h-7 items-center gap-1 rounded-lg border px-2 text-[11px] hover:bg-[var(--hover)]"
            style="border-color: var(--border); color: var(--danger)"
            title="清除当前目标，停止自动续行"
            @click="emit('clearGoal')"
          >
            <X :size="12" /> 结束目标
          </button>
        </div>

        <div class="flex items-center gap-2">
          <button
            class="flex h-7 w-7 items-center justify-center rounded-full transition-colors hover:bg-[var(--hover)] disabled:opacity-40"
            style="background: var(--hover); color: var(--brand)"
            :disabled="!draft.trim() || enhancing"
            title="增强提示词"
            @click="enhanceDraft"
          >
            <Sparkles :size="14" :class="enhancing ? 'animate-pulse' : ''" />
          </button>
          <button
            v-if="hasQueue || streaming"
            class="flex h-7 items-center gap-1 rounded-lg border px-2 text-[11px] transition-colors hover:bg-[var(--hover)]"
            style="border-color: var(--border); color: var(--brand)"
            title="中断当前生成，立即执行这条消息"
            @click="onInterrupt"
          >
            <Zap :size="12" /> 插话
          </button>
          <div class="relative">
            <button
              class="flex h-7 items-center gap-1.5 rounded-lg px-2.5 text-[12px] transition-colors hover:bg-[var(--hover)]"
              style="color: var(--secondary)"
              @click="open = !open; modeOpen = false"
            >
              <span class="max-w-[170px] truncate">{{ model }}</span>
              <ChevronDown :size="13" />
            </button>
            <div
              v-if="open"
              class="absolute bottom-9 right-0 z-20 max-h-64 min-w-[200px] overflow-y-auto rounded-[10px] border p-1"
              style="background: var(--surface); border-color: var(--border); box-shadow: var(--shadow)"
            >
              <button
                v-for="m in models"
                :key="m"
                class="flex w-full items-center justify-between gap-3 rounded-md px-2.5 py-1.5 text-left text-[12px] transition-colors hover:bg-[var(--hover)]"
                @click="emit('selectModel', m); open = false"
              >
                <span class="truncate">{{ m }}</span>
                <Check v-if="m === model" :size="13" style="color: var(--brand)" />
              </button>
            </div>
          </div>

          <button
            v-if="streaming"
            class="flex h-8 w-8 items-center justify-center rounded-full text-white transition-opacity hover:opacity-85"
            style="background: var(--brand)"
            title="停止生成"
            @click="emit('stop')"
          >
            <Square :size="12" color="var(--bg)" fill="var(--bg)" />
          </button>
          <button
            v-else
            class="flex h-8 w-8 items-center justify-center rounded-full text-white transition-opacity hover:opacity-85"
            style="background: var(--text)"
            title="加入发送队列 (Enter)"
            @click="onSubmit"
          >
            <ArrowUp :size="16" color="var(--bg)" />
          </button>
        </div>
      </div>
    </div>

    <div
      class="mt-2 truncate whitespace-nowrap px-1 text-[11px]"
      style="color: var(--muted)"
      :title="status"
    >{{ status }}</div>
  </div>
</template>
