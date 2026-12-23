<script setup lang="ts">
import { computed, onMounted, ref } from 'vue'
import { useI18n } from 'vue-i18n'
import { toast } from 'vue-sonner'
import { ExternalLink, FolderOpen, Trash2 } from '@lucide/vue'
import Button from '@/components/ui/Button.vue'
import Input from '@/components/ui/Input.vue'
import Badge from '@/components/ui/Badge.vue'
import { api, isTauri, toAppError } from '@/services/api'
import { useSettingsStore } from '@/stores/settings'
import type { HistoryEntry } from '@/types/contracts'

const { t } = useI18n()
const settings = useSettingsStore()
const entries = ref<HistoryEntry[]>([])
const q = ref('')
const filtered = computed(() => {
  const s = q.value.trim().toLocaleLowerCase()
  if (!s) return entries.value
  return entries.value.filter((e) =>
    [t(`tools.${e.toolId}.name`), ...e.inputs, ...e.outputs.map((o) => o.name)]
      .join(' ')
      .toLocaleLowerCase()
      .includes(s),
  )
})

async function load() {
  if (isTauri()) entries.value = await api.listHistory()
}
onMounted(load)

async function clear() {
  await api.clearHistory()
  await load()
  toast.success(t('history.cleared'))
}
async function open(e: HistoryEntry, i: number, reveal: boolean) {
  try {
    await api.openHistoryOutput(e.id, i, reveal)
  } catch (err) {
    toast.error(t(toAppError(err).messageKey))
  }
}
</script>

<template>
  <div class="mx-auto max-w-4xl space-y-4 p-6">
    <div class="flex items-center gap-3">
      <h1 class="flex-1 text-xl font-semibold">{{ t('history.title') }}</h1>
      <Button variant="outline" size="sm" :disabled="!entries.length" @click="clear"
        ><Trash2 />{{ t('history.clear') }}</Button
      >
    </div>
    <p v-if="!settings.settings.historyEnabled" class="rounded-md bg-surface-2 p-3 text-sm text-muted">
      {{ t('history.off') }}
    </p>
    <Input v-model="q" :placeholder="t('history.search')" :aria-label="t('history.search')" />
    <p v-if="!filtered.length" class="text-sm text-muted">{{ t('history.empty') }}</p>
    <ul class="space-y-2">
      <li v-for="e in filtered" :key="e.id" class="rounded-lg border border-border bg-surface p-3">
        <div class="flex items-center gap-2">
          <span class="font-medium">{{ t(`tools.${e.toolId}.name`) }}</span>
          <Badge :tone="e.status === 'completed' ? 'success' : 'danger'">{{ t(`jobs.${e.status}`) }}</Badge>
          <span class="flex-1" />
          <span class="ltr-isolate text-xs text-muted">{{ e.createdAt }}</span>
        </div>
        <div v-if="e.inputs.length" class="ltr-isolate mt-1 truncate text-xs text-muted">
          {{ e.inputs.join(', ') }}
        </div>
        <ul class="mt-2 space-y-1">
          <li v-for="(o, i) in e.outputs" :key="i" class="flex items-center gap-2 text-sm">
            <span class="ltr-isolate flex-1 truncate">{{ o.name }}</span>
            <span v-if="!o.exists" class="text-xs text-muted">{{ t('history.missing') }}</span>
            <template v-else>
              <Button size="icon-sm" variant="ghost" :aria-label="t('common.open')" @click="open(e, i, false)"
                ><ExternalLink
              /></Button>
              <Button
                size="icon-sm"
                variant="ghost"
                :aria-label="t('common.openFolder')"
                @click="open(e, i, true)"
                ><FolderOpen
              /></Button>
            </template>
          </li>
        </ul>
      </li>
    </ul>
  </div>
</template>
