<script setup lang="ts">
import { Check, Terminal, X } from '@lucide/vue'
import type { ToolRequestPayload } from '../types'

defineProps<{
  requests: ToolRequestPayload[]
}>()

const emit = defineEmits<{
  approve: [req: ToolRequestPayload, ok: boolean]
}>()

const RISK_LABEL: Record<ToolRequestPayload['risk'], string> = {
  low: '只读',
  medium: '需确认',
  high: '高危',
}
</script>

<template>
  <div v-if="requests.length" class="flex flex-col gap-2">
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
  </div>
</template>
