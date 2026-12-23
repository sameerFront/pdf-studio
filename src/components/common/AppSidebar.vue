<script setup lang="ts">
import { computed } from 'vue'
import { useI18n } from 'vue-i18n'
import { Activity, BookOpen, Cpu, History, Home, Info, LayoutGrid, Settings } from '@lucide/vue'
import { useJobsStore } from '@/stores/jobs'

const { t } = useI18n()
const jobs = useJobsStore()
const items = computed(() => [
  { to: '/', label: t('nav.home'), icon: Home },
  { to: '/tools', label: t('nav.allTools'), icon: LayoutGrid },
  { to: '/viewer', label: t('nav.viewer'), icon: BookOpen },
  { to: '/jobs', label: t('nav.jobs'), icon: Activity, badge: jobs.active.length || undefined },
  { to: '/history', label: t('nav.history'), icon: History },
  { to: '/engines', label: t('nav.engines'), icon: Cpu },
  { to: '/settings', label: t('nav.settings'), icon: Settings },
  { to: '/about', label: t('nav.about'), icon: Info },
])
</script>

<template>
  <nav
    class="flex h-full w-[220px] shrink-0 flex-col border-e border-border bg-surface"
    :aria-label="t('app.name')"
  >
    <div class="flex items-center gap-2 px-4 py-4">
      <img src="/app-icon.svg" alt="" class="size-7" />
      <div>
        <div class="text-sm font-semibold">{{ t('app.name') }}</div>
        <div class="text-xs text-muted">{{ t('app.tagline') }}</div>
      </div>
    </div>
    <ul class="flex-1 space-y-0.5 px-2">
      <li v-for="item in items" :key="item.to">
        <RouterLink
          :to="item.to"
          class="flex items-center gap-3 rounded-md px-3 py-2 text-sm text-foreground hover:bg-surface-2"
          active-class="bg-primary-soft text-primary font-medium"
          :exact-active-class="item.to === '/' ? 'bg-primary-soft text-primary font-medium' : undefined"
        >
          <component :is="item.icon" class="size-4" aria-hidden="true" />
          <span class="flex-1">{{ item.label }}</span>
          <span v-if="item.badge" class="rounded-full bg-primary px-1.5 text-xs text-primary-foreground">{{
            item.badge
          }}</span>
        </RouterLink>
      </li>
    </ul>
    <p class="px-4 py-3 text-xs leading-relaxed text-muted">{{ t('app.privacy') }}</p>
  </nav>
</template>
