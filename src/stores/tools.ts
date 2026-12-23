import { defineStore } from 'pinia'
import { computed, ref } from 'vue'
import { api, isTauri } from '@/services/api'
import { TOOLS } from '@/tools/registry'
import type { ToolAvailability } from '@/types/contracts'

export const useToolsStore = defineStore('tools', () => {
  const availability = ref<Record<string, ToolAvailability>>({})
  const favorites = ref<string[]>([])
  const loaded = ref(false)

  async function load() {
    if (!isTauri()) {
      loaded.value = true
      return
    }
    const [av, fav] = await Promise.all([api.toolAvailability(), api.listFavorites()])
    availability.value = Object.fromEntries(av.map((a) => [a.id, a]))
    favorites.value = fav
    loaded.value = true
  }

  function isAvailable(id: string): boolean {
    return availability.value[id]?.available === true
  }

  function reasonKey(id: string): string | null {
    const a = availability.value[id]
    if (!a) return loaded.value ? 'availability.unavailable' : null
    return a.available ? null : a.reasonKey
  }

  async function toggleFavorite(id: string) {
    const next = favorites.value.includes(id)
      ? favorites.value.filter((f) => f !== id)
      : [...favorites.value, id]
    favorites.value = isTauri() ? await api.setFavorites(next) : next
  }

  const favoriteTools = computed(() =>
    favorites.value.map((id) => TOOLS.find((t) => t.id === id)).filter((t) => !!t),
  )

  return { availability, favorites, favoriteTools, loaded, load, isAvailable, reasonKey, toggleFavorite }
})
