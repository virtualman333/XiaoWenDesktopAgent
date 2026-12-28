<script setup lang="ts">
import { Moon, Plus, Settings, Sun, MessageSquare } from '@lucide/vue'
import type { ChatSession } from '../types'

defineProps<{
  sessions: ChatSession[]
  activeId: string
  dark: boolean
  health: string
}>()

const emit = defineEmits<{
  newSession: []
  select: [id: string]
  toggleTheme: []
  openSettings: []
}>()
</script>

<template>
  <aside
    class="flex h-full w-[248px] shrink-0 flex-col border-r"
    style="background: var(--sidebar); border-color: var(--border)"
  >
    <div class="flex items-center justify-between px-4 pt-4 pb-3">
      <div class="flex items-center gap-2">
        <span
          class="flex h-6 w-6 items-center justify-center rounded-[7px] text-[13px] font-semibold text-white"
          style="background: var(--brand)"
        >问</span>
        <span class="text-[15px] font-semibold tracking-tight">小问助手</span>
      </div>
      <button
        class="flex h-7 w-7 items-center justify-center rounded-md transition-colors hover:bg-[var(--hover)]"
        style="color: var(--muted)"
        :title="dark ? '切换浅色主题' : '切换深色主题'"
        @click="emit('toggleTheme')"
      >
        <Sun v-if="dark" :size="15" />
        <Moon v-else :size="15" />
      </button>
    </div>

    <div class="px-3 pb-3">
      <button
        class="flex h-[36px] w-full items-center gap-2 rounded-[10px] border px-3 text-[13px] font-medium transition-colors hover:bg-[var(--hover)]"
        style="background: var(--surface); border-color: var(--border)"
        @click="emit('newSession')"
      >
        <Plus :size="15" />
        <span>新建对话</span>
      </button>
    </div>

    <div class="flex items-center gap-2 px-5 pb-2 pt-2">
      <MessageSquare :size="13" style="color: var(--muted)" />
      <span class="text-[12px]" style="color: var(--muted)">会话</span>
    </div>

    <div class="flex-1 overflow-y-auto px-2 pb-3">
      <button
        v-for="s in sessions"
        :key="s.id"
        class="relative mb-0.5 flex h-[34px] w-full items-center rounded-[8px] px-3 text-left text-[13px] transition-colors"
        :style="{
          background: s.id === activeId ? 'var(--hover)' : 'transparent',
          color: s.id === activeId ? 'var(--text)' : 'var(--secondary)',
        }"
        @click="emit('select', s.id)"
      >
        <span
          v-if="s.id === activeId"
          class="absolute left-0 top-2 h-[18px] w-[2.5px] rounded-full"
          style="background: var(--brand)"
        />
        <span class="truncate">{{ s.title }}</span>
      </button>
    </div>

    <div
      v-if="health"
      class="mx-3 mb-2 rounded-lg px-2.5 py-2 text-[11px] leading-relaxed"
      style="color: var(--danger); background: color-mix(in srgb, var(--danger) 8%, transparent)"
    >
      {{ health }}
    </div>

    <div class="flex items-center justify-between px-4 pb-3 pt-2">
      <span class="text-[11px]" style="color: var(--muted)">v2.0.0 · Rust</span>
      <div class="flex items-center gap-2">
        <button
          class="flex h-6 w-6 items-center justify-center rounded-md transition-colors hover:bg-[var(--hover)]"
          style="color: var(--muted)"
          title="设置"
          @click="emit('openSettings')"
        >
          <Settings :size="14" />
        </button>
        <span
          class="h-[6px] w-[6px] rounded-full"
          style="background: var(--ok)"
          title="就绪"
        />
      </div>
    </div>
  </aside>
</template>
