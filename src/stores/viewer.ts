import { defineStore } from 'pinia'
import { ref } from 'vue'
import type { FileRef } from '@/types/contracts'

export interface ViewerTab {
  key: string
  file: FileRef
}

/** Open viewer tabs (file grants only; document bytes live in the viewer component). */
export const useViewerStore = defineStore('viewer', () => {
  const tabs = ref<ViewerTab[]>([])
  const active = ref<string | null>(null)

  function openFile(file: FileRef) {
    const existing = tabs.value.find((t) => t.file.id === file.id)
    if (existing) {
      active.value = existing.key
      return
    }
    const key = `${file.id}-${Date.now()}`
    tabs.value.push({ key, file })
    active.value = key
  }

  function close(key: string) {
    const i = tabs.value.findIndex((t) => t.key === key)
    if (i < 0) return
    tabs.value.splice(i, 1)
    if (active.value === key) active.value = tabs.value[Math.max(0, i - 1)]?.key ?? null
  }

  return { tabs, active, openFile, close }
})
