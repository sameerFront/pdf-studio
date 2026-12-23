<script setup lang="ts">
import { onMounted, ref } from 'vue'
import { useI18n } from 'vue-i18n'
import Card from '@/components/ui/Card.vue'
import { api, isTauri } from '@/services/api'
import type { AppInfo } from '@/types/contracts'

const { t } = useI18n()
const info = ref<AppInfo | null>(null)
onMounted(async () => {
  if (isTauri()) info.value = await api.getAppInfo()
})
</script>

<template>
  <div class="mx-auto max-w-3xl space-y-4 p-6">
    <h1 class="flex items-center gap-3 text-xl font-semibold">
      <img src="/app-icon.svg" alt="" class="size-8" />{{ t('app.name') }}
    </h1>
    <Card class="p-4">
      <dl class="grid grid-cols-[auto_1fr] gap-x-6 gap-y-1 text-sm">
        <dt class="text-muted">{{ t('about.version') }}</dt>
        <dd class="ltr-isolate">{{ info?.version ?? '—' }}</dd>
        <dt class="text-muted">{{ t('about.platform') }}</dt>
        <dd class="ltr-isolate">{{ info ? `${info.platform} ${info.arch}` : '—' }}</dd>
        <dt class="text-muted">{{ t('about.data') }}</dt>
        <dd class="ltr-isolate break-all">{{ info?.dataLocation ?? '—' }}</dd>
      </dl>
    </Card>
    <Card class="space-y-2 p-4 text-sm">
      <h2 class="font-medium">{{ t('about.licenses') }}</h2>
      <p class="text-muted">{{ t('about.licensesText') }}</p>
      <p>{{ t('about.noAccount') }}</p>
      <p>{{ t('app.privacy') }}</p>
    </Card>
  </div>
</template>
