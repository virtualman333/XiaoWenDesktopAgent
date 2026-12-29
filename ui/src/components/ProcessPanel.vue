<script setup lang="ts">
import { computed, ref } from 'vue'
import {
  Brain,
  CheckCircle2,
  ChevronDown,
  ChevronUp,
  Loader2,
  Terminal,
  XCircle,
} from '@lucide/vue'
import type { ChatMessageUi, ProcessStep } from '../types'

const props = defineProps<{
  message: ChatMessageUi
  streaming: boolean
}>()

const expanded = ref(false)
const steps = computed<ProcessStep[]>(() => props.message.process ?? [])
const reasoning = computed(() => (props.message.reasoningText || '').trim())
const headline = computed(() => (props.streaming ? '思考与执行过程' : '执行过程'))
const latest = computed(() => steps.value.at(-1)?.text || '')
</script>

<template>
  <div
    class="mb-2 rounded-[12px] border"
    style="background: var(--surface); border-color: var(--border)"
  >
    <button
      class="flex h-8 w-full items-center justify-between gap-2 px-3 text-[12px]"
      style="color: var(--muted)"
      :title="expanded ? '收起思考过程' : '展开思考过程'"
      @click="expanded = !expanded"
    >
      <span class="flex min-w-0 items-center gap-1.5">
        <Loader2 v-if="streaming" :size="12" class="animate-spin" style="color: var(--brand)" />
        <CheckCircle2 v-else :size="12" style="color: var(--ok)" />
        <span class="shrink-0">{{ headline }}</span>
        <span v-if="steps.length" class="truncate opacity-75">· {{ steps.length }} 步</span>
      </span>
      <ChevronUp v-if="expanded" :size="12" />
      <ChevronDown v-else :size="12" />
    </button>

    <div v-if="!expanded && streaming && latest" class="truncate px-3 pb-2 text-[11px]" style="color: var(--muted)">
      {{ latest }}
    </div>

    <div
      v-if="expanded"
      class="max-h-[300px] overflow-y-auto border-t px-3 py-2.5"
      style="border-color: var(--border)"
    >
      <template v-if="reasoning">
        <div class="mb-1 flex items-center gap-1.5 text-[12px] font-semibold">
          <Brain :size="13" style="color: var(--brand)" />
          <span>深度思考</span>
          <span class="font-normal" style="color: var(--muted)">{{ message.reasoningChars || 0 }} 字</span>
        </div>
        <div
          class="mb-2.5 max-h-[140px] overflow-y-auto whitespace-pre-wrap text-[11px] leading-relaxed"
          style="color: var(--muted)"
        >{{ reasoning }}</div>
      </template>

      <div v-if="steps.length" class="flex flex-col gap-1.5">
        <div v-for="(s, idx) in steps" :key="`${s.ts}-${idx}`" class="text-[12px] leading-relaxed">
          <div class="flex items-start gap-1.5">
            <Terminal v-if="s.kind === 'tool'" :size="12" class="mt-0.5 shrink-0" style="color: var(--brand)" />
            <CheckCircle2 v-else-if="s.kind === 'done'" :size="12" class="mt-0.5 shrink-0" style="color: var(--ok)" />
            <XCircle v-else-if="s.ok === false" :size="12" class="mt-0.5 shrink-0" style="color: var(--danger)" />
            <Loader2 v-else :size="12" class="mt-0.5 shrink-0" style="color: var(--muted)" />
            <span class="min-w-0 flex-1" :style="{ color: s.ok === false ? 'var(--danger)' : 'var(--text)' }">{{ s.text }}</span>
          </div>
          <div v-if="s.detail" class="mt-0.5 pl-[18px] text-[10px] whitespace-pre-wrap" style="color: var(--muted)">
            {{ s.detail }}
          </div>
        </div>
      </div>
      <div v-if="!reasoning && !steps.length" class="text-[11px]" style="color: var(--muted)">
        暂无过程记录
      </div>
    </div>
  </div>
</template>
