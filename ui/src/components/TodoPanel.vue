<script setup lang="ts">
import { computed } from 'vue'
import { Check, Circle, ListChecks, Loader2, Trash2 } from '@lucide/vue'
import type { TodoState } from '../types'

const props = defineProps<{
  state: TodoState | null
}>()

const emit = defineEmits<{
  toggle: [id: string]
  clear: []
}>()

const done = computed(() => props.state?.items.filter((i) => i.status === 'completed').length ?? 0)
const total = computed(() => props.state?.items.length ?? 0)
const percent = computed(() => (total.value ? Math.round((done.value / total.value) * 100) : 0))
</script>

<template>
  <div
    v-if="state && state.items.length"
    class="mb-2 rounded-[12px] border p-3"
    style="background: var(--surface); border-color: var(--border)"
  >
    <div class="flex items-center justify-between">
      <div class="flex items-center gap-1.5 text-[12px] font-semibold">
        <ListChecks :size="14" style="color: var(--brand)" />
        <span>任务清单</span>
        <span class="font-normal" style="color: var(--muted)">{{ done }}/{{ total }} · {{ percent }}%</span>
      </div>
      <button
        class="flex h-6 w-6 items-center justify-center rounded hover:bg-[var(--hover)]"
        style="color: var(--muted)"
        title="清空清单"
        @click="emit('clear')"
      >
        <Trash2 :size="12" />
      </button>
    </div>

    <div class="mt-2 h-1 overflow-hidden rounded-full" style="background: var(--hover)">
      <div class="h-full rounded-full transition-all" style="background: var(--brand)" :style="{ width: `${percent}%` }" />
    </div>

    <div v-if="state.plan" class="mt-2 text-[11px] leading-relaxed" style="color: var(--muted)">
      {{ state.plan }}
    </div>

    <div class="mt-2 flex flex-col gap-1">
      <button
        v-for="item in state.items"
        :key="item.id"
        class="flex items-center gap-2 rounded-md px-1.5 py-1 text-left text-[12px] hover:bg-[var(--hover)]"
        @click="emit('toggle', item.id)"
      >
        <Check v-if="item.status === 'completed'" :size="13" style="color: var(--ok)" />
        <Loader2 v-else-if="item.status === 'in_progress'" :size="13" class="animate-spin" style="color: var(--brand)" />
        <Circle v-else :size="12" style="color: var(--muted)" />
        <span
          class="min-w-0 flex-1"
          :style="{
            color: item.status === 'completed' ? 'var(--muted)' : 'var(--text)',
            textDecoration: item.status === 'completed' ? 'line-through' : 'none',
          }"
        >{{ item.text }}</span>
      </button>
    </div>
  </div>
</template>
