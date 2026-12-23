<script setup lang="ts">
import { computed, onMounted, ref } from 'vue'
import { useI18n } from 'vue-i18n'
import { useRouter } from 'vue-router'
import { FileText, FolderOpen, Search, ShieldCheck } from '@lucide/vue'
import Input from '@/components/ui/Input.vue'
import Button from '@/components/ui/Button.vue'
import ToolCard from '@/components/common/ToolCard.vue'
import { CATEGORIES, POPULAR, TOOLS } from '@/tools/registry'
import { useToolsStore } from '@/stores/tools'
import { useSettingsStore } from '@/stores/settings'
import { useViewerStore } from '@/stores/viewer'
import { api, isTauri } from '@/services/api'
import { searchTools } from '@/tools/search'
import type { RecentFile } from '@/types/contracts'

const { t } = useI18n()
const router = useRouter()
const tools = useToolsStore()
const settings = useSettingsStore()
const viewer = useViewerStore()
const q = ref('')
const recent = ref<RecentFile[]>([])
const results = computed(() => (q.value.trim() ? searchTools(q.value, t) : []))
const popular = computed(() => POPULAR.map((id) => TOOLS.find((x) => x.id === id)).filter((x) => !!x))

onMounted(async () => {
  if (isTauri() && settings.settings.recentEnabled) recent.value = await api.listRecentFiles()
})

async function openRecent(r: RecentFile) {
  const f = await api.openRecentFile(r.index)
  viewer.openFile(f)
  router.push('/viewer')
}
</script>

<template>
  <div class="mx-auto max-w-6xl space-y-8 p-6">
    <section class="space-y-3">
      <h1 class="text-2xl font-semibold">{{ t('app.name') }}</h1>
      <div class="relative max-w-xl">
        <Search class="pointer-events-none absolute start-3 top-2.5 size-4 text-muted" />
        <Input
          v-model="q"
          class="ps-9"
          :placeholder="t('home.searchPlaceholder')"
          :aria-label="t('home.searchPlaceholder')"
          data-testid="home-search"
        />
      </div>
      <p class="flex items-center gap-2 text-sm text-muted">
        <ShieldCheck class="size-4 text-success" />{{ t('app.privacy') }}
      </p>
    </section>
    <section
      v-if="results.length"
      class="grid gap-3 sm:grid-cols-2 xl:grid-cols-3"
      data-testid="search-results"
    >
      <ToolCard v-for="tool in results" :key="tool.id" :tool="tool" />
    </section>
    <template v-else>
      <section class="space-y-3">
        <h2 class="text-sm font-semibold uppercase tracking-wide text-muted">{{ t('home.favorites') }}</h2>
        <div v-if="tools.favoriteTools.length" class="grid gap-3 sm:grid-cols-2 xl:grid-cols-3">
          <ToolCard v-for="tool in tools.favoriteTools" :key="tool!.id" :tool="tool!" />
        </div>
        <p v-else class="text-sm text-muted">{{ t('home.noFavorites') }}</p>
      </section>
      <section class="space-y-3">
        <h2 class="text-sm font-semibold uppercase tracking-wide text-muted">{{ t('home.popular') }}</h2>
        <div class="grid gap-3 sm:grid-cols-2 xl:grid-cols-4">
          <ToolCard v-for="tool in popular" :key="tool!.id" :tool="tool!" />
        </div>
      </section>
      <section class="grid gap-6 lg:grid-cols-[1fr_320px]">
        <div class="space-y-3">
          <h2 class="text-sm font-semibold uppercase tracking-wide text-muted">{{ t('nav.allTools') }}</h2>
          <div class="flex flex-wrap gap-2">
            <RouterLink
              v-for="c in CATEGORIES"
              :key="c"
              :to="{ path: '/tools', query: { category: c } }"
              class="rounded-full border border-border bg-surface px-3 py-1 text-sm hover:border-primary"
            >
              {{ t(`categories.${c}`) }}
            </RouterLink>
          </div>
        </div>
        <div class="space-y-3">
          <h2 class="text-sm font-semibold uppercase tracking-wide text-muted">{{ t('home.recent') }}</h2>
          <Button variant="outline" size="sm" @click="router.push('/viewer')"
            ><FolderOpen />{{ t('home.openViewer') }}</Button
          >
          <p v-if="!settings.settings.recentEnabled" class="text-xs text-muted">{{ t('home.recentOff') }}</p>
          <ul v-else class="space-y-1">
            <li v-for="r in recent" :key="r.index">
              <button
                type="button"
                class="flex w-full items-center gap-2 rounded px-2 py-1 text-start text-sm hover:bg-surface-2 disabled:opacity-50"
                :disabled="!r.exists"
                @click="openRecent(r)"
              >
                <FileText class="size-4 text-muted" /><span class="ltr-isolate truncate">{{ r.name }}</span>
              </button>
            </li>
          </ul>
        </div>
      </section>
    </template>
  </div>
</template>
