<script setup lang="ts">
import { ref } from 'vue'
import {
  Check,
  ChevronDown,
  Download,
  Folder,
  MessageSquare,
  Moon,
  Pencil,
  Plus,
  Settings,
  Sun,
  Trash2,
  X,
} from '@lucide/vue'
import type { ChatSession, Workspace } from '../types'

const props = defineProps<{
  workspaces: Workspace[]
  activeWorkspaceId: string
  sessions: ChatSession[]
  activeId: string
  dark: boolean
  health: string
}>()

const emit = defineEmits<{
  switchWorkspace: [id: string]
  createWorkspace: [name: string]
  renameWorkspace: [id: string, name: string]
  deleteWorkspace: [id: string]
  newSession: []
  select: [id: string]
  removeSession: [id: string]
  toggleTheme: []
  openSettings: []
  checkUpdate: []
}>()

const open = ref(false)
const editing = ref<{ id?: string; value: string } | null>(null)

function startCreate() {
  editing.value = { value: '' }
}

function startRename(ws: Workspace) {
  editing.value = { id: ws.id, value: ws.name }
}

function commitEdit() {
  const e = editing.value
  if (!e) return
  if (e.id) emit('renameWorkspace', e.id, e.value)
  else emit('createWorkspace', e.value)
  editing.value = null
  open.value = false
}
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

    <!-- 工作空间切换器 -->
    <div class="relative px-3 pb-2">
      <button
        class="flex h-[34px] w-full items-center gap-2 rounded-[9px] border px-2.5 text-[12px] transition-colors hover:bg-[var(--hover)]"
        style="background: var(--surface); border-color: var(--border)"
        @click="open = !open; editing = null"
      >
        <Folder :size="14" style="color: var(--brand)" />
        <span class="min-w-0 flex-1 truncate text-left font-medium">
          {{ workspaces.find((w) => w.id === activeWorkspaceId)?.name || '默认空间' }}
        </span>
        <ChevronDown :size="13" style="color: var(--muted)" />
      </button>

      <div
        v-if="open"
        class="absolute left-3 right-3 top-[40px] z-30 rounded-[10px] border p-1"
        style="background: var(--surface); border-color: var(--border); box-shadow: var(--shadow)"
      >
        <div
          v-for="ws in workspaces"
          :key="ws.id"
          class="group flex h-[30px] items-center gap-1.5 rounded-md px-1.5 text-[12px] hover:bg-[var(--hover)]"
        >
          <template v-if="editing?.id === ws.id">
            <input
              v-model="editing.value"
              class="min-w-0 flex-1 rounded border px-1.5 py-0.5 text-[12px] outline-none"
              style="background: var(--bg); border-color: var(--brand)"
              autofocus
              @keydown.enter.prevent="commitEdit"
              @keydown.esc.prevent="editing = null"
            />
            <button class="p-0.5" style="color: var(--brand)" @click="commitEdit">
              <Check :size="12" />
            </button>
          </template>
          <template v-else>
            <button
              class="flex min-w-0 flex-1 items-center gap-1.5 text-left"
              @click="emit('switchWorkspace', ws.id); open = false"
            >
              <Check v-if="ws.id === activeWorkspaceId" :size="12" style="color: var(--brand)" />
              <span v-else class="w-[12px]" />
              <span class="truncate">{{ ws.name }}</span>
            </button>
            <button
              class="hidden p-0.5 hover:text-[var(--brand)] group-hover:block"
              style="color: var(--muted)"
              title="重命名"
              @click="startRename(ws)"
            >
              <Pencil :size="11" />
            </button>
            <button
              v-if="workspaces.length > 1"
              class="hidden p-0.5 hover:text-[var(--danger)] group-hover:block"
              style="color: var(--muted)"
              title="删除工作空间"
              @click="emit('deleteWorkspace', ws.id); open = false"
            >
              <Trash2 :size="11" />
            </button>
          </template>
        </div>

        <div v-if="editing && !editing.id" class="flex items-center gap-1 px-1.5 py-1">
          <input
            v-model="editing.value"
            placeholder="空间名称"
            class="min-w-0 flex-1 rounded border px-1.5 py-0.5 text-[12px] outline-none"
            style="background: var(--bg); border-color: var(--brand)"
            autofocus
            @keydown.enter.prevent="commitEdit"
            @keydown.esc.prevent="editing = null"
          />
          <button class="p-0.5" style="color: var(--brand)" @click="commitEdit">
            <Check :size="12" />
          </button>
          <button class="p-0.5" style="color: var(--muted)" @click="editing = null">
            <X :size="12" />
          </button>
        </div>
        <button
          v-else
          class="mt-1 flex h-[28px] w-full items-center gap-1.5 rounded-md px-2 text-[12px] hover:bg-[var(--hover)]"
          style="color: var(--secondary)"
          @click="startCreate"
        >
          <Plus :size="12" /> 新建工作空间
        </button>
      </div>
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
      <div
        v-for="s in sessions"
        :key="s.id"
        class="group relative mb-0.5 flex h-[34px] items-center rounded-[8px] px-3 text-[13px] transition-colors"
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
        <span class="min-w-0 flex-1 truncate cursor-pointer">{{ s.title }}</span>
        <button
          class="hidden p-0.5 hover:text-[var(--danger)] group-hover:block"
          style="color: var(--muted)"
          title="删除会话"
          @click.stop="emit('removeSession', s.id)"
        >
          <X :size="12" />
        </button>
      </div>
    </div>

    <div
      v-if="health"
      class="mx-3 mb-2 rounded-lg px-2.5 py-2 text-[11px] leading-relaxed"
      style="color: var(--danger); background: color-mix(in srgb, var(--danger) 8%, transparent)"
    >
      {{ health }}
    </div>

    <div class="flex items-center justify-between px-4 pb-3 pt-2">
      <span class="text-[11px]" style="color: var(--muted)">v2.4.0 · Rust</span>
      <div class="flex items-center gap-2">
        <button
          class="flex h-6 w-6 items-center justify-center rounded-md transition-colors hover:bg-[var(--hover)]"
          style="color: var(--muted)"
          title="检查更新"
          @click="emit('checkUpdate')"
        >
          <Download :size="14" />
        </button>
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
