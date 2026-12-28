<script setup lang="ts">
import { ref, watch } from 'vue'
import { X } from '@lucide/vue'
import { api } from '../api'

const props = defineProps<{
  open: boolean
  config: Record<string, unknown>
}>()

const emit = defineEmits<{
  close: []
  saved: [config: Record<string, unknown>]
}>()

const baseUrl = ref('')
const apiKey = ref('')
const model = ref('')
const error = ref('')
const saving = ref(false)
const configDir = ref('')

watch(
  () => props.open,
  async (v) => {
    if (!v) return
    baseUrl.value = String(props.config.apiBaseUrl ?? '')
    apiKey.value = ''
    model.value = String(props.config.model ?? '')
    error.value = ''
    configDir.value = await api.getConfigDir().catch(() => '')
  },
)

async function save() {
  saving.value = true
  error.value = ''
  try {
    const patch: Record<string, unknown> = {
      apiBaseUrl: baseUrl.value.trim(),
      model: model.value.trim(),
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
      class="w-[440px] rounded-[14px] border p-5"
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
      </div>

      <div v-if="configDir" class="mt-4 text-[11px]" style="color: var(--muted)">
        配置与数据目录：{{ configDir }}
      </div>
      <div v-if="error" class="mt-3 text-[12px]" style="color: var(--danger)">{{ error }}</div>

      <div class="mt-6 flex justify-end gap-2">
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
