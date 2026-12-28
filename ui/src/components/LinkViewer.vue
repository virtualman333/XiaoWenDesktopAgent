<script setup lang="ts">
import { ref, watch } from 'vue'
import { ExternalLink, X } from '@lucide/vue'
import { api } from '../api'

const props = defineProps<{
  url: string | null
}>()

const emit = defineEmits<{
  close: []
}>()

const loading = ref(false)
watch(() => props.url, () => { loading.value = !!props.url })

async function openExternal() {
  if (!props.url) return
  try {
    await api.openExternal(props.url)
    emit('close')
  } catch {
    // 用户可继续在内置查看器里浏览
  }
}
</script>

<template>
  <div
    v-if="url"
    class="fixed inset-0 z-50 flex items-center justify-center bg-black/40"
    @click.self="emit('close')"
  >
    <div
      class="flex h-[80vh] w-[90vw] max-w-[1100px] flex-col overflow-hidden rounded-[14px] border"
      style="background: var(--surface); border-color: var(--border); box-shadow: var(--shadow)"
    >
      <div
        class="flex h-11 shrink-0 items-center gap-2 border-b px-3"
        style="border-color: var(--border)"
      >
        <span class="min-w-0 flex-1 truncate text-[12px]" :title="url">{{ url }}</span>
        <button
          class="flex h-7 items-center gap-1 rounded-lg px-2 text-[12px] hover:bg-[var(--hover)]"
          style="color: var(--brand)"
          @click="openExternal"
        >
          <ExternalLink :size="12" /> 系统浏览器
        </button>
        <button
          class="flex h-7 w-7 items-center justify-center rounded-md hover:bg-[var(--hover)]"
          style="color: var(--muted)"
          @click="emit('close')"
        >
          <X :size="15" />
        </button>
      </div>
      <div class="relative flex-1" style="background: var(--bg)">
        <div
          v-if="loading"
          class="absolute inset-x-0 top-0 z-10 h-0.5 animate-pulse"
          style="background: var(--brand)"
        />
        <iframe
          :src="url"
          class="h-full w-full border-0"
          sandbox="allow-scripts allow-same-origin allow-forms allow-popups"
          @load="loading = false"
        />
      </div>
    </div>
  </div>
</template>
