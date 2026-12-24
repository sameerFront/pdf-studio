import { defineStore } from 'pinia'
import { ref, watch } from 'vue'
import { api, isTauri } from '@/services/api'
import { applyLocale } from '@/i18n'
import type { Settings } from '@/types/contracts'

const defaults: Settings = {
  language: 'en',
  theme: 'system',
  collisionPolicy: 'rename',
  historyEnabled: false,
  recentEnabled: false,
  concurrency: 2,
  ocrLanguages: 'eng+ara',
  ocrDpi: 300,
  defaultOutputFolder: null,
  tesseractPath: null,
  libreofficePath: null,
  reducedMotion: false,
  updateCheck: 'ask',
}

export const useSettingsStore = defineStore('settings', () => {
  const settings = ref<Settings>({ ...defaults })
  const loaded = ref(false)
  const media = typeof window !== 'undefined' ? window.matchMedia('(prefers-color-scheme: dark)') : null

  function applyTheme() {
    const theme = settings.value.theme
    const dark = theme === 'dark' || (theme === 'system' && !!media?.matches)
    const root = document.documentElement
    root.classList.toggle('dark', dark)
    root.classList.toggle('theme-pink', theme === 'pink')
    root.classList.toggle('theme-blue', theme === 'blue')
    root.style.colorScheme = dark ? 'dark' : 'light'
    document.documentElement.classList.toggle('reduce-motion', settings.value.reducedMotion)
  }
  media?.addEventListener('change', applyTheme)

  async function load() {
    if (isTauri()) settings.value = await api.getSettings()
    applyLocale(settings.value.language)
    applyTheme()
    loaded.value = true
  }

  async function update(patch: Partial<Settings>) {
    const next = { ...settings.value, ...patch }
    settings.value = isTauri() ? await api.updateSettings(next) : next
  }

  async function chooseDefaultFolder(clear: boolean) {
    settings.value = await api.chooseDefaultOutputFolder(clear)
  }

  watch(
    () => [settings.value.language, settings.value.theme, settings.value.reducedMotion],
    () => {
      applyLocale(settings.value.language)
      applyTheme()
    },
  )

  return { settings, loaded, load, update, chooseDefaultFolder }
})
