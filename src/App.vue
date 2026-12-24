<script setup lang="ts">
import { onBeforeUnmount, onMounted } from 'vue'
import { useI18n } from 'vue-i18n'
import { useRouter } from 'vue-router'
import { Toaster } from 'vue-sonner'
import 'vue-sonner/style.css'
import AppSidebar from '@/components/common/AppSidebar.vue'
import UpdateBanner from '@/components/common/UpdateBanner.vue'
import { api, isTauri } from '@/services/api'
import { useSettingsStore } from '@/stores/settings'
import { useToolsStore } from '@/stores/tools'
import { useDropStore } from '@/stores/drop'
import { useViewerStore } from '@/stores/viewer'
import { useUpdatesStore } from '@/stores/updates'

const { t } = useI18n()
const settings = useSettingsStore()
const tools = useToolsStore()
const drop = useDropStore()
const viewer = useViewerStore()
const updates = useUpdatesStore()
const router = useRouter()
let unlisten: (() => void) | null = null

onMounted(async () => {
  await settings.load()
  await tools.load()
  if (isTauri()) {
    unlisten = await api.onFilesDropped((files) => {
      // Without an active drop target, dropped PDFs open in the viewer.
      if (!drop.dispatch(files)) {
        const pdfs = files.filter((f) => f.extension === 'pdf')
        pdfs.forEach((f) => viewer.openFile(f))
        if (pdfs.length) router.push('/viewer')
      }
    })
    void updates.checkOnStart()
  }
})
onBeforeUnmount(() => unlisten?.())
</script>

<template>
  <a
    href="#main"
    class="sr-only z-50 rounded bg-primary px-3 py-2 text-primary-foreground focus:not-sr-only focus:absolute focus:start-2 focus:top-2"
  >
    {{ t('nav.skipToContent') }}
  </a>
  <div class="flex h-full overflow-hidden">
    <AppSidebar class="print:hidden" />
    <div class="flex min-w-0 flex-1 flex-col">
      <UpdateBanner class="print:hidden" />
      <main id="main" class="min-h-0 min-w-0 flex-1 overflow-auto" tabindex="-1">
        <RouterView />
      </main>
    </div>
  </div>
  <Toaster
    :position="settings.settings.language === 'ar' ? 'bottom-left' : 'bottom-right'"
    rich-colors
    close-button
    :dir="settings.settings.language === 'ar' ? 'rtl' : 'ltr'"
  />
</template>
