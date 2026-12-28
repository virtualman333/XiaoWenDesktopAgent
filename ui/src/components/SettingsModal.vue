<script setup lang="ts">
import { computed, ref, watch } from 'vue'
import { ArrowDown, ArrowUp, Check, Download, Folder, Plus, RefreshCw, X } from '@lucide/vue'
import { api } from '../api'
import { moveModel, sortModels } from '../models'

const props = defineProps<{
  open: boolean
  config: Record<string, unknown>
  models: string[]
  currentModel: string
  petEnabled: boolean
  workspaceName: string
  workspaceDirs: string[]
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
}>()

const baseUrl = ref('')
const apiKey = ref('')
const model = ref('')
const error = ref('')
const saving = ref(false)
const fetching = ref(false)
const configDir = ref('')

const modelOrder = ref<string[]>([])
const sortedModels = computed(() => sortModels(props.models, modelOrder.value))

watch(
  () => props.open,
  async (v) => {
    if (!v) return
    baseUrl.value = String(props.config.apiBaseUrl ?? '')
    apiKey.value = ''
    model.value = String(props.config.model ?? '')
    error.value = ''
    const saved = props.config.modelOrder
    modelOrder.value = Array.isArray(saved)
      ? saved.filter((x): x is string => typeof x === 'string')
      : []
    configDir.value = await api.getConfigDir().catch(() => '')
  },
)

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
      class="max-h-[86vh] w-[460px] overflow-y-auto rounded-[14px] border p-5"
      style="background: var(--surface); border-color: var(--border); box-shadow: var(--shadow)"
    >
      <div class="mb-5 flex items-center justify-between">
        <h2 class="text-[15px] font-semibold">设置</h2>
        <button
          class="flex h-7 w-7 items-center justify-center rounded-md hover:bg-[var(--hover)]"
          style="color: var(--muted)"
          @click="emit('close')"
        >
          <X :size="16" />
        </button>
      </div>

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
            API Key（留空则保持当前值，当前：{{ String(config.apiKey || '未设置') }}）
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
              <button class="min-w-0 flex-1 truncate text-left" @click="chooseModel(m)">
                {{ m }}
              </button>
              <Check v-if="m === currentModel" :size="12" style="color: var(--ok)" />
              <button
                class="hidden p-0.5 hover:text-[var(--text)] group-hover:block disabled:opacity-30"
                style="color: var(--muted)"
                title="上移"
                :disabled="idx === 0"
                @click="move(idx, -1)"
              >
                <ArrowUp :size="11" />
              </button>
              <button
                class="hidden p-0.5 hover:text-[var(--text)] group-hover:block disabled:opacity-30"
                style="color: var(--muted)"
                title="下移"
                :disabled="idx === sortedModels.length - 1"
                @click="move(idx, 1)"
              >
                <ArrowDown :size="11" />
              </button>
            </div>
            <div
              v-if="!sortedModels.length"
              class="py-3 text-center text-[12px]"
              style="color: var(--muted)"
            >
              尚无模型，点「一键获取模型」拉取
            </div>
          </div>
        </div>
      </div>

      <div
        class="mt-4 flex items-center justify-between rounded-lg border px-3 py-2 text-[12px]"
        style="border-color: var(--border)"
      >
        <span>允许完全访问（高危命令仍需确认）</span>
        <button
          class="rounded-full px-2.5 py-0.5 text-[11px] font-medium text-white"
          :style="{ background: config.fullAccess === true ? 'var(--danger)' : 'var(--muted)' }"
          @click="emit('toggleFullAccess')"
        >{{ config.fullAccess === true ? '已开启' : '已关闭' }}</button>
      </div>

      <div
        class="mt-2 flex items-center justify-between rounded-lg border px-3 py-2 text-[12px]"
        style="border-color: var(--border)"
      >
        <span>桌面宠物（Ctrl+Alt+P 召唤）</span>
        <button
          class="rounded-full px-2.5 py-0.5 text-[11px] font-medium text-white"
          :style="{ background: petEnabled ? 'var(--brand)' : 'var(--muted)' }"
          @click="emit('togglePet')"
        >{{ petEnabled ? '已开启' : '已关闭' }}</button>
      </div>

      <div class="mt-4 flex flex-col gap-2">
        <div class="flex items-center justify-between">
          <span class="text-[12px]" style="color: var(--muted)">
            「{{ workspaceName }}」绑定的工作目录（可多个）
          </span>
          <button
            class="flex h-7 items-center gap-1 rounded-lg border px-2.5 text-[12px] hover:bg-[var(--hover)]"
            style="border-color: var(--border); color: var(--brand)"
            @click="emit('addWorkspaceDir')"
          >
            <Plus :size="12" /> 添加目录
          </button>
        </div>
        <div
          class="max-h-[120px] overflow-y-auto rounded-lg border p-1"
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
          <div
            v-if="!workspaceDirs.length"
            class="py-2 text-center text-[11px]"
            style="color: var(--muted)"
          >
            未绑定目录，Agent 工具将以用户主目录为相对路径基准
          </div>
        </div>
      </div>

      <div class="mt-4 flex items-center justify-between">
        <span v-if="configDir" class="min-w-0 truncate text-[11px]" style="color: var(--muted)">
          配置目录：{{ configDir }}
        </span>
        <button
          class="flex shrink-0 items-center gap-1 text-[12px] hover:opacity-80"
          style="color: var(--brand)"
          @click="emit('checkUpdate')"
        >
          <Download :size="12" /> 手动检查更新
        </button>
      </div>
      <div v-if="error" class="mt-3 text-[12px]" style="color: var(--danger)">{{ error }}</div>

      <div class="mt-5 flex justify-end gap-2">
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
</template>
