<script setup lang="ts">
import { computed, ref, watch } from 'vue'
import {
  ArrowDown,
  ArrowUp,
  Blocks,
  Brain,
  Check,
  Clock,
  Download,
  Folder,
  Info,
  Plus,
  RefreshCw,
  Shield,
  SlidersHorizontal,
  Sparkles,
  Trash2,
  X,
} from '@lucide/vue'
import { api } from '../api'
import { moveModel, sortModels } from '../models'
import type { McpServerInfo, MemoryData, ScheduleData, ScheduleItem, SkillEntry } from '../types'

const props = defineProps<{
  open: boolean
  config: Record<string, unknown>
  models: string[]
  currentModel: string
  petEnabled: boolean
  workspaceName: string
  workspaceDirs: string[]
  scheduleData: ScheduleData
}>()

const emit = defineEmits<{
  close: []
  saved: [config: Record<string, unknown>]
  modelsUpdated: [models: string[]]
  selectModel: [model: string]
  checkUpdate: []
  togglePet: []
  toggleFullAccess: []
  addWorkspaceDir: []
  removeWorkspaceDir: [dir: string]
  scheduleUpdated: [data: ScheduleData]
}>()

type Category = 'general' | 'permission' | 'memory' | 'schedule' | 'integrations' | 'model' | 'update' | 'about'
const CATEGORIES: Array<{ id: Category; label: string }> = [
  { id: 'general', label: '常规' },
  { id: 'permission', label: '权限' },
  { id: 'memory', label: '记忆与进化' },
  { id: 'schedule', label: '定时任务' },
  { id: 'integrations', label: '技能与 MCP' },
  { id: 'model', label: '模型' },
  { id: 'update', label: '更新' },
  { id: 'about', label: '关于' },
]

const active = ref<Category>('general')
const query = ref('')
const baseUrl = ref('')
const apiKey = ref('')
const model = ref('')
const fontSize = ref(2)
const linkOpenMode = ref<'builtin' | 'system'>('builtin')
const preventSleep = ref(true)
const autoStart = ref(false)
const proxyMode = ref<'system' | 'direct' | 'custom'>('system')
const proxyUrl = ref('')
const modelOrder = ref<string[]>([])
const error = ref('')
const saving = ref(false)
const fetching = ref(false)
const configDir = ref('')
const memoryData = ref<MemoryData | null>(null)
const memEnabled = ref(true)
const memAutoExtract = ref(true)
const memKind = ref<'preference' | 'profile' | 'fact' | 'lesson'>('preference')
const memContent = ref('')
const memError = ref('')

const sortedMemories = computed(() =>
  [...(memoryData.value?.items ?? [])].sort(
    (a, b) => b.hits - a.hits || b.createdAt - a.createdAt,
  ),
)
const totalHits = computed(() =>
  (memoryData.value?.items ?? []).reduce((s, m) => s + m.hits, 0),
)

const sortedModels = computed(() => sortModels(props.models, modelOrder.value))

watch(
  () => props.open,
  async (v) => {
    if (!v) return
    const c = props.config
    baseUrl.value = String(c.apiBaseUrl ?? '')
    apiKey.value = ''
    model.value = String(c.model ?? '')
    fontSize.value = Math.min(6, Math.max(1, Number(c.fontSize ?? 2)))
    linkOpenMode.value = c.linkOpenMode === 'system' ? 'system' : 'builtin'
    preventSleep.value = c.preventSleep !== false
    autoStart.value = c.autoStart === true
    proxyMode.value = c.proxyMode === 'direct' || c.proxyMode === 'custom' ? c.proxyMode : 'system'
    proxyUrl.value = String(c.proxyUrl ?? '')
    modelOrder.value = Array.isArray(c.modelOrder)
      ? c.modelOrder.filter((x): x is string => typeof x === 'string')
      : []
    error.value = ''
    query.value = ''
    active.value = 'general'
    configDir.value = await api.getConfigDir().catch(() => '')
    memEnabled.value = c.memoryEnabled !== false
    memAutoExtract.value = c.memoryAutoExtract !== false
    memContent.value = ''
    memError.value = ''
    memoryData.value = await api.memoryList().catch(() => null)
  },
)

function match(text: string): boolean {
  const q = query.value.trim().toLowerCase()
  return !q || text.toLowerCase().includes(q)
}

const schTitle = ref('')
const schPrompt = ref('')
const schKind = ref<'once' | 'daily' | 'weekly' | 'interval'>('daily')
const schDate = ref('')
const schTime = ref('09:00')
const schWeekdays = ref<number[]>([1, 2, 3, 4, 5])
const schInterval = ref(60)
const schError = ref('')
const schSaving = ref(false)
const WEEKDAYS = [
  { id: 1, label: '一' },
  { id: 2, label: '二' },
  { id: 3, label: '三' },
  { id: 4, label: '四' },
  { id: 5, label: '五' },
  { id: 6, label: '六' },
  { id: 7, label: '日' },
]

function describeSchedule(s: ScheduleItem): string {
  if (s.kind === 'once') return `${s.date ?? ''} ${s.time ?? ''}`
  if (s.kind === 'daily') return `每天 ${s.time ?? ''}`
  if (s.kind === 'weekly') {
    return `${s.weekdays.map((d) => WEEKDAYS.find((x) => x.id === d)?.label ?? d).join('、')} ${s.time ?? ''}`
  }
  return `每 ${s.intervalMin ?? 0} 分钟`
}

function toggleWeekday(id: number) {
  schWeekdays.value = schWeekdays.value.includes(id)
    ? schWeekdays.value.filter((d) => d !== id)
    : [...schWeekdays.value, id].sort()
}

