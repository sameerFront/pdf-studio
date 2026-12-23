<script setup lang="ts">
import { computed, onMounted, ref } from 'vue'
import { useI18n } from 'vue-i18n'
import { toast } from 'vue-sonner'
import { Download, RefreshCw, Trash2, X } from '@lucide/vue'
import Button from '@/components/ui/Button.vue'
import Badge from '@/components/ui/Badge.vue'
import Dialog from '@/components/ui/Dialog.vue'
import Progress from '@/components/ui/Progress.vue'
import { api, isTauri, toAppError } from '@/services/api'
import { formatBytes } from '@/lib/utils'
import { useToolsStore } from '@/stores/tools'
import type { EngineInfo, InstallPlan, InstallProgress } from '@/types/contracts'

const { t } = useI18n()
const tools = useToolsStore()
const engines = ref<EngineInfo[]>([])
const plans = ref<InstallPlan[]>([])
const loading = ref(false)
const bytes = (n: number) => formatBytes(n, t)

async function load() {
  if (!isTauri()) return
  loading.value = true
  try {
    ;[engines.value, plans.value] = await Promise.all([api.listEngines(), api.engineInstallPlans()])
    await tools.load()
  } finally {
    loading.value = false
  }
}
onMounted(load)

const planFor = (id: string) => plans.value.find((p) => p.engine === id)

async function choose(id: 'tesseract' | 'libreoffice') {
  try {
    if (await api.chooseEnginePath(id)) await load()
  } catch (e) {
    toast.error(t(toAppError(e).messageKey))
  }
}
const tone = (s: EngineInfo['status']) =>
  s === 'available'
    ? 'success'
    : s === 'missing'
      ? 'neutral'
      : s === 'disabled_by_license'
        ? 'warning'
        : 'danger'

// --- install / remove ------------------------------------------------------------
const confirmPlan = ref<InstallPlan | null>(null)
const confirmOpen = computed({
  get: () => !!confirmPlan.value,
  set: (v) => {
    if (!v) confirmPlan.value = null
  },
})
const removePlan = ref<InstallPlan | null>(null)
const removeOpen = computed({
  get: () => !!removePlan.value,
  set: (v) => {
    if (!v) removePlan.value = null
  },
})
const installing = ref<InstallPlan['engine'] | null>(null)
const progress = ref<InstallProgress | null>(null)
const cancelling = ref(false)
const removing = ref<string | null>(null)

const progressValue = computed(() => {
  const p = progress.value
  if (!p || p.total <= 0 || p.phase === 'install') return null
  return Math.min(1, p.done / p.total)
})
const progressText = computed(() => {
  const p = progress.value
  if (!p) return t('engines.install.starting')
  const base = t(`engines.install.phase.${p.phase}`, { item: p.item })
  return p.phase === 'download' && p.total > 0 ? `${base} — ${bytes(p.done)} / ${bytes(p.total)}` : base
})

async function startInstall() {
  const plan = confirmPlan.value
  if (!plan) return
  confirmPlan.value = null
  installing.value = plan.engine
  progress.value = null
  cancelling.value = false
  try {
    await api.installEngine(plan.engine, (p) => (progress.value = p))
    toast.success(t('engines.install.done', { name: engineName(plan.engine) }))
  } catch (e) {
    const err = toAppError(e)
    if (err.code === 'CANCELLED') toast.message(t('engines.install.cancelled'))
    else toast.error(t(err.messageKey), { description: err.detail ?? undefined })
  } finally {
    installing.value = null
    progress.value = null
    await load()
  }
}

async function cancelInstall() {
  cancelling.value = true
  await api.cancelEngineInstall()
}

async function confirmRemove() {
  const plan = removePlan.value
  if (!plan) return
  removePlan.value = null
  removing.value = plan.engine
  try {
    await api.removeEngine(plan.engine)
    toast.success(t('engines.remove.done', { name: engineName(plan.engine) }))
  } catch (e) {
    const err = toAppError(e)
    toast.error(t(err.messageKey), { description: err.detail ?? undefined })
  } finally {
    removing.value = null
    await load()
  }
}

const engineName = (id: string) => engines.value.find((e) => e.id === id)?.name ?? id
</script>

