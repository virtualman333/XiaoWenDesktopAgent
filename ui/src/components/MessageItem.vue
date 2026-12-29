<script setup lang="ts">
import { computed } from 'vue'
import MarkdownIt from 'markdown-it'
import { Film, Loader2, Play, ThumbsDown, ThumbsUp } from '@lucide/vue'
import type { ChatMessageUi } from '../types'
import ProcessPanel from './ProcessPanel.vue'

const props = defineProps<{
  message: ChatMessageUi
  streaming: boolean
  queued?: boolean
  planMode?: boolean
}>()

const emit = defineEmits<{
  openLink: [url: string]
  feedback: [message: ChatMessageUi, positive: boolean]
  executePlan: [text: string]
}>()

const md = new MarkdownIt({ html: false, linkify: true, breaks: true })
const rendered = computed(() => md.render(props.message.text || ''))

function onMdClick(e: MouseEvent) {
  const a = (e.target as HTMLElement).closest('a')
  const url = a?.getAttribute('href')
  if (url && /^https?:\/\//i.test(url)) {
    e.preventDefault()
    emit('openLink', url)
  }
}
</script>

<template>
  <div v-if="message.role === 'assistant'" class="w-full">
    <div class="mb-2.5 flex items-center gap-2.5">
      <img
        src="../assets/logo.png"
        alt="小问"
        class="h-[26px] w-[26px] rounded-full object-contain"
      />
      <span class="text-[13px] font-semibold">小问</span>
      <span v-if="message.elapsedMs" class="text-[11px]" style="color: var(--muted)">
        已处理 {{ Math.max(1, Math.round(message.elapsedMs / 1000)) }} s
      </span>
      <span v-else-if="message.interrupted" class="text-[11px]" style="color: var(--muted)">
        已中断
      </span>
      <span
        v-else-if="streaming"
        class="flex items-center gap-1 text-[11px]"
        style="color: var(--muted)"
      >
        <Loader2 :size="11" class="animate-spin" />
        {{ message.reasoningChars ? `思考中（${message.reasoningChars} 字）` : '思考中…' }}
      </span>
      <span v-else-if="queued" class="text-[11px]" style="color: var(--muted)">排队中…</span>
      <span v-if="!streaming && !queued && message.text && !message.error" class="ml-1 flex items-center gap-0.5">
        <button
          class="flex h-5 w-5 items-center justify-center rounded hover:bg-[var(--hover)]"
          style="color: var(--muted)"
          title="有帮助（沉淀为正向反馈）"
          @click="emit('feedback', message, true)"
        ><ThumbsUp :size="11" /></button>
        <button
          class="flex h-5 w-5 items-center justify-center rounded hover:bg-[var(--hover)]"
          style="color: var(--muted)"
          title="没帮助（沉淀风格约定，避免类似回复）"
          @click="emit('feedback', message, false)"
        ><ThumbsDown :size="11" /></button>
      </span>
    </div>

    <ProcessPanel
      v-if="message.process?.length || message.reasoningText"
      :message="message"
      :streaming="streaming"
    />
    <div
      v-if="!message.text && streaming"
      class="text-[13px]"
      style="color: var(--muted)"
    >
      等待模型响应…
    </div>
    <div
      v-else-if="!message.text && queued"
      class="text-[13px]"
      style="color: var(--muted)"
    >
      排队中…
    </div>
    <div
      v-else-if="message.error"
      class="rounded-lg px-3 py-2 text-[13px]"
      style="color: var(--danger); background: color-mix(in srgb, var(--danger) 8%, transparent)"
    >
      {{ message.text }}
    </div>
    <div v-else class="md" v-html="rendered" @click="onMdClick" />
    <div v-if="planMode && message.text && !message.error && !streaming" class="mt-3">
      <button
        class="flex h-7 items-center gap-1.5 rounded-lg px-3 text-[12px] font-medium text-white"
        style="background: var(--brand)"
        @click="emit('executePlan', message.text)"
      >
        <Play :size="12" /> 按计划执行
      </button>
    </div>
  </div>

  <div
    v-else
    class="rounded-[12px] border px-4 py-3 leading-relaxed"
    :style="{ background: 'var(--user-bg)', borderColor: 'var(--border)', fontSize: 'var(--chat-font-size)' }"
  >
    <div class="whitespace-pre-wrap">{{ message.text }}</div>
    <div v-if="message.attachments.length" class="mt-3 flex flex-wrap gap-2">
      <template v-for="(a, idx) in message.attachments" :key="idx">
        <img
          v-if="a.kind === 'image' && a.dataUrl"
          :src="a.dataUrl"
          :alt="a.name"
          class="max-h-[150px] max-w-[260px] rounded-[8px] object-contain"
        />
        <div
          v-else
          class="flex items-center gap-2 rounded-[8px] border px-3 py-2 text-[12px]"
          style="background: var(--code-bg); border-color: var(--border)"
        >
          <Film :size="14" style="color: var(--brand)" />
          <span>{{ a.name }}</span>
        </div>
      </template>
    </div>
  </div>
</template>
