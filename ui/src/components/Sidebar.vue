<script setup lang="ts">
import { computed, ref } from 'vue'
import { api } from '../api'
import {
  Check,
  ChevronDown,
  Download,
  Folder,
  Loader2,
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
  runningSessions: string[]
  dark: boolean
  health: string
}>()

const emit = defineEmits<{
  switchWorkspace: [id: string]
  createWorkspace: [payload: { name: string; dir: string }]
  renameWorkspace: [id: string, name: string]
  deleteWorkspace: [id: string]
  setWorkspaceDir: [dir: string]
  updateWorkspaceDir: [id: string, dir: string]
  newSession: []
  select: [id: string]
  renameSession: [id: string, title: string]
  removeSession: [id: string]
  toggleTheme: []
  openSettings: []
  checkUpdate: []
}>()

const open = ref(false)
const editing = ref<{ id?: string; value: string; dir: string } | null>(null)
const dirInput = ref<HTMLInputElement | null>(null)
const activeWorkspace = computed(() => props.workspaces.find((w) => w.id === props.activeWorkspaceId))

function startCreate() {
  editing.value = { value: '', dir: '' }
}

function startRename(ws: Workspace) {
  editing.value = { id: ws.id, value: ws.name, dir: ws.dirs[0] || '' }
}

async function chooseDir() {
  if (!editing.value) return
  const picked = await api.pickDirectory().catch(() => null)
  if (picked) editing.value.dir = picked
}

function commitEdit() {
  const e = editing.value
  if (!e) return
  const dir = e.dir.trim()
  if (e.id) {
    emit('renameWorkspace', e.id, e.value)
    const current = props.workspaces.find((w) => w.id === e.id)?.dirs[0] || ''
    if (dir && dir !== current) emit('updateWorkspaceDir', e.id, dir)
  } else {
    emit('createWorkspace', { name: e.value, dir })
  }
  editing.value = null
  open.value = false
}

const editingDir = ref(false)
const dirDraft = ref('')
const editingSession = ref<{ id: string; value: string } | null>(null)

function startDirEdit() {
  dirDraft.value = activeWorkspace.value?.dirs[0] || ''
  editingDir.value = true
}

function commitDirEdit() {
  if (!editingDir.value) return
  editingDir.value = false
  const d = dirDraft.value.trim()
  if (d && d !== activeWorkspace.value?.dirs[0]) emit('setWorkspaceDir', d)
}

async function chooseDirForActive() {
  const picked = await api.pickDirectory().catch(() => null)
  if (picked) {
    dirDraft.value = picked
    commitDirEdit()
  }
}

function startSessionRename(s: ChatSession) {
  editingSession.value = { id: s.id, value: s.title }
}

function commitSessionRename() {
  const e = editingSession.value
  if (!e) return
  editingSession.value = null
  const title = e.value.trim()
  if (title) emit('renameSession', e.id, title)
}
</script>