<template>
  <div class="mx-auto max-w-4xl space-y-4 p-6">
    <div class="flex items-center gap-3">
      <h1 class="flex-1 text-xl font-semibold">{{ t('engines.title') }}</h1>
      <Button size="sm" variant="outline" :disabled="loading || !!installing" @click="load"
        ><RefreshCw :class="loading && 'animate-spin'" />{{ t('common.refresh') }}</Button
      >
    </div>
    <p class="text-sm text-muted">{{ t('engines.intro') }}</p>
    <ul class="space-y-2">
      <li
        v-for="e in engines"
        :key="e.id"
        class="rounded-lg border border-border bg-surface p-4"
        :data-engine="e.id"
      >
        <div class="flex flex-wrap items-center gap-2">
          <span class="font-medium">{{ e.name }}</span>
          <Badge :tone="tone(e.status)">{{ t(`engines.status.${e.status}`) }}</Badge>
          <Badge>{{ e.bundled ? t('engines.bundled') : t('engines.external') }}</Badge>
          <span class="flex-1" />
          <Button
            v-if="planFor(e.id)?.installable"
            size="sm"
            :disabled="!!installing || !!removing"
            :data-testid="`install-${e.id}`"
            @click="confirmPlan = planFor(e.id)!"
            ><Download />{{ t('engines.install.button') }}</Button
          >
          <Button
            v-if="planFor(e.id)?.removable && !planFor(e.id)?.installable"
            size="sm"
            variant="outline"
            :disabled="!!installing || !!removing"
            :data-testid="`remove-${e.id}`"
            @click="removePlan = planFor(e.id)!"
            ><Trash2 />{{ t('engines.remove.button') }}</Button
          >
          <Button
            v-if="e.id === 'tesseract' || e.id === 'libreoffice'"
            size="sm"
            variant="outline"
            :disabled="!!installing"
            @click="choose(e.id as 'tesseract' | 'libreoffice')"
            >{{ t('engines.choose') }}</Button
          >
        </div>
        <div v-if="installing === e.id" class="mt-3 space-y-1.5" data-testid="install-progress">
          <Progress :value="progressValue" :label="progressText" />
          <div class="flex items-center gap-2 text-xs">
            <span class="ltr-isolate flex-1 text-muted">{{ progressText }}</span>
            <Button size="sm" variant="ghost" :disabled="cancelling" @click="cancelInstall"
              ><X />{{ t('common.cancel') }}</Button
            >
          </div>
          <p v-if="planFor(e.id)?.mayPrompt" class="text-xs text-warning">
            {{ t('engines.install.uacHint') }}
          </p>
        </div>
        <p v-if="removing === e.id" class="mt-2 text-xs text-muted">{{ t('engines.remove.running') }}</p>
        <dl class="mt-2 grid grid-cols-[auto_1fr] gap-x-4 gap-y-0.5 text-xs">
          <dt class="text-muted">{{ t('engines.version') }}</dt>
          <dd class="ltr-isolate">{{ e.version ?? '—' }}</dd>
          <dt class="text-muted">{{ t('engines.license') }}</dt>
          <dd class="ltr-isolate">{{ e.license }}</dd>
          <template v-if="e.location">
            <dt class="text-muted">{{ t('engines.location') }}</dt>
            <dd class="ltr-isolate truncate">{{ e.location }}</dd>
          </template>
        </dl>
        <p v-if="e.detail" class="ltr-isolate mt-1 text-xs text-muted">{{ e.detail }}</p>
        <p
          v-if="
            e.status !== 'available' && ['tesseract', 'libreoffice', 'verapdf', 'ghostscript'].includes(e.id)
          "
          class="mt-2 rounded-md bg-surface-2 p-2 text-xs"
        >
          {{ t(`engines.installHelp.${e.id}`) }}
        </p>
      </li>
    </ul>

    <Dialog
      v-model:open="confirmOpen"
      :title="t('engines.install.confirmTitle', { name: engineName(confirmPlan?.engine ?? '') })"
      :description="t('engines.install.confirmText')"
      :close-label="t('common.close')"
    >
      <div v-if="confirmPlan" class="space-y-3 text-sm" data-testid="install-confirm">
        <ul class="space-y-1 text-xs">
          <li v-for="i in confirmPlan.items" :key="i.name" class="flex gap-2">
            <span class="ltr-isolate flex-1 truncate">{{ i.name }}</span>
            <span class="ltr-isolate text-muted">{{ i.host }}</span>
            <span class="ltr-isolate">{{ bytes(i.bytes) }}</span>
          </li>
        </ul>
        <dl class="grid grid-cols-[auto_1fr] gap-x-3 gap-y-0.5 text-xs">
          <dt class="text-muted">{{ t('engines.install.download') }}</dt>
          <dd class="ltr-isolate">{{ bytes(confirmPlan.downloadBytes) }}</dd>
          <dt class="text-muted">{{ t('engines.install.disk') }}</dt>
          <dd class="ltr-isolate">{{ bytes(confirmPlan.diskBytes) }}</dd>
          <dt class="text-muted">{{ t('engines.install.folder') }}</dt>
          <dd class="ltr-isolate break-all">{{ confirmPlan.target }}</dd>
          <dt class="text-muted">{{ t('engines.license') }}</dt>
          <dd class="ltr-isolate">{{ [...new Set(confirmPlan.items.map((i) => i.license))].join(', ') }}</dd>
        </dl>
        <p class="text-xs text-muted">{{ t('engines.install.verified') }}</p>
        <p v-if="confirmPlan.mayPrompt" class="text-xs text-warning">{{ t('engines.install.uacHint') }}</p>
        <div class="flex justify-end gap-2">
          <Button variant="outline" @click="confirmPlan = null">{{ t('common.cancel') }}</Button>
          <Button data-testid="install-start" @click="startInstall"
            ><Download />{{ t('engines.install.start') }}</Button
          >
        </div>
      </div>
    </Dialog>

    <Dialog
      v-model:open="removeOpen"
      :title="t('engines.remove.confirmTitle', { name: engineName(removePlan?.engine ?? '') })"
      :description="t('engines.remove.confirmText', { folder: removePlan?.target ?? '' })"
      :close-label="t('common.close')"
    >
      <div class="flex justify-end gap-2">
        <Button variant="outline" @click="removePlan = null">{{ t('common.cancel') }}</Button>
        <Button variant="danger" data-testid="remove-confirm" @click="confirmRemove"
          ><Trash2 />{{ t('engines.remove.button') }}</Button
        >
      </div>
    </Dialog>
  </div>
</template>
