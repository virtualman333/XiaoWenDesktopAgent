<script setup lang="ts">
import { Download, X } from '@lucide/vue'

defineProps<{
  version: string
  body?: string
  percent: number
  installing: boolean
}>()

const emit = defineEmits<{
  install: []
  dismiss: []
}>()
</script>

<template>
  <div
    class="fixed bottom-5 right-5 z-40 w-[320px] rounded-[12px] border p-3.5"
    style="background: var(--surface); border-color: var(--border); box-shadow: var(--shadow)"
  >
    <div class="flex items-start justify-between gap-2">
      <div class="min-w-0">
        <div class="text-[13px] font-semibold">发现新版本 v{{ version }}</div>
        <div v-if="body" class="mt-1 line-clamp-2 text-[11px]" style="color: var(--muted)">
          {{ body }}
        </div>
      </div>
      <button
        v-if="!installing"
        class="p-0.5 hover:opacity-70"
        style="color: var(--muted)"
        title="稍后"
        @click="emit('dismiss')"
      >
        <X :size="13" />
      </button>
    </div>

    <div v-if="installing" class="mt-3">
      <div class="mb-1 flex justify-between text-[11px]" style="color: var(--muted)">
        <span>正在下载更新…</span>
        <span>{{ percent }}%</span>
      </div>
      <div class="h-1.5 overflow-hidden rounded-full" style="background: var(--hover)">
        <div
          class="h-full rounded-full transition-all"
          style="background: var(--brand)"
          :style="{ width: `${Math.max(4, percent)}%` }"
        />
      </div>
    </div>

    <div v-else class="mt-3 flex justify-end gap-2">
      <button
        class="h-7 rounded-lg border px-3 text-[12px] hover:bg-[var(--hover)]"
        style="border-color: var(--border)"
        @click="emit('dismiss')"
      >稍后</button>
      <button
        class="flex h-7 items-center gap-1 rounded-lg px-3 text-[12px] font-medium text-white"
        style="background: var(--brand)"
        @click="emit('install')"
      >
        <Download :size="12" /> 立即更新
      </button>
    </div>
  </div>
</template>
