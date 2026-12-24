<script setup lang="ts">
import { computed } from 'vue'
import { useI18n } from 'vue-i18n'
import { toast } from 'vue-sonner'
import { Download, X } from '@lucide/vue'
import Button from '@/components/ui/Button.vue'
import Progress from '@/components/ui/Progress.vue'
import { api, isTauri } from '@/services/api'
import { formatBytes } from '@/lib/utils'
import { useSettingsStore } from '@/stores/settings'
import { useUpdatesStore } from '@/stores/updates'

const { t } = useI18n()
const settings = useSettingsStore()
const updates = useUpdatesStore()

const asking = computed(() => isTauri() && settings.loaded && settings.settings.updateCheck === 'ask')
const offered = computed(() => !!updates.available && (!updates.dismissed || updates.installing))
const value = computed(() => {
  const p = updates.progress
  return p && p.phase === 'download' && p.total > 0 ? Math.min(1, p.done / p.total) : null
})
const text = computed(() => {
  const p = updates.progress
  if (p?.phase === 'install') return t('updates.installing')
  const base = t('updates.downloading')
  return p && p.total > 0 ? `${base} — ${formatBytes(p.done, t)} / ${formatBytes(p.total, t)}` : base
})

async function install() {
  const err = await updates.install()
  if (!err) return
  if (err.code === 'CANCELLED') toast.message(t('updates.cancelled'))
  else toast.error(t(err.messageKey))
}
</script>

<template>
  <section
    v-if="offered"
    class="border-b border-border bg-surface px-6 py-3 text-sm"
    :aria-label="t('updates.title')"
    data-testid="update-banner"
  >
    <div class="flex flex-wrap items-center gap-2">
      <span class="flex-1 font-medium">{{
        t('updates.available', {
          version: updates.available?.version,
          current: updates.available?.currentVersion,
        })
      }}</span>
      <template v-if="updates.installing">
        <Button
          size="sm"
          variant="ghost"
          :disabled="updates.progress?.phase === 'install'"
          data-testid="update-cancel"
          @click="api.cancelUpdate()"
          ><X />{{ t('common.cancel') }}</Button
        >
      </template>
      <template v-else>
        <Button size="sm" data-testid="update-install" @click="install"
          ><Download />{{ t('updates.install') }}</Button
        >
        <Button size="sm" variant="ghost" @click="updates.dismissed = true">{{ t('updates.later') }}</Button>
      </template>
    </div>
    <div v-if="updates.installing" class="mt-2 space-y-1" data-testid="update-progress">
      <Progress :value="value" :label="text" />
      <p class="text-xs text-muted">{{ text }}</p>
    </div>
    <template v-else>
      <p
        v-if="updates.available?.notes"
        class="mt-1 max-h-24 overflow-auto whitespace-pre-line text-xs text-muted"
      >
        {{ updates.available.notes }}
      </p>
      <p class="mt-1 text-xs text-muted">{{ t('updates.restartNote') }}</p>
    </template>
  </section>
  <section
    v-else-if="asking"
    class="flex flex-wrap items-center gap-2 border-b border-border bg-surface px-6 py-3 text-sm"
    :aria-label="t('updates.title')"
    data-testid="update-consent"
  >
    <div class="min-w-60 flex-1">
      <p class="font-medium">{{ t('updates.askTitle') }}</p>
      <p class="text-xs text-muted">{{ t('updates.askText') }}</p>
    </div>
    <Button size="sm" data-testid="update-consent-yes" @click="updates.answer(true)">{{
      t('updates.askYes')
    }}</Button>
    <Button size="sm" variant="ghost" data-testid="update-consent-no" @click="updates.answer(false)">{{
      t('updates.askNo')
    }}</Button>
  </section>
</template>
