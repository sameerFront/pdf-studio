import { defineStore } from 'pinia'
import { onBeforeUnmount, onMounted, shallowRef } from 'vue'
import type { FileRef } from '@/types/contracts'

type Handler = (files: FileRef[]) => void

/** Routes native file drops (granted in Rust) to the screen that is currently active. */
export const useDropStore = defineStore('drop', () => {
  const handlers = shallowRef<Handler[]>([])
  function push(h: Handler) {
    handlers.value = [...handlers.value, h]
  }
  function pop(h: Handler) {
    handlers.value = handlers.value.filter((x) => x !== h)
  }
  function dispatch(files: FileRef[]): boolean {
    const h = handlers.value[handlers.value.length - 1]
    if (!h) return false
    h(files)
    return true
  }
  return { push, pop, dispatch }
})

export function useDropTarget(h: Handler) {
  const store = useDropStore()
  onMounted(() => store.push(h))
  onBeforeUnmount(() => store.pop(h))
}
