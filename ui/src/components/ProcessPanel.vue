<script setup lang="ts">
import { computed, ref, watch } from 'vue'
import {
  Brain,
  Camera,
  ChevronDown,
  ChevronUp,
  CircleCheck,
  CircleX,
  FileText,
  FolderOpen,
  Info,
  ListTodo,
  LoaderCircle,
  MonitorCog,
  Pencil,
  Search,
  Terminal,
} from '@lucide/vue'
import type { ChatMessageUi, ProcessStep, StepAction } from '../types'

const props = defineProps<{
  message: ChatMessageUi
  streaming: boolean
}>()

const expanded = ref(true)
const reasoningOpen = ref(true)
const openDetails = ref<Record<string, boolean>>({})

const steps = computed<ProcessStep[]>(() => props.message.process ?? [])
const reasoning = computed(() => (props.message.reasoningText || '').trim())
const headline = computed(() => (props.streaming ? '思考与执行过程' : '执行过程'))
const latest = computed(() => steps.value.at(-1)?.text || '')
const failedCount = computed(() => steps.value.filter((s) => s.ok === false).length)

watch(
  () => steps.value.length,
  () => {
    if (props.streaming) expanded.value = true
  },
)

const ACTION_ICONS: Record<StepAction, typeof Terminal> = {
  read: FileText,
  write: FileText,
  edit: Pencil,
  list: FolderOpen,
  search: Search,
  run: Terminal,
  screenshot: Camera,
  system: MonitorCog,
  todo: ListTodo,
  status: Info,
  done: CircleCheck,
}

function stepIcon(s: ProcessStep) {
  if (s.kind === 'thinking') return Brain
  if (s.kind === 'done') return CircleCheck
  if (s.ok === false) return CircleX
  if (s.action && ACTION_ICONS[s.action]) return ACTION_ICONS[s.action]
  if (s.kind === 'status') return Info
  return Terminal
}

function iconColor(s: ProcessStep): string {
  if (s.ok === false) return 'var(--danger)'
  if (s.kind === 'done') return 'var(--ok)'
  if (s.action === 'edit' || s.action === 'write') return 'var(--brand)'
  return 'var(--step-icon)'
}

function stepLabel(s: ProcessStep): string {
  return s.label || (s.kind === 'done' ? '完成' : s.text) || '执行工具'
}

function stepKey(s: ProcessStep, idx: number): string {
  return s.callId ?? `${s.ts}-${idx}`
}

function toggleDetail(key: string) {
  openDetails.value[key] = !openDetails.value[key]
}
</script>

<template>
  <div class="mb-3">
    <button
      class="flex w-full items-center justify-between gap-2 py-1 text-left text-[12px]"
      style="color: var(--muted)"
      :title="expanded ? '收起过程' : '展开过程'"
      @click="expanded = !expanded"
    >
      <span class="flex min-w-0 items-center gap-1.5">
        <Loader2 v-if="streaming" :size="13" class="animate-spin" style="color: var(--brand)" />
        <CircleCheck v-else :size="13" style="color: var(--ok)" />
        <span class="shrink-0 font-medium">{{ headline }}</span>
        <span v-if="steps.length" class="opacity-75">· {{ steps.length }} 步</span>
        <span
          v-if="failedCount"
          class="rounded px-1.5 py-0.5 text-[10px] font-medium"
          style="color: var(--danger); background: color-mix(in srgb, var(--danger) 10%, transparent)"
        >
          {{ failedCount }} 项失败
        </span>
      </span>
      <ChevronUp v-if="expanded" :size="13" />
      <ChevronDown v-else :size="13" />
    </button>

    <div v-if="!expanded && streaming && latest" class="truncate pb-1 text-[11px]" style="color: var(--muted)">
      {{ latest }}
    </div>

    <div v-if="expanded" class="pt-1">
      <template v-if="reasoning">
        <button
          class="mb-1 flex items-center gap-1.5 text-[12px] font-semibold"
          style="color: var(--text)"
          @click="reasoningOpen = !reasoningOpen"
        >
          <Brain :size="14" style="color: var(--brand)" />
          <span>深度思考</span>
          <span class="font-normal" style="color: var(--muted)">{{ message.reasoningChars || 0 }} 字</span>
          <ChevronUp v-if="reasoningOpen" :size="12" style="color: var(--muted)" />
          <ChevronDown v-else :size="12" style="color: var(--muted)" />
        </button>
        <div
          v-if="reasoningOpen"
          class="mb-3 ml-[6px] border-l pl-3 text-[12px] leading-[1.75] whitespace-pre-wrap"
          style="border-color: var(--step-line); color: var(--secondary)"
        >{{ reasoning }}</div>
      </template>

      <div v-if="steps.length" class="relative flex flex-col">
        <div
          class="pointer-events-none absolute top-2 bottom-2 left-[7px] w-px"
          style="background: var(--step-line)"
        />
        <div
          v-for="(s, idx) in steps"
          :key="stepKey(s, idx)"
          class="relative flex items-start gap-2.5 py-1"
          :style="{ fontSize: 'var(--step-font-size)', lineHeight: '1.6' }"
        >
          <span
            class="relative z-10 mt-[3px] flex h-[15px] w-[15px] shrink-0 items-center justify-center rounded-full"
            :style="{ background: 'var(--bg)', color: iconColor(s) }"
          >
            <component :is="stepIcon(s)" :size="13" />
          </span>
          <div class="min-w-0 flex-1">
            <div class="flex flex-wrap items-baseline gap-x-1.5 gap-y-0.5">
              <span class="font-medium" :style="{ color: s.ok === false ? 'var(--danger)' : 'var(--text)' }">
                {{ stepLabel(s) }}
              </span>
              <span
                v-if="s.target || s.summary"
                class="min-w-0 max-w-full break-all font-mono text-[11.5px]"
                style="color: var(--link)"
                :title="s.summary || s.target"
              >{{ s.target || s.summary }}</span>
              <span
                v-if="s.added !== undefined && s.added > 0"
                class="font-mono text-[11px] font-semibold"
                style="color: var(--diff-add)"
              >+{{ s.added }}</span>
              <span
                v-if="s.removed !== undefined && s.removed > 0"
                class="font-mono text-[11px] font-semibold"
                style="color: var(--diff-del)"
              >-{{ s.removed }}</span>
              <span
                v-if="s.ok === false"
                class="rounded px-1.5 py-0.5 text-[10px] font-medium"
                style="color: var(--danger); background: color-mix(in srgb, var(--danger) 10%, transparent)"
              >失败</span>
              <LoaderCircle
                v-if="s.ok === undefined && s.kind === 'tool'"
                :size="11"
                class="animate-spin"
                style="color: var(--muted)"
              />
            </div>
            <template v-if="s.detail">
              <button
                class="mt-0.5 text-[11px]"
                style="color: var(--muted)"
                @click="toggleDetail(stepKey(s, idx))"
              >
                {{ openDetails[stepKey(s, idx)] ? '收起详情' : '查看详情' }}
              </button>
              <div
                v-if="openDetails[stepKey(s, idx)]"
                class="mt-1 max-h-[240px] overflow-y-auto rounded-[6px] px-2.5 py-2 text-[11px] leading-relaxed whitespace-pre-wrap"
                :style="{
                  background: 'var(--code-bg)',
                  color: s.ok === false ? 'var(--danger)' : 'var(--secondary)',
                }"
              >{{ s.detail }}</div>
            </template>
          </div>
        </div>
      </div>

      <div v-if="!reasoning && !steps.length" class="text-[11px]" style="color: var(--muted)">
        暂无过程记录
      </div>
    </div>
  </div>
</template>
