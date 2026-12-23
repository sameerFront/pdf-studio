<script setup lang="ts">
import { computed, ref, shallowRef, watch } from 'vue'
import { useI18n } from 'vue-i18n'
import { toast } from 'vue-sonner'
import { GitCompare } from '@lucide/vue'
import Button from '@/components/ui/Button.vue'
import Badge from '@/components/ui/Badge.vue'
import FileList from '@/components/common/FileList.vue'
import PdfPageView from '@/components/viewer/PdfPageView.vue'
import { useInputs } from '@/composables/useInputs'
import { api, toAppError } from '@/services/api'
import { openPdf, type PDFDocumentProxy } from '@/services/pdfjs'
import type { CompareReport } from '@/types/contracts'
import type { ToolDefinition } from '@/tools/registry'

const props = defineProps<{ tool: ToolDefinition; available: boolean }>()
const { t } = useI18n()
const a = useInputs('pdf', false)
const b = useInputs('pdf', false)
const report = ref<CompareReport | null>(null)
const busy = ref(false)
const selected = ref(0)
const docA = shallowRef<PDFDocumentProxy | null>(null)
const docB = shallowRef<PDFDocumentProxy | null>(null)
const ready = computed(
  () =>
    props.available &&
    !!a.items.value[0] &&
    !!b.items.value[0] &&
    !a.items.value[0].errorKey &&
    !b.items.value[0].errorKey &&
    !busy.value,
)
const pair = computed(() => report.value?.pairs[selected.value] ?? null)
const tone = { same: 'success', changed: 'warning', inserted: 'primary', deleted: 'danger' } as const

async function compare() {
  const ia = a.items.value[0]
  const ib = b.items.value[0]
  if (!ia || !ib) return
  busy.value = true
  report.value = null
  try {
    report.value = await api.comparePdfs(
      { fileId: ia.file.id, password: ia.password },
      { fileId: ib.file.id, password: ib.password },
    )
    docA.value = await openPdf(ia.file.id, ia.password)
    docB.value = await openPdf(ib.file.id, ib.password)
    selected.value = Math.max(
      0,
      report.value.pairs.findIndex((p) => p.status !== 'same'),
    )
  } catch (e) {
    toast.error(t(toAppError(e).messageKey))
  } finally {
    busy.value = false
  }
}
watch([() => a.items.value[0]?.file.id, () => b.items.value[0]?.file.id], () => (report.value = null))
function onKey(e: KeyboardEvent) {
  if (!report.value) return
  if (e.key === 'ArrowDown') selected.value = Math.min(report.value.pairs.length - 1, selected.value + 1)
  if (e.key === 'ArrowUp') selected.value = Math.max(0, selected.value - 1)
}
</script>

<template>
  <div class="space-y-4">
    <div class="grid gap-4 md:grid-cols-2">
      <div class="space-y-1">
        <div class="text-sm font-medium">{{ t('compare.first') }}</div>
        <FileList
          :items="a.items.value"
          :multiple="false"
          is-pdf
          :add-label="t('common.addFile')"
          @add="a.pick()"
          @remove="a.remove"
          @move="a.move"
          @reorder="a.reorder"
          @unlock="(it, pw) => a.unlock(it, pw)"
        />
      </div>
      <div class="space-y-1">
        <div class="text-sm font-medium">{{ t('compare.second') }}</div>
        <FileList
          :items="b.items.value"
          :multiple="false"
          is-pdf
          :add-label="t('common.addFile')"
          @add="b.pick()"
          @remove="b.remove"
          @move="b.move"
          @reorder="b.reorder"
          @unlock="(it, pw) => b.unlock(it, pw)"
        />
      </div>
    </div>
    <div class="flex items-center gap-3">
      <Button :disabled="!ready" data-testid="compare-run" @click="compare"
        ><GitCompare />{{ busy ? t('common.loading') : t('compare.compare') }}</Button
      >
      <span v-if="report" class="text-sm">{{
        t('compare.summary', { changed: report.changed, inserted: report.inserted, deleted: report.deleted })
      }}</span>
    </div>
    <p class="text-xs text-muted">{{ t('compare.limitations') }}</p>
    <div v-if="report" class="grid gap-4 lg:grid-cols-[260px_minmax(0,1fr)]" tabindex="0" @keydown="onKey">
      <ul class="max-h-[70vh] space-y-1 overflow-auto" role="listbox" :aria-label="t('compare.compare')">
        <li v-for="(p, i) in report.pairs" :key="i" role="option" :aria-selected="i === selected">
          <button
            type="button"
            class="flex w-full items-center gap-2 rounded-md px-2 py-1.5 text-start text-sm"
            :class="i === selected ? 'bg-primary-soft' : 'hover:bg-surface-2'"
            @click="selected = i"
          >
            <span class="ltr-isolate w-16">{{ p.aPage ?? '—' }} ↔ {{ p.bPage ?? '—' }}</span>
            <Badge :tone="tone[p.status]">{{ t(`compare.${p.status}`) }}</Badge>
          </button>
        </li>
      </ul>
      <div v-if="pair" class="space-y-3">
        <div class="flex flex-wrap gap-3 text-xs text-muted">
          <span v-if="pair.aPage && pair.bPage">{{
            t('compare.similarity', { n: Math.round(pair.textSimilarity * 100) })
          }}</span>
          <span v-if="pair.visualDifference !== null">{{
            t('compare.visual', { n: (pair.visualDifference * 100).toFixed(1) })
          }}</span>
        </div>
        <div class="grid gap-3 md:grid-cols-2" dir="ltr">
          <div class="overflow-auto rounded-lg bg-surface-2 p-2">
            <PdfPageView
              v-if="docA && pair.aPage"
              :key="'a' + pair.aPage"
              :doc="docA"
              :page-number="pair.aPage"
              :scale="0.6"
              :lazy="false"
              :links="false"
            />
          </div>
          <div class="overflow-auto rounded-lg bg-surface-2 p-2">
            <PdfPageView
              v-if="docB && pair.bPage"
              :key="'b' + pair.bPage"
              :doc="docB"
              :page-number="pair.bPage"
              :scale="0.6"
              :lazy="false"
              :links="false"
            />
          </div>
        </div>
        <div
          v-if="pair.addedWords.length || pair.removedWords.length"
          class="grid gap-3 text-xs md:grid-cols-2"
        >
          <div>
            <span class="font-medium text-success">{{ t('compare.added') }}:</span>
            <span dir="auto">{{ pair.addedWords.join(', ') }}</span>
          </div>
          <div>
            <span class="font-medium text-danger">{{ t('compare.removed') }}:</span>
            <span dir="auto">{{ pair.removedWords.join(', ') }}</span>
          </div>
        </div>
      </div>
    </div>
  </div>
</template>
