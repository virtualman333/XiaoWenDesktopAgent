<script setup lang="ts">
import { ref } from 'vue'
import { Check, ChevronDown, ChevronUp, Terminal, X } from '@lucide/vue'
import type { ToolRequestPayload, ToolResultPayload } from '../types'

const props = defineProps<{
  requests: ToolRequestPayload[]
  results: ToolResultPayload[]
}>()

const emit = defineEmits<{
  approve: [req: ToolRequestPayload, ok: boolean]
}>()

const showLog = ref(false)

const RISK_LABEL: Record<ToolRequestPayload['risk'], string> = {
  low: '只读',
  medium: '需确认',
  high: '高危',
}
</script>

<template>
  <div v-if="requests.length || results.length" class="flex flex-col gap-2">
    <div
      v-for="req in requests"
      :key="`${req.taskId}:${req.callId}`"
      class="rounded-[12px] border p-3"
      style="background: var(--surface); border-color: var(--border); box-shadow: var(--shadow)"
    >
      <div class="flex items-center gap-2">
        <Terminal :size="14" style="color: var(--brand)" />
        <span class="text-[13px] font-semibold">{{ req.name }}</span>
        <span
          class="rounded px-1.5 py-0.5 text-[10px] font-medium"
          :style="{
            color: req.risk === 'high' ? 'var(--danger)' : 'var(--muted)',
            background: req.risk === 'high'
              ? 'color-mix(in srgb, var(--danger) 10%, transparent)'
              : 'var(--hover)',
          }"
        >{{ RISK_LABEL[req.risk] }}</span>
      </div>
      <div
        v-if="req.summary"
        class="mt-2 max-h-[72px] overflow-auto rounded-lg px-2.5 py-1.5 font-mono text-[11px] whitespace-pre-wrap"
        style="background: var(--code-bg); color: var(--text)"
      >{{ req.summary }}</div>
      <div class="mt-2.5 flex justify-end gap-2">
        <button
          class="flex h-7 items-center gap-1 rounded-lg border px-3 text-[12px] hover:bg-[var(--hover)]"
          style="border-color: var(--border)"
          @click="emit('approve', req, false)"
        >
          <X :size="12" /> 拒绝
        </button>
        <button
          class="flex h-7 items-center gap-1 rounded-lg px-3 text-[12px] font-medium text-white"
          :style="{ background: req.risk === 'high' ? 'var(--danger)' : 'var(--brand)' }"
          @click="emit('approve', req, true)"
        >
          <Check :size="12" /> 允许执行
        </button>
      </div>
    </div>

    <div v-if="results.length" class="rounded-[10px] border" style="border-color: var(--border)">
      <button
        class="flex h-8 w-full items-center justify-between px-3 text-[11px]"
        style="color: var(--muted)"
        @click="showLog = !showLog"
      >
        <span>工具执行记录（{{ results.length }}）</span>
        <ChevronUp v-if="showLog" :size="12" />
        <ChevronDown v-else :size="12" />
      </button>
      <div v-if="showLog" class="max-h-[180px] overflow-y-auto border-t px-3 py-2" style="border-color: var(--border)">
        <div v-for="(r, i) in results" :key="i" class="mb-2 text-[11px]">
          <div class="flex items-center gap-1.5 font-medium">
            <span :style="{ color: r.ok ? 'var(--ok)' : 'var(--danger)' }">
              {{ r.ok ? '✓' : '✕' }}
            </span>
            <span>{{ r.name }}</span>
          </div>
          <pre class="mt-1 max-h-[80px] overflow-auto whitespace-pre-wrap font-mono text-[10px]" style="color: var(--muted)">{{ r.output }}</pre>
        </div>
      </div>
    </div>
  </div>
</template>