<template>
  <aside
    class="flex h-full w-[248px] shrink-0 flex-col border-r"
    style="background: var(--sidebar); border-color: var(--border)"
  >
    <div class="flex items-center justify-between px-4 pt-4 pb-3">
      <div class="flex items-center gap-2">
        <img
          src="../assets/logo.png"
          alt="小问助手"
          class="h-6 w-6 rounded-[7px] object-contain"
        />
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
              placeholder="空间名称"
              class="min-w-0 flex-1 rounded border px-1.5 py-0.5 text-[12px] outline-none"
              style="background: var(--bg); border-color: var(--brand)"
              autofocus
              @keydown.enter.prevent="commitEdit"
              @keydown.esc.prevent="editing = null"
            />
            <input
              v-model="editing.dir"
              placeholder="工作目录（可选）"
              class="min-w-0 flex-[1.4] rounded border px-1.5 py-0.5 text-[11px] outline-none"
              style="background: var(--bg); border-color: var(--border)"
              @keydown.enter.prevent="commitEdit"
              @keydown.esc.prevent="editing = null"
            />
            <button
              class="shrink-0 p-0.5 hover:text-[var(--brand)]"
              style="color: var(--brand)"
              title="选择工作目录"
              @click="chooseDir"
            >
              <Folder :size="12" />
            </button>
            <button class="shrink-0 p-0.5" style="color: var(--brand)" title="保存" @click="commitEdit">
              <Check :size="12" />
            </button>
            <button class="shrink-0 p-0.5" style="color: var(--muted)" title="取消" @click="editing = null">
              <X :size="12" />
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

        <div
          v-if="editing && !editing.id"
          class="rounded-lg border p-2"
          style="background: var(--bg); border-color: var(--border)"
        >
          <input
            v-model="editing.value"
            placeholder="空间名称"
            class="w-full rounded border px-1.5 py-1 text-[12px] outline-none"
            style="background: var(--surface); border-color: var(--brand)"
            autofocus
            @keydown.enter.prevent="dirInput?.focus()"
            @keydown.esc.prevent="editing = null"
          />
          <div class="mt-1.5 flex items-center gap-1">
            <input
              ref="dirInput"
              v-model="editing.dir"
              placeholder="工作目录（可选）"
              class="min-w-0 flex-1 rounded border px-1.5 py-1 text-[11px] outline-none"
              style="background: var(--surface); border-color: var(--border)"
              @keydown.enter.prevent="commitEdit"
              @keydown.esc.prevent="editing = null"
            />
            <button
              class="flex h-[26px] w-[26px] shrink-0 items-center justify-center rounded border hover:bg-[var(--hover)]"
              style="border-color: var(--border); color: var(--brand)"
              title="选择工作目录"
              @click="chooseDir"
            >
              <Folder :size="12" />
            </button>
          </div>
          <div class="mt-1 text-[10px]" style="color: var(--muted)">
            留空将在用户目录下按时间戳自动创建工作目录
          </div>
          <div class="mt-1.5 flex justify-end gap-1.5">
            <button
              class="flex h-6 items-center gap-1 rounded px-2 text-[11px] hover:bg-[var(--hover)]"
              style="color: var(--muted)"
              @click="editing = null"
            >
              <X :size="11" /> 取消
            </button>
            <button
              class="flex h-6 items-center gap-1 rounded px-2 text-[11px] font-medium text-white"
              style="background: var(--brand)"
              @click="commitEdit"
            >
              <Check :size="11" /> 创建
            </button>
          </div>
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

    <div
      v-if="!editingDir"
      class="mx-3 mb-2 flex cursor-pointer items-center gap-1.5 rounded-md px-1 py-1 text-[11px] hover:bg-[var(--hover)]"
      style="color: var(--muted)"
      title="点击设置工作目录"
      @click="startDirEdit"
    >
      <Folder :size="11" class="shrink-0" />
      <span v-if="activeWorkspace?.dirs.length" class="min-w-0 flex-1 truncate" :title="activeWorkspace?.dirs.join('；')">
        这个空间的工作目录：{{ activeWorkspace?.dirs[0] }}<template v-if="(activeWorkspace?.dirs.length ?? 0) > 1"> 等 {{ activeWorkspace?.dirs.length }} 个</template>
      </span>
      <span v-else class="min-w-0 flex-1 truncate">这个空间的工作目录：未设置（点击选择）</span>
      <Pencil :size="10" class="shrink-0 opacity-60" />
    </div>
    <div
      v-else-if="editingDir"
      class="mx-3 mb-2 rounded-md border p-1.5"
      style="border-color: var(--brand); background: var(--surface)"
    >
      <div class="flex items-center gap-1">
        <input
          v-model="dirDraft"
          placeholder="工作目录"
          class="min-w-0 flex-1 rounded border px-1.5 py-0.5 text-[11px] outline-none"
          style="background: var(--bg); border-color: var(--border); color: var(--text)"
          autofocus
          @keydown.enter.prevent="commitDirEdit"
          @keydown.esc.prevent="editingDir = false"
        />
        <button class="p-0.5" style="color: var(--brand)" title="选择目录" @click="chooseDirForActive">
          <Folder :size="11" />
        </button>
        <button class="p-0.5" style="color: var(--brand)" title="保存" @click="commitDirEdit">
          <Check :size="11" />
        </button>
        <button class="p-0.5" style="color: var(--muted)" title="取消" @click="editingDir = false">
          <X :size="11" />
        </button>
      </div>
      <div class="mt-1 text-[10px]" style="color: var(--muted)">留空将在用户目录下按时间戳创建新目录</div>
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
        <template v-if="editingSession?.id === s.id">
          <input
            v-model="editingSession.value"
            class="min-w-0 flex-1 rounded border px-1.5 py-0.5 text-[12px] outline-none"
            style="background: var(--bg); border-color: var(--brand); color: var(--text)"
            autofocus
            @click.stop
            @keydown.enter.prevent="commitSessionRename"
            @keydown.esc.prevent="editingSession = null"
            @blur="commitSessionRename"
          />
        </template>
        <template v-else>
          <span class="min-w-0 flex-1 truncate cursor-pointer" :title="`${s.title}（双击重命名）`" @dblclick.stop="startSessionRename(s)">
            {{ s.title }}
          </span>
          <Loader2
            v-if="runningSessions.includes(s.id)"
            :size="12"
            class="shrink-0 animate-spin"
            style="color: var(--brand)"
            title="正在生成"
          />
          <button
            class="hidden p-0.5 hover:text-[var(--brand)] group-hover:block"
            style="color: var(--muted)"
            title="重命名会话"
            @click.stop="startSessionRename(s)"
          >
            <Pencil :size="11" />
          </button>
          <button
            class="hidden p-0.5 hover:text-[var(--danger)] group-hover:block"
            style="color: var(--muted)"
            title="删除会话"
            @click.stop="emit('removeSession', s.id)"
          >
            <X :size="12" />
          </button>
        </template>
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
      <span class="text-[11px]" style="color: var(--muted)">v3.4.4 · Rust</span>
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
