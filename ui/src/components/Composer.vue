<script setup lang="ts">
import { ref, watch } from 'vue'
import { ArrowUp, Check, ChevronDown, Film, Paperclip, Plus, Square, X, Zap } from '@lucide/vue'
import { api } from '../api'
import type { PasteAttachment } from '../types'

const props = defineProps<{
  model: string
  models: string[]
  streaming: boolean
  hasQueue: boolean
  pending: PasteAttachment[]
  status: string
}>()

const emit = defineEmits<{
  send: [text: string]
  interrupt: [text: string]
  stop: []
  selectModel: [model: string]
  addAttachments: [items: PasteAttachment[]]
  removeAttachment: [index: number]
  hint: [text: string]
}>()

const draft = ref('')
const open = ref(false)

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
          <span class="flex items-center gap-1 text-[12px]" style="color: var(--muted)">
            <Paperclip :size="12" /> 附件
          </span>
        </div>

        <div class="flex items-center gap-2">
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
              @click="open = !open"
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

    <div class="mt-2 flex items-center px-1 text-[11px]" style="color: var(--muted)">
      {{ status }}
    </div>
  </div>
</template>
