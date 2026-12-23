<script setup lang="ts">
import { computed } from 'vue'
import { useI18n } from 'vue-i18n'
import {
  CheckCircle2,
  CircleX,
  ExternalLink,
  FolderOpen,
  Eye,
  Ban,
  RotateCcw,
  TriangleAlert,
} from '@lucide/vue'
import { useRouter } from 'vue-router'
import Button from '@/components/ui/Button.vue'
import Progress from '@/components/ui/Progress.vue'
import { api } from '@/services/api'
import { useJobsStore } from '@/stores/jobs'
import { useViewerStore } from '@/stores/viewer'
import type { JobEvent } from '@/types/contracts'
import { formatBytes } from '@/lib/utils'

const props = defineProps<{ job: JobEvent }>()
const emit = defineEmits<{ retry: [] }>()
const { t } = useI18n()
const jobs = useJobsStore()
const viewer = useViewerStore()
const router = useRouter()
const terminal = computed(() => ['completed', 'failed', 'cancelled'].includes(props.job.status))
const report = computed(
  () =>
    props.job.report as {
      inputBytes?: number
      outputBytes?: number
      imagesRecompressed?: number
      paragraphs?: number
      tables?: number
      images?: number
      sheets?: number
      slides?: number
    } | null,
)

async function openInViewer(index: number) {
  const f = await api.grantResult(props.job.jobId, index)
  viewer.openFile(f)
  router.push('/viewer')
}
</script>

<template>
  <section
    class="space-y-3 rounded-lg border border-border bg-surface p-4"
    aria-live="polite"
    :data-status="job.status"
    data-testid="job-progress"
  >
    <div class="flex items-center gap-2">
      <CheckCircle2 v-if="job.status === 'completed'" class="size-5 text-success" />
      <CircleX v-else-if="job.status === 'failed'" class="size-5 text-danger" />
      <Ban v-else-if="job.status === 'cancelled'" class="size-5 text-muted" />
      <span class="text-sm font-medium">{{
        jobs.cancelRequested[job.jobId] && !terminal ? t('jobs.cancelRequested') : t(`jobs.${job.status}`)
      }}</span>
      <span
        v-if="job.completedUnits !== null && job.totalUnits && !terminal"
        class="ltr-isolate text-xs text-muted"
      >
        {{ t('jobs.units', { done: job.completedUnits, total: job.totalUnits }) }}
      </span>
      <div class="flex-1" />
      <Button
        v-if="!terminal"
        size="sm"
        variant="outline"
        :disabled="jobs.cancelRequested[job.jobId]"
        @click="jobs.cancel(job.jobId)"
        >{{ t('jobs.cancel') }}</Button
      >
    </div>
    <Progress v-if="!terminal" :value="job.progress" :label="t(`jobs.${job.status}`)" />
    <div
      v-if="job.status === 'failed' && job.error"
      class="rounded-md bg-danger-soft p-3 text-sm text-danger"
      role="alert"
    >
      <div class="font-medium">{{ t(job.error.messageKey) }}</div>
      <div v-if="job.error.detail" class="ltr-isolate mt-1 text-xs opacity-80">{{ job.error.detail }}</div>
    </div>
    <div v-if="report?.inputBytes" class="text-sm">
      <span class="ltr-isolate">{{
        t('jobs.sizeReport', {
          before: formatBytes(report.inputBytes, t),
          after: formatBytes(report.outputBytes ?? 0, t),
        })
      }}</span>
      <span v-if="report.imagesRecompressed" class="text-muted">
        · {{ t('jobs.imagesRecompressed', { n: report.imagesRecompressed }) }}</span
      >
    </div>
    <div
      v-if="report && report.paragraphs !== undefined"
      class="text-sm text-muted"
      data-testid="reconstruct-report"
    >
      {{
        t('jobs.reconstructReport', {
          paragraphs: report.paragraphs,
          tables: report.tables ?? 0,
          images: report.images ?? 0,
        })
      }}
      <span v-if="report.sheets"> · {{ t('jobs.sheets', { n: report.sheets }) }}</span>
      <span v-if="report.slides"> · {{ t('jobs.slides', { n: report.slides }) }}</span>
    </div>
    <div v-if="job.warnings.length" class="rounded-md bg-warning-soft p-3 text-xs text-warning">
      <div class="mb-1 flex items-center gap-1 font-medium">
        <TriangleAlert class="size-3.5" />{{ t('jobs.warnings') }}
      </div>
      <ul class="list-disc space-y-0.5 ps-4">
        <li v-for="(w, i) in job.warnings.slice(0, 8)" :key="i" class="ltr-isolate">{{ w }}</li>
      </ul>
    </div>
    <div v-if="job.outputs.length" class="space-y-1">
      <div class="text-xs font-medium text-muted">
        {{ job.status === 'completed' ? t('jobs.outputs') : t('jobs.partialOutputs') }}
      </div>
      <ul class="max-h-56 space-y-1 overflow-auto">
        <li
          v-for="o in job.outputs"
          :key="o.index"
          class="flex items-center gap-2 rounded-md bg-surface-2 px-2 py-1.5 text-sm"
        >
          <span class="ltr-isolate min-w-0 flex-1 truncate" :title="o.name">{{ o.name }}</span>
          <span class="text-xs text-muted">{{ formatBytes(o.sizeBytes, t) }}</span>
          <template v-if="job.status === 'completed'">
            <Button
              v-if="o.name.toLowerCase().endsWith('.pdf')"
              size="icon-sm"
              variant="ghost"
              :aria-label="t('common.openInViewer')"
              @click="openInViewer(o.index)"
              ><Eye
            /></Button>
            <Button
              size="icon-sm"
              variant="ghost"
              :aria-label="t('common.open')"
              data-testid="open-result"
              @click="api.openResult(job.jobId, o.index)"
              ><ExternalLink
            /></Button>
            <Button
              size="icon-sm"
              variant="ghost"
              :aria-label="t('common.openFolder')"
              @click="api.revealResult(job.jobId, o.index)"
              ><FolderOpen
            /></Button>
          </template>
        </li>
      </ul>
    </div>
    <Button v-if="job.status === 'failed' && job.retryable" size="sm" variant="outline" @click="emit('retry')"
      ><RotateCcw />{{ t('common.retry') }}</Button
    >
  </section>
</template>
