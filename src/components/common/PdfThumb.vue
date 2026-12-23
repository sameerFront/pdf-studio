<script setup lang="ts">
import { onBeforeUnmount, onMounted, ref, watch } from 'vue'
import { FileText, Lock } from '@lucide/vue'
import { api, isTauri } from '@/services/api'

const props = withDefaults(
  defineProps<{
    fileId: string
    page?: number
    maxPx?: number
    password?: string
    rotate?: number
    alt?: string
  }>(),
  {
    page: 1,
    maxPx: 220,
    password: undefined,
    rotate: 0,
    alt: '',
  },
)
const url = ref<string | null>(null)
const failed = ref<string | null>(null)
const root = ref<HTMLElement | null>(null)
const seen = ref(false)
let observer: IntersectionObserver | null = null

async function load() {
  if (!seen.value) return
  if (url.value) URL.revokeObjectURL(url.value)
  url.value = null
  failed.value = null
  if (!isTauri()) return
  try {
    const blob = await api.getPdfThumbnail(props.fileId, props.page, props.maxPx, props.password)
    url.value = URL.createObjectURL(blob)
  } catch (e) {
    failed.value = (e as { code?: string })?.code ?? 'ERR'
  }
}
watch(() => [props.fileId, props.page, props.password], load)
onMounted(() => {
  if (!root.value) return
  // Lazy: only render thumbnails that come near the viewport (large documents).
  observer = new IntersectionObserver(
    (e) => {
      if (e.some((x) => x.isIntersecting) && !seen.value) {
        seen.value = true
        void load()
      }
    },
    { rootMargin: '400px' },
  )
  observer.observe(root.value)
})
onBeforeUnmount(() => {
  observer?.disconnect()
  if (url.value) URL.revokeObjectURL(url.value)
})
</script>

<template>
  <div ref="root" class="flex items-center justify-center overflow-hidden bg-white">
    <img
      v-if="url"
      :src="url"
      :alt="alt"
      class="max-h-full max-w-full object-contain shadow-sm transition-transform"
      :style="{ transform: `rotate(${rotate}deg)` }"
    />
    <Lock
      v-else-if="failed === 'PASSWORD_REQUIRED' || failed === 'INVALID_PASSWORD'"
      class="size-6 text-muted"
    />
    <FileText v-else class="size-6 text-muted" />
  </div>
</template>
