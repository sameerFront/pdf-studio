import { defineStore } from 'pinia'
import { ref } from 'vue'
import { api, isTauri, toAppError } from '@/services/api'
import { useSettingsStore } from '@/stores/settings'
import type { AppError, UpdateInfo, UpdateProgress } from '@/types/contracts'

export const useUpdatesStore = defineStore('updates', () => {
  const settings = useSettingsStore()
  const available = ref<UpdateInfo | null>(null)
  const dismissed = ref(false)
  const checking = ref(false)
  const installing = ref(false)
  const progress = ref<UpdateProgress | null>(null)

  /** Throws an AppError when the check fails. */
  async function check() {
    if (!isTauri() || checking.value || installing.value) return available.value
    checking.value = true
    try {
      available.value = await api.checkUpdate()
      dismissed.value = false
      return available.value
    } finally {
      checking.value = false
    }
  }

  /** At start-up: only with the user's consent, and silent when offline. */
  async function checkOnStart() {
    if (settings.settings.updateCheck !== 'on') return
    try {
      await check()
    } catch {
      // The app works without updates; "Check now" in Settings shows the reason.
    }
  }

  async function answer(yes: boolean) {
    await settings.update({ updateCheck: yes ? 'on' : 'off' })
    if (yes) await checkOnStart()
  }

  /** Resolves only when the installation did not start; otherwise the app closes. */
  async function install(): Promise<AppError | null> {
    installing.value = true
    progress.value = null
    try {
      await api.installUpdate((p) => (progress.value = p))
      return null
    } catch (e) {
      return toAppError(e)
    } finally {
      installing.value = false
      progress.value = null
    }
  }

  return { available, dismissed, checking, installing, progress, check, checkOnStart, answer, install }
})