async function createSchedule() {
  schError.value = ''
  schSaving.value = true
  try {
    const data = await api.scheduleCreate({
      title: schTitle.value,
      prompt: schPrompt.value,
      kind: schKind.value,
      date: schKind.value === 'once' ? schDate.value : null,
      time: schKind.value === 'interval' ? null : schTime.value,
      weekdays: schKind.value === 'weekly' ? schWeekdays.value : [],
      intervalMin: schKind.value === 'interval' ? Number(schInterval.value) : null,
    })
    emit('scheduleUpdated', data)
    schTitle.value = ''
    schPrompt.value = ''
  } catch (e) {
    schError.value = String(e)
  } finally {
    schSaving.value = false
  }
}

async function toggleSchedule(id: string, enabled?: boolean) {
  try { emit('scheduleUpdated', await api.scheduleToggle(id, enabled)) } catch (e) { schError.value = String(e) }
}

async function deleteSchedule(id: string) {
  try { emit('scheduleUpdated', await api.scheduleDelete(id)) } catch (e) { schError.value = String(e) }
}

async function setSwitch(key: 'autoStart' | 'preventSleep' | 'fullAccess', value: boolean) {
  try {
    const boot = await api.setConfig({ [key]: value })
    emit('saved', boot.config)
    if (key === 'autoStart') autoStart.value = value
    if (key === 'preventSleep') preventSleep.value = value
  } catch (e) {
    error.value = String(e)
  }
}

async function fetchModels() {
  fetching.value = true
  error.value = ''
  try {
    const list = await api.refreshModels()
    modelOrder.value = list
    emit('modelsUpdated', list)
  } catch (e) {
    error.value = String(e)
  } finally {
    fetching.value = false
  }
}

function move(idx: number, delta: number) {
  const next = moveModel(sortedModels.value, sortedModels.value[idx], delta)
  if (next === sortedModels.value) return
  modelOrder.value = next
  void api.setConfig({ modelOrder: next }).then((b) => emit('saved', b.config)).catch(() => {})
}

const skills = ref<SkillEntry[]>([])
const mcpServers = ref<McpServerInfo[]>([])
const scopeError = ref('')
const scopeWarnings = ref<string[]>([])

async function loadIntegrations() {
  const [s, m] = await Promise.all([
    api.skillList(props.workspaceDirs).catch(() => [] as SkillEntry[]),
    api.mcpStatus().catch(() => [] as McpServerInfo[]),
  ])
  skills.value = s
  mcpServers.value = m
}

async function toggleScopeItem(kind: 'skill' | 'mcp', id: string, enabled: boolean) {
  scopeError.value = ''
  try {
    await api.setScopeDisabled(kind, id, !enabled)
    await loadIntegrations()
  } catch (e) {
    scopeError.value = String(e)
  }
}

async function trustWorkspaceDir(dir: string) {
  scopeError.value = ''
  try {
    await api.trustProjectDir(dir)
    scopeWarnings.value = await api.mcpReload(props.workspaceDirs)
    await loadIntegrations()
  } catch (e) {
    scopeError.value = String(e)
  }
}

async function reloadMcp() {
  scopeError.value = ''
  try {
    scopeWarnings.value = await api.mcpReload(props.workspaceDirs)
    await loadIntegrations()
  } catch (e) {
    scopeError.value = String(e)
  }
}

watch(active, async (v) => {
  if (v === 'memory') memoryData.value = await api.memoryList().catch(() => null)
  if (v === 'integrations') await loadIntegrations()
  if (v === 'schedule') await refreshSchedule()
})

async function refreshSchedule() {
  const latest = await api.scheduleList().catch(() => props.scheduleData)
  emit('scheduleUpdated', latest)
}

watch(() => props.open, async (open) => {
  if (open && active.value === 'schedule') await refreshSchedule()
})

async function setMemorySwitch(key: 'memoryEnabled' | 'memoryAutoExtract', value: boolean) {
  try {
    const patch: Record<string, unknown> = { [key]: value }
    if (key === 'memoryEnabled') patch.agentUseMemory = value
    const boot = await api.setConfig(patch)
    emit('saved', boot.config)
    if (key === 'memoryEnabled') memEnabled.value = value
    else memAutoExtract.value = value
  } catch (e) {
    memError.value = String(e)
  }
}

async function addMemory() {
  memError.value = ''
  try {
    memoryData.value = await api.memoryAdd(memKind.value, memContent.value)
    memContent.value = ''
  } catch (e) {
    memError.value = String(e)
  }
}

async function deleteMemory(id: string) {
  memoryData.value = await api.memoryDelete(id).catch(() => memoryData.value)
}

async function clearMemories() {
  memoryData.value = await api.memoryClear().catch(() => memoryData.value)
}

function chooseModel(m: string) {
  model.value = m
  emit('selectModel', m)
}

async function save() {
  saving.value = true
  error.value = ''
  try {
    const patch: Record<string, unknown> = {
      apiBaseUrl: baseUrl.value.trim(),
      model: model.value.trim(),
      fontSize: fontSize.value,
      linkOpenMode: linkOpenMode.value,
      preventSleep: preventSleep.value,
      proxyMode: proxyMode.value,
      proxyUrl: proxyUrl.value.trim(),
      modelOrder: modelOrder.value,
    }
    if (apiKey.value.trim()) patch.apiKey = apiKey.value.trim()
    const boot = await api.setConfig(patch)
    emit('saved', boot.config)
    emit('close')
  } catch (e) {
    error.value = String(e)
  } finally {
    saving.value = false
  }
}
</script>

