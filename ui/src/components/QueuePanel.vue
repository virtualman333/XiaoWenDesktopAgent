<script setup lang="ts">
import { ref } from 'vue'
import {
  ArrowDown,
  ArrowUp,
  ChevronDown,
  ChevronUp,
  ListOrdered,
  Loader2,
  Trash2,
  X,
  Zap,
} from '@lucide/vue'
import type { QueuedTask } from '../types'

const props = defineProps<{
  queue: QueuedTask[]
  activeTask: QueuedTask | null
}>()

const emit = defineEmits<{
  remove: [id: string]
  move: [id: string, delta: number]
  promoteInterrupt: [id: string]
  clear: []
}>()

const collapsed = ref(false)
</script>

<template>
  <div
    v-if="queue.length || activeTask"
    class="mb-2 rounded-[11px] border text-[12px]"
    style="background: var(--sidebar); border-color: var(--border)"
  >
    <div class="flex h-[32px] items-center justify-between px-3">
      <button
        class="flex items-center gap-1.5 font-medium"
        @click="collapsed = !collapsed"
      >
        <ListOrdered :size="13" style="color: var(--brand)" />
        <span>发送队列</span>
        <span style="color: var(--muted)">({{ queue.length + (activeTask ? 1 : 0) }})</span>
        <ChevronUp v-if="collapsed" :size="12" style="color: var(--muted)" />
        <ChevronDown v-else :size="12" style="color: var(--muted)" />
      </button>
      <button
        v-if="queue.length"
        class="flex items-center gap-1 hover:text-[var(--danger)]"
        style="color: var(--muted)"
        title="清空待发送队列"
        @click="emit('clear')"
      >
        <Trash2 :size="11" /> 清空
      </button>
    </div>

    <div v-if="!collapsed" class="max-h-[176px] overflow-y-auto px-2 pb-2">
      <div
        v-if="activeTask"
        class="mb-1 flex h-[30px] items-center gap-2 rounded-[7px] px-2"
        style="background: color-mix(in srgb, var(--brand) 9%, transparent)"
      >
        <Loader2 :size="12" class="animate-spin" style="color: var(--brand)" />
        <span class="shrink-0 text-[10px]" style="color: var(--muted)">
          {{ activeTask.mode === 'qa' ? '问答' : '任务' }}
        </span>
        <span class="min-w-0 flex-1 truncate">{{ activeTask.text }}</span>
        <span
          v-if="activeTask.interrupt"
          class="shrink-0 rounded px-1.5 py-0.5 text-[10px] font-medium text-white"
          style="background: var(--brand)"
        >插话</span>
        <span class="shrink-0 text-[10px]" style="color: var(--brand)">生成中</span>
      </div>

      <div
        v-for="(t, i) in queue"
        :key="t.id"
        class="group mb-0.5 flex h-[30px] items-center gap-2 rounded-[7px] px-2 hover:bg-[var(--hover)]"
      >
        <span class="w-4 shrink-0 text-center text-[11px]" style="color: var(--muted)">{{ i + 1 }}</span>
        <span
          v-if="t.interrupt"
          class="shrink-0 rounded px-1 py-0.5 text-[10px] font-medium text-white"
          style="background: var(--brand)"
        >插话</span>
        <span class="shrink-0 text-[10px]" style="color: var(--muted)">
          {{ t.mode === 'qa' ? '问答' : '任务' }}
        </span>
        <span class="min-w-0 flex-1 truncate">{{ t.text }}</span>
        <button
          class="hidden shrink-0 p-0.5 hover:text-[var(--brand)] group-hover:block"
          style="color: var(--muted)"
          title="作为插话立即执行（中断当前生成）"
          @click="emit('promoteInterrupt', t.id)"
        >
          <Zap :size="12" />
        </button>
        <button
          class="hidden shrink-0 p-0.5 hover:text-[var(--text)] group-hover:block disabled:opacity-30"
          style="color: var(--muted)"
          title="上移"
          :disabled="i === 0"
          @click="emit('move', t.id, -1)"
        >
          <ArrowUp :size="12" />
        </button>
        <button
          class="hidden shrink-0 p-0.5 hover:text-[var(--text)] group-hover:block disabled:opacity-30"
          style="color: var(--muted)"
          title="下移"
          :disabled="i === queue.length - 1"
          @click="emit('move', t.id, 1)"
        >
          <ArrowDown :size="12" />
        </button>
        <button
          class="hidden shrink-0 p-0.5 hover:text-[var(--danger)] group-hover:block"
          style="color: var(--muted)"
          title="删除"
          @click="emit('remove', t.id)"
        >
          <X :size="12" />
        </button>
      </div>
    </div>
  </div>
</template>