<template>
  <div
    v-if="open"
    class="fixed inset-0 z-50 flex items-center justify-center bg-black/35"
    @click.self="emit('close')"
  >
    <div
      class="flex h-[640px] w-[880px] max-w-[94vw] overflow-hidden rounded-[14px] border"
      style="background: var(--surface); border-color: var(--border); box-shadow: var(--shadow)"
    >
      <!-- 左侧分类栏 -->
      <aside
        class="flex w-[196px] shrink-0 flex-col border-r px-3 py-4"
        style="background: var(--sidebar); border-color: var(--border)"
      >
        <div class="mb-4 flex items-center justify-between px-1">
          <span class="text-[14px] font-semibold">设置</span>
          <button
            class="flex h-6 w-6 items-center justify-center rounded-md hover:bg-[var(--hover)]"
            style="color: var(--muted)"
            @click="emit('close')"
          >
            <X :size="14" />
          </button>
        </div>

        <div
          class="mb-4 flex h-8 items-center gap-1.5 rounded-lg px-2.5 text-[12px]"
          style="background: var(--hover); color: var(--muted)"
        >
          <SlidersHorizontal :size="13" />
          <input
            v-model="query"
            placeholder="搜索设置项"
            class="min-w-0 flex-1 bg-transparent outline-none"
          />
        </div>

        <button
          v-for="c in CATEGORIES"
          :key="c.id"
          class="mb-0.5 flex h-[34px] items-center gap-2 rounded-[8px] px-2.5 text-left text-[13px] transition-colors"
          :style="{
            background: active === c.id ? 'var(--hover)' : 'transparent',
            color: active === c.id ? 'var(--text)' : 'var(--secondary)',
            fontWeight: active === c.id ? 600 : 400,
          }"
          @click="active = c.id"
        >
          <component
            :is="c.id === 'general' ? SlidersHorizontal : c.id === 'permission' ? Shield : c.id === 'memory' ? Brain : c.id === 'schedule' ? Clock : c.id === 'integrations' ? Blocks : c.id === 'model' ? Sparkles : c.id === 'update' ? Download : Info"
            :size="14"
          />
          <span>{{ c.label }}</span>
        </button>

        <div class="mt-auto px-1 text-[11px]" style="color: var(--muted)">v3.4.3 · Rust</div>
      </aside>

      <!-- 右侧内容 -->
      <div class="flex min-w-0 flex-1 flex-col">
        <div class="flex-1 overflow-y-auto px-7 py-5">
          <!-- 常规 -->
          <template v-if="active === 'general'">
            <h2 class="mb-4 text-[14px] font-semibold" style="color: var(--muted)">常规</h2>
            <div class="flex flex-col gap-5">
              <div v-if="match('语言')" class="flex items-center justify-between">
                <div>
                  <div class="text-[14px] font-medium">语言</div>
                  <div class="mt-0.5 text-[12px]" style="color: var(--muted)">界面显示语言</div>
                </div>
                <div class="rounded-lg border px-3 py-1.5 text-[12px]" style="border-color: var(--border)">
                  简体中文
                </div>
              </div>

              <div v-if="match('字体大小')" class="flex items-start justify-between gap-6">
                <div>
                  <div class="text-[14px] font-medium">字体大小</div>
                  <div class="mt-0.5 text-[12px]" style="color: var(--muted)">
                    第 5、6 档仅适用于对话区域
                  </div>
                </div>
                <div class="w-[260px]">
                  <input
                    v-model.number="fontSize"
                    type="range"
                    min="1"
                    max="6"
                    step="1"
                    class="w-full accent-[var(--brand)]"
                  />
                  <div class="mt-1 flex justify-between text-[11px]" style="color: var(--muted)">
                    <span>小</span>
                    <span>默认</span>
                    <span>大</span>
                  </div>
                </div>
              </div>

              <div v-if="match('链接打开方式')" class="flex items-center justify-between">
                <div>
                  <div class="text-[14px] font-medium">链接打开方式</div>
                  <div class="mt-0.5 text-[12px]" style="color: var(--muted)">
                    设置对话中链接的默认打开策略
                  </div>
                </div>
                <select
                  v-model="linkOpenMode"
                  class="rounded-lg border px-3 py-1.5 text-[12px] outline-none"
                  style="background: var(--bg); border-color: var(--border)"
                >
                  <option value="builtin">内置打开</option>
                  <option value="system">系统浏览器</option>
                </select>
              </div>

              <div v-if="match('工作目录')" class="flex flex-col gap-2">
                <div class="flex items-center justify-between">
                  <div>
                    <div class="text-[14px] font-medium">工作目录</div>
                    <div class="mt-0.5 text-[12px]" style="color: var(--muted)">
                      「{{ workspaceName }}」可绑定多个目录，作为 Agent 工具路径基准
                    </div>
                  </div>
                  <button
                    class="flex h-7 items-center gap-1 rounded-lg border px-2.5 text-[12px] hover:bg-[var(--hover)]"
                    style="border-color: var(--border); color: var(--brand)"
                    @click="emit('addWorkspaceDir')"
                  >
                    <Plus :size="12" /> 添加目录
                  </button>
                </div>
                <div
                  class="rounded-lg border p-1"
                  style="background: var(--bg); border-color: var(--border)"
                >
                  <div
                    v-for="d in workspaceDirs"
                    :key="d"
                    class="group flex h-[28px] items-center gap-1.5 rounded-md px-2 text-[11px] hover:bg-[var(--hover)]"
                  >
                    <Folder :size="12" style="color: var(--muted); flex-shrink: 0" />
                    <span class="min-w-0 flex-1 truncate" :title="d">{{ d }}</span>
                    <button
                      class="hidden p-0.5 hover:text-[var(--danger)] group-hover:block"
                      style="color: var(--muted)"
                      title="解绑"
                      @click="emit('removeWorkspaceDir', d)"
                    >
                      <X :size="11" />
                    </button>
                  </div>
                  <div v-if="!workspaceDirs.length" class="py-2 text-center text-[11px]" style="color: var(--muted)">
                    未绑定目录，默认以用户主目录为相对路径基准
                  </div>
                </div>
              </div>
            </div>
          </template>

          <!-- 权限 -->
          <template v-else-if="active === 'permission'">
            <h2 class="mb-4 text-[14px] font-semibold" style="color: var(--muted)">权限</h2>
            <div class="flex flex-col gap-5">
              <div v-if="match('锁屏运行')" class="flex items-center justify-between">
                <div>
                  <div class="text-[14px] font-medium">允许锁屏运行</div>
                  <div class="mt-0.5 text-[12px]" style="color: var(--muted)">
                    熄屏后保持唤醒，保障后台 Agent 任务持续执行
                  </div>
                </div>
                <button
                  class="h-6 w-11 rounded-full p-0.5 transition-colors"
                  :style="{ background: preventSleep ? 'var(--ok)' : 'var(--hover)' }"
                  @click="setSwitch('preventSleep', !preventSleep)"
                >
                  <span
                    class="block h-5 w-5 rounded-full bg-white transition-transform"
                    :style="{ transform: preventSleep ? 'translateX(20px)' : '' }"
                  />
                </button>
              </div>

              <div v-if="match('防止系统休眠')" class="flex items-center justify-between">
                <div>
                  <div class="text-[14px] font-medium">运行时防止系统休眠</div>
                  <div class="mt-0.5 text-[12px]" style="color: var(--muted)">
                    与锁屏运行共用系统电源保活机制
                  </div>
                </div>
                <span class="text-[12px]" style="color: var(--muted)">
                  {{ preventSleep ? '已启用' : '已关闭' }}
                </span>
              </div>

              <div v-if="match('开机自动启动')" class="flex items-center justify-between">
                <div>
                  <div class="text-[14px] font-medium">开机自动启动</div>
                  <div class="mt-0.5 text-[12px]" style="color: var(--muted)">
                    登录 Windows 后自动启动小问助手
                  </div>
                </div>
                <button
                  class="h-6 w-11 rounded-full p-0.5 transition-colors"
                  :style="{ background: autoStart ? 'var(--ok)' : 'var(--hover)' }"
                  @click="setSwitch('autoStart', !autoStart)"
                >
                  <span
                    class="block h-5 w-5 rounded-full bg-white transition-transform"
                    :style="{ transform: autoStart ? 'translateX(20px)' : '' }"
                  />
                </button>
              </div>

              <div v-if="match('网络代理')" class="flex items-center justify-between">
                <div>
                  <div class="text-[14px] font-medium">网络代理</div>
                  <div class="mt-0.5 text-[12px]" style="color: var(--muted)">
                    网络异常时可切换连接方式，保存后立即生效
                  </div>
                </div>
                <select
                  v-model="proxyMode"
                  class="rounded-lg border px-3 py-1.5 text-[12px] outline-none"
                  style="background: var(--bg); border-color: var(--border)"
                >
                  <option value="system">系统代理</option>
                  <option value="direct">直接连接</option>
                  <option value="custom">自定义代理</option>
                </select>
              </div>
              <div v-if="proxyMode === 'custom' && match('网络代理')" class="flex items-center justify-between">
                <span class="text-[12px]" style="color: var(--muted)">代理地址</span>
                <input
                  v-model="proxyUrl"
                  placeholder="http://127.0.0.1:7890"
                  class="h-8 w-[260px] rounded-lg border px-2.5 text-[12px] outline-none"
                  style="background: var(--bg); border-color: var(--border)"
                />
              </div>

              <div v-if="match('完全访问')" class="flex items-center justify-between">
                <div>
                  <div class="text-[14px] font-medium">允许完全访问</div>
                  <div class="mt-0.5 text-[12px]" style="color: var(--muted)">
                    开启后工具调用直接执行，不再逐条确认（含高危命令）
                  </div>
                </div>
                <button
                  class="rounded-full px-2.5 py-0.5 text-[11px] font-medium text-white"
                  :style="{ background: config.fullAccess === true ? 'var(--danger)' : 'var(--muted)' }"
                  @click="emit('toggleFullAccess')"
                >{{ config.fullAccess === true ? '已开启' : '已关闭' }}</button>
              </div>
            </div>
          </template>

          <!-- 记忆与进化 -->
          <template v-else-if="active === 'memory'">
            <h2 class="mb-4 text-[14px] font-semibold" style="color: var(--muted)">记忆与进化</h2>
            <div class="flex flex-col gap-4">
              <div v-if="match('启用记忆')" class="flex items-center justify-between">
                <div>
                  <div class="text-[14px] font-medium">启用记忆</div>
                  <div class="mt-0.5 text-[12px]" style="color: var(--muted)">
                    检索相关记忆注入对话，按命中次数自动加权
                  </div>
                </div>
                <button
                  class="h-6 w-11 rounded-full p-0.5 transition-colors"
                  :style="{ background: memEnabled ? 'var(--ok)' : 'var(--hover)' }"
                  @click="setMemorySwitch('memoryEnabled', !memEnabled)"
                >
                  <span
                    class="block h-5 w-5 rounded-full bg-white transition-transform"
                    :style="{ transform: memEnabled ? 'translateX(20px)' : '' }"
                  />
                </button>
              </div>

              <div v-if="match('自动提取')" class="flex items-center justify-between">
                <div>
                  <div class="text-[14px] font-medium">对话后自动提取</div>
                  <div class="mt-0.5 text-[12px]" style="color: var(--muted)">
                    后台从对话中沉淀用户偏好与稳定事实，不阻塞回复
                  </div>
                </div>
                <button
                  class="h-6 w-11 rounded-full p-0.5 transition-colors"
                  :style="{ background: memAutoExtract ? 'var(--ok)' : 'var(--hover)' }"
                  @click="setMemorySwitch('memoryAutoExtract', !memAutoExtract)"
                >
                  <span
                    class="block h-5 w-5 rounded-full bg-white transition-transform"
                    :style="{ transform: memAutoExtract ? 'translateX(20px)' : '' }"
                  />
                </button>
              </div>

              <div class="flex items-center gap-3 rounded-lg border px-3 py-2 text-[12px]" style="border-color: var(--border); color: var(--muted)">
                <span>记忆 {{ sortedMemories.length }} 条</span>
                <span>累计命中 {{ totalHits }}</span>
                <span>赞 {{ memoryData?.positive ?? 0 }} / 踩 {{ memoryData?.negative ?? 0 }}</span>
              </div>

              <div v-if="memoryData?.styleHint" class="rounded-lg border p-2.5 text-[11px]" style="border-color: var(--border); color: var(--muted)">
                <div class="mb-1 font-medium" style="color: var(--text)">进化出的风格约定</div>
                <div class="whitespace-pre-wrap">{{ memoryData.styleHint }}</div>
              </div>

              <div v-if="match('手动添加') || match('记忆列表')" class="flex flex-col gap-2">
                <div class="flex items-center justify-between">
                  <span class="text-[12px]" style="color: var(--muted)">手动添加记忆 / 列表（按命中排序）</span>
                  <button
                    v-if="sortedMemories.length"
                    class="text-[11px] hover:text-[var(--danger)]"
                    style="color: var(--muted)"
                    @click="clearMemories"
                  >清空</button>
                </div>
                <div class="flex gap-2">
                  <select
                    v-model="memKind"
                    class="h-8 rounded-lg border px-2 text-[12px] outline-none"
                    style="background: var(--bg); border-color: var(--border)"
                  >
                    <option value="preference">偏好</option>
                    <option value="profile">画像</option>
                    <option value="fact">事实</option>
                    <option value="lesson">经验</option>
                  </select>
                  <input
                    v-model="memContent"
                    placeholder="例如：回复尽量简洁，先给结论"
                    class="h-8 min-w-0 flex-1 rounded-lg border px-2.5 text-[12px] outline-none focus:border-[var(--brand)]"
                    style="background: var(--bg); border-color: var(--border)"
                    @keydown.enter.prevent="addMemory"
                  />
                  <button
                    class="flex h-8 items-center gap-1 rounded-lg px-3 text-[12px] font-medium text-white"
                    style="background: var(--brand)"
                    @click="addMemory"
                  >
                    <Plus :size="12" /> 添加
                  </button>
                </div>
                <div v-if="memError" class="text-[11px]" style="color: var(--danger)">{{ memError }}</div>
                <div
                  class="max-h-[190px] overflow-y-auto rounded-lg border p-1"
                  style="background: var(--bg); border-color: var(--border)"
                >
                  <div
                    v-for="m in sortedMemories"
                    :key="m.id"
                    class="group flex items-center gap-2 rounded-md px-2 py-1.5 text-[12px] hover:bg-[var(--hover)]"
                  >
                    <span class="shrink-0 rounded px-1.5 py-0.5 text-[10px]" style="background: var(--hover); color: var(--muted)">
                      {{ m.kind }}
                    </span>
                    <span class="min-w-0 flex-1 truncate" :title="m.content">{{ m.content }}</span>
                    <span class="shrink-0 text-[10px]" style="color: var(--muted)">×{{ m.hits }}</span>
                    <button
                      class="hidden shrink-0 p-0.5 hover:text-[var(--danger)] group-hover:block"
                      style="color: var(--muted)"
                      title="删除"
                      @click="deleteMemory(m.id)"
                    ><X :size="11" /></button>
                  </div>
                  <div v-if="!sortedMemories.length" class="py-3 text-center text-[11px]" style="color: var(--muted)">
                    暂无记忆，对话后会自动提取或手动添加
                  </div>
                </div>
              </div>
            </div>
          </template>

          <!-- 定时任务 -->
          <template v-else-if="active === 'schedule'">
            <h2 class="mb-4 text-[14px] font-semibold" style="color: var(--muted)">定时任务</h2>
            <div class="flex flex-col gap-5">
              <div>
                <div class="mb-2 text-[13px] font-medium">已编排任务（{{ props.scheduleData.items.length }}）</div>
                <div class="rounded-lg border p-1" style="background: var(--bg); border-color: var(--border)">
                  <div
                    v-for="s in props.scheduleData.items"
                    :key="s.id"
                    class="flex items-center gap-2 rounded-md px-2 py-1.5 text-[12px]"
                  >
                    <Clock :size="12" style="color: var(--brand)" class="shrink-0" />
                    <div class="min-w-0 flex-1">
                      <div class="truncate font-medium" :style="{ color: s.enabled ? 'var(--text)' : 'var(--muted)' }">
                        {{ s.title }}
                        <span class="ml-1 font-normal text-[11px]" style="color: var(--muted)">{{ describeSchedule(s) }}</span>
                      </div>
                      <div class="truncate text-[11px]" style="color: var(--muted)" :title="s.prompt">
                        {{ s.prompt }} · 已触发 {{ s.fireCount }} 次
                      </div>
                    </div>
                    <button
                      class="rounded px-2 py-0.5 text-[11px] hover:bg-[var(--hover)]"
                      :style="{ color: s.enabled ? 'var(--brand)' : 'var(--muted)' }"
                      @click="toggleSchedule(s.id)"
                    >{{ s.enabled ? '停用' : '启用' }}</button>
                    <button
                      class="p-1 hover:text-[var(--danger)]"
                      style="color: var(--muted)"
                      title="删除任务"
                      @click="deleteSchedule(s.id)"
                    >
                      <Trash2 :size="12" />
                    </button>
                  </div>
                  <div v-if="!props.scheduleData.items.length" class="py-3 text-center text-[11px]" style="color: var(--muted)">
                    暂无定时任务；也可在对话里让小问直接编排
                  </div>
                </div>
              </div>

              <div class="rounded-lg border p-3" style="border-color: var(--border); background: var(--surface)">
                <div class="mb-2 text-[13px] font-medium">新建定时任务</div>
                <div class="grid grid-cols-2 gap-2">
                  <input
                    v-model="schTitle"
                    placeholder="任务标题"
                    class="rounded-lg border px-2.5 py-1.5 text-[12px] outline-none"
                    style="background: var(--bg); border-color: var(--border); color: var(--text)"
                  />
                  <select
                    v-model="schKind"
                    class="rounded-lg border px-2.5 py-1.5 text-[12px] outline-none"
                    style="background: var(--bg); border-color: var(--border); color: var(--text)"
                  >
                    <option value="once">一次性</option>
                    <option value="daily">每天</option>
                    <option value="weekly">每周</option>
                    <option value="interval">每隔 N 分钟</option>
                  </select>
                </div>
                <div class="mt-2 flex flex-wrap items-center gap-2">
                  <template v-if="schKind === 'once'">
                    <input
                      v-model="schDate"
                      type="date"
                      class="rounded-lg border px-2 py-1 text-[12px] outline-none"
                      style="background: var(--bg); border-color: var(--border); color: var(--text)"
                    />
                  </template>
                  <template v-if="schKind !== 'interval'">
                    <input
                      v-model="schTime"
                      type="time"
                      class="rounded-lg border px-2 py-1 text-[12px] outline-none"
                      style="background: var(--bg); border-color: var(--border); color: var(--text)"
                    />
                  </template>
                  <div v-if="schKind === 'weekly'" class="flex items-center gap-1">
                    <button
                      v-for="d in WEEKDAYS"
                      :key="d.id"
                      class="h-6 w-6 rounded text-[11px]"
                      :style="{
                        background: schWeekdays.includes(d.id) ? 'var(--brand)' : 'var(--hover)',
                        color: schWeekdays.includes(d.id) ? '#fff' : 'var(--muted)',
                      }"
                      @click="toggleWeekday(d.id)"
                    >{{ d.label }}</button>
                  </div>
                  <div v-if="schKind === 'interval'" class="flex items-center gap-1.5 text-[12px]" style="color: var(--muted)">
                    每隔
                    <input
                      v-model.number="schInterval"
                      type="number"
                      min="1"
                      max="10080"
                      class="w-16 rounded-lg border px-2 py-1 text-[12px] outline-none"
                      style="background: var(--bg); border-color: var(--border); color: var(--text)"
                    />
                    分钟
                  </div>
                </div>
                <textarea
                  v-model="schPrompt"
                  rows="2"
                  placeholder="到点后交给小问执行的任务指令，例如：汇总今天的提交并生成简报"
                  class="mt-2 w-full resize-none rounded-lg border px-2.5 py-1.5 text-[12px] outline-none"
                  style="background: var(--bg); border-color: var(--border); color: var(--text)"
                />
                <div v-if="schError" class="mt-1 text-[11px]" style="color: var(--danger)">{{ schError }}</div>
                <div class="mt-2 flex justify-end">
                  <button
                    class="flex h-7 items-center gap-1 rounded-lg px-3 text-[12px] font-medium text-white disabled:opacity-50"
                    style="background: var(--brand)"
                    :disabled="schSaving"
                    @click="createSchedule"
                  >
                    <Plus :size="12" /> 创建任务
                  </button>
                </div>
              </div>
            </div>
          </template>

          <!-- 技能与 MCP -->
          <template v-else-if="active === 'integrations'">
            <h2 class="mb-4 text-[14px] font-semibold" style="color: var(--muted)">技能与 MCP</h2>
            <div class="flex flex-col gap-5">
              <div>
                <div class="mb-2 flex items-center justify-between">
                  <span class="text-[13px] font-medium">工作目录信任</span>
                  <button
                    class="rounded px-2 py-0.5 text-[11px] hover:bg-[var(--hover)]"
                    style="color: var(--brand)"
                    @click="reloadMcp"
                  >重新连接 MCP</button>
                </div>
                <div class="rounded-lg border p-1" style="background: var(--bg); border-color: var(--border)">
                  <div
                    v-for="d in props.workspaceDirs"
                    :key="d"
                    class="flex items-center gap-2 rounded-md px-2 py-1.5 text-[11px]"
                  >
                    <Folder :size="12" style="color: var(--muted); flex-shrink: 0" />
                    <span class="min-w-0 flex-1 truncate" :title="d">{{ d }}</span>
                    <button
                      class="shrink-0 rounded px-2 py-0.5 hover:bg-[var(--hover)]"
                      style="color: var(--brand)"
                      @click="trustWorkspaceDir(d)"
                    >信任此目录</button>
                  </div>
                  <div v-if="!props.workspaceDirs.length" class="py-2 text-center text-[11px]" style="color: var(--muted)">
                    未绑定工作目录
                  </div>
                </div>
                <div class="mt-1 text-[11px]" style="color: var(--muted)">
                  项目级技能与 MCP 位于已信任目录的 .xiaowen/ 下；同名项目级覆盖用户级，会话级禁用仅本次会话生效
                </div>
              </div>

              <div>
                <div class="mb-2 text-[13px] font-medium">技能（{{ skills.length }}）</div>
                <div class="rounded-lg border p-1" style="background: var(--bg); border-color: var(--border)">
                  <div
                    v-for="s in skills"
                    :key="s.id"
                    class="flex items-start gap-2 rounded-md px-2 py-1.5 text-[12px]"
                  >
                    <Blocks :size="12" class="mt-0.5 shrink-0" style="color: var(--brand)" />
                    <div class="min-w-0 flex-1">
                      <div class="flex items-center gap-1.5">
                        <span class="font-medium">{{ s.name }}</span>
                        <span class="rounded px-1.5 py-0.5 text-[10px]" style="background: var(--hover); color: var(--muted)">
                          {{ s.scope === 'user' ? '用户级' : '项目级' }}
                        </span>
                      </div>
                      <div class="mt-0.5 text-[11px]" style="color: var(--muted)">{{ s.description || s.id }}</div>
                      <div class="mt-0.5 truncate text-[10px]" style="color: var(--muted)" :title="s.sourceDir">{{ s.sourceDir }}</div>
                    </div>
                    <button
                      class="shrink-0 rounded px-2 py-0.5 text-[11px] hover:bg-[var(--hover)]"
                      style="color: var(--muted)"
                      @click="toggleScopeItem('skill', s.id, true)"
                    >本次停用</button>
                  </div>
                  <div v-if="!skills.length" class="py-2 text-center text-[11px]" style="color: var(--muted)">
                    暂无技能；在用户目录或已信任项目目录的 skills/id/SKILL.md 创建
                  </div>
                </div>
              </div>

              <div>
                <div class="mb-2 text-[13px] font-medium">MCP 服务（{{ mcpServers.length }}）</div>
                <div class="rounded-lg border p-1" style="background: var(--bg); border-color: var(--border)">
                  <div
                    v-for="m in mcpServers"
                    :key="m.id"
                    class="flex items-start gap-2 rounded-md px-2 py-1.5 text-[12px]"
                  >
                    <span
                      class="mt-1 h-[6px] w-[6px] shrink-0 rounded-full"
                      :style="{ background: m.connected ? 'var(--ok)' : 'var(--danger)' }"
                    />
                    <div class="min-w-0 flex-1">
                      <div class="flex items-center gap-1.5">
                        <span class="font-medium">{{ m.name }}</span>
                        <span class="rounded px-1.5 py-0.5 text-[10px]" style="background: var(--hover); color: var(--muted)">
                          {{ m.scope === 'user' ? '用户级' : '项目级' }}
                        </span>
                        <span class="text-[11px]" style="color: var(--muted)">
                          {{ m.connected ? `${m.toolCount} 个工具` : '未连接' }}
                        </span>
                      </div>
                      <div v-if="m.error" class="mt-0.5 text-[11px]" style="color: var(--danger)">{{ m.error }}</div>
                    </div>
                    <button
                      class="shrink-0 rounded px-2 py-0.5 text-[11px] hover:bg-[var(--hover)]"
                      style="color: var(--muted)"
                      @click="toggleScopeItem('mcp', m.id, true)"
                    >本次停用</button>
                  </div>
                  <div v-if="!mcpServers.length" class="py-2 text-center text-[11px]" style="color: var(--muted)">
                    暂无 MCP 服务；在设置或已信任项目目录的 .xiaowen/mcp.json 配置
                  </div>
                </div>
              </div>

              <div v-if="scopeError" class="text-[11px]" style="color: var(--danger)">{{ scopeError }}</div>
              <div v-if="scopeWarnings.length" class="text-[11px]" style="color: var(--danger)">
                {{ scopeWarnings.join('；') }}
              </div>
            </div>
          </template>

          <!-- 模型 -->
          <template v-else-if="active === 'model'">
            <h2 class="mb-4 text-[14px] font-semibold" style="color: var(--muted)">模型</h2>
            <div class="flex flex-col gap-4">
              <label class="flex flex-col gap-1.5">
                <span class="text-[12px]" style="color: var(--muted)">接口地址（OpenAI 兼容）</span>
                <input
                  v-model="baseUrl"
                  class="h-9 rounded-lg border px-3 text-[13px] outline-none focus:border-[var(--brand)]"
                  style="background: var(--bg); border-color: var(--border)"
                  placeholder="https://api.deepseek.com"
                />
              </label>
              <label class="flex flex-col gap-1.5">
                <span class="text-[12px]" style="color: var(--muted)">
                  API Key（留空保持当前值，当前：{{ String(config.apiKey || '未设置') }}）
                </span>
                <input
                  v-model="apiKey"
                  type="password"
                  class="h-9 rounded-lg border px-3 text-[13px] outline-none focus:border-[var(--brand)]"
                  style="background: var(--bg); border-color: var(--border)"
                  placeholder="sk-..."
                />
              </label>
              <label class="flex flex-col gap-1.5">
                <span class="text-[12px]" style="color: var(--muted)">默认模型</span>
                <input
                  v-model="model"
                  class="h-9 rounded-lg border px-3 text-[13px] outline-none focus:border-[var(--brand)]"
                  style="background: var(--bg); border-color: var(--border)"
                  placeholder="deepseek-chat"
                />
              </label>
              <div class="flex flex-col gap-2">
                <div class="flex items-center justify-between">
                  <span class="text-[12px]" style="color: var(--muted)">模型列表（点击设为默认，可排序）</span>
                  <button
                    class="flex h-7 items-center gap-1 rounded-lg border px-2.5 text-[12px] hover:bg-[var(--hover)] disabled:opacity-50"
                    style="border-color: var(--border); color: var(--brand)"
                    :disabled="fetching"
                    @click="fetchModels"
                  >
                    <RefreshCw :size="12" :class="fetching ? 'animate-spin' : ''" />
                    一键获取模型
                  </button>
                </div>
                <div
                  class="max-h-[180px] overflow-y-auto rounded-lg border p-1"
                  style="background: var(--bg); border-color: var(--border)"
                >
                  <div
                    v-for="(m, idx) in sortedModels"
                    :key="m"
                    class="group flex h-[30px] items-center gap-1.5 rounded-md px-2 text-[12px] hover:bg-[var(--hover)]"
                  >
                    <button class="min-w-0 flex-1 truncate text-left" @click="chooseModel(m)">{{ m }}</button>
                    <Check v-if="m === currentModel" :size="12" style="color: var(--ok)" />
                    <button
                      class="hidden p-0.5 group-hover:block disabled:opacity-30"
                      style="color: var(--muted)"
                      :disabled="idx === 0"
                      @click="move(idx, -1)"
                    ><ArrowUp :size="11" /></button>
                    <button
                      class="hidden p-0.5 group-hover:block disabled:opacity-30"
                      style="color: var(--muted)"
                      :disabled="idx === sortedModels.length - 1"
                      @click="move(idx, 1)"
                    ><ArrowDown :size="11" /></button>
                  </div>
                  <div v-if="!sortedModels.length" class="py-3 text-center text-[12px]" style="color: var(--muted)">
                    尚无模型，点「一键获取模型」拉取
                  </div>
                </div>
              </div>
            </div>
          </template>

          <!-- 更新 -->
          <template v-else-if="active === 'update'">
            <h2 class="mb-4 text-[14px] font-semibold" style="color: var(--muted)">更新</h2>
            <div class="flex flex-col gap-4">
              <div class="flex items-center justify-between">
                <div>
                  <div class="text-[14px] font-medium">检查更新</div>
                  <div class="mt-0.5 text-[12px]" style="color: var(--muted)">
                    从 GitHub Releases 检查新版本
                  </div>
                </div>
                <button
                  class="flex h-8 items-center gap-1 rounded-lg px-3 text-[12px] font-medium text-white"
                  style="background: var(--brand)"
                  @click="emit('checkUpdate')"
                >
                  <Download :size="12" /> 手动检查更新
                </button>
              </div>
              <div class="rounded-lg border p-3 text-[12px]" style="border-color: var(--border); color: var(--muted)">
                启动时按 autoUpdate* 配置自动检查；发现新版本会提示「立即更新 / 稍后」，静默模式下自动下载安装。更新包经 Ed25519 签名校验。
              </div>
            </div>
          </template>

          <!-- 关于 -->
          <template v-else>
            <h2 class="mb-4 text-[14px] font-semibold" style="color: var(--muted)">关于</h2>
            <div class="flex flex-col gap-4">
              <div class="flex items-center justify-between">
                <div>
                  <div class="text-[14px] font-medium">桌面宠物</div>
                  <div class="mt-0.5 text-[12px]" style="color: var(--muted)">
                    Ctrl+Alt+P 召唤，右键可调整尺寸与透明度
                  </div>
                </div>
                <button
                  class="rounded-full px-2.5 py-0.5 text-[11px] font-medium text-white"
                  :style="{ background: petEnabled ? 'var(--brand)' : 'var(--muted)' }"
                  @click="emit('togglePet')"
                >{{ petEnabled ? '已开启' : '已关闭' }}</button>
              </div>
              <div class="flex items-center justify-between text-[12px]">
                <span style="color: var(--muted)">配置与数据目录</span>
                <span class="max-w-[420px] truncate" :title="configDir">{{ configDir }}</span>
              </div>
              <div class="flex items-center justify-between text-[12px]">
                <span style="color: var(--muted)">版本</span>
                <span>v3.4.3 · Rust / Tauri v2</span>
              </div>
            </div>
          </template>

          <div v-if="error" class="mt-4 text-[12px]" style="color: var(--danger)">{{ error }}</div>
        </div>

        <div
          class="flex items-center justify-end gap-2 border-t px-7 py-3"
          style="border-color: var(--border)"
        >
          <button
            class="h-8 rounded-lg border px-4 text-[13px] hover:bg-[var(--hover)]"
            style="border-color: var(--border)"
            @click="emit('close')"
          >取消</button>
          <button
            class="h-8 rounded-lg px-4 text-[13px] font-medium text-white disabled:opacity-50"
            style="background: var(--brand)"
            :disabled="saving"
            @click="save"
          >保存</button>
        </div>
      </div>
    </div>
  </div>
</template>
