<script setup lang="ts">
import { computed, ref, watch } from 'vue'
import { useI18n } from 'vue-i18n'
import { toast } from 'vue-sonner'
import { Check, Undo2, X } from '@lucide/vue'
import Button from '@/components/ui/Button.vue'
import Input from '@/components/ui/Input.vue'
import FileList from '@/components/common/FileList.vue'
import JobProgress from '@/components/common/JobProgress.vue'
import RunPanel from '@/components/common/RunPanel.vue'
import PdfPageView from '@/components/viewer/PdfPageView.vue'
import PageNav from '@/components/viewer/PageNav.vue'
import { useSingleDoc } from '@/composables/useSingleDoc'
import { useToolRun } from '@/composables/useToolRun'
import { api, isTauri, toAppError } from '@/services/api'
import type { TextEdit, TextRun } from '@/types/contracts'
import type { ToolDefinition } from '@/tools/registry'

const props = defineProps<{ tool: ToolDefinition; available: boolean }>()
const { t, te } = useI18n()
const { inputs, item, doc, page, pageCount, error } = useSingleDoc()
const runner = useToolRun(() => props.tool)
const scale = ref(1)
const runs = ref<TextRun[]>([])
const loadingRuns = ref(false)
const edits = ref<Record<string, TextEdit>>({})
const selected = ref<TextRun | null>(null)
const draft = ref('')

const key = (p: number, id: string) => `${p}:${id}`
const editList = computed(() => Object.values(edits.value).sort((a, b) => a.page - b.page))

async function loadRuns() {
  runs.value = []
  selected.value = null
  const it = item.value
  if (!it || !doc.value || !isTauri()) return
  loadingRuns.value = true
  try {
    runs.value = (await api.listTextRuns(it.file.id, page.value, it.password)).runs
  } catch (e) {
    toast.error(t(toAppError(e).messageKey))
  } finally {
    loadingRuns.value = false
  }
}
watch(() => [doc.value, page.value], loadRuns)
watch(
  () => item.value?.file.id,
  () => (edits.value = {}),
)

function select(r: TextRun) {
  if (!r.editable) return
  selected.value = r
  draft.value = edits.value[key(page.value, r.id)]?.text ?? r.text
}

function apply() {
  const r = selected.value
  if (!r) return
  const k = key(page.value, r.id)
  const next = { ...edits.value }
  if (draft.value === r.text) delete next[k]
  else next[k] = { page: page.value, run: r.id, original: r.text, text: draft.value }
  edits.value = next
  selected.value = null
}

function revert(e: TextEdit) {
  const next = { ...edits.value }
  delete next[key(e.page, e.run)]
  edits.value = next
}

/** Characters the run's own font cannot draw (they switch to PDF Studio's font). */
const missingChars = computed(() => {
  const r = selected.value
  if (!r) return ''
  const ok = new Set(r.originalFontChars)
  return [...new Set([...draft.value].filter((c) => c !== ' ' && !ok.has(c)))].join('')
})

const blockers = computed(() => {
  const b: string[] = []
  if (!item.value) b.push(t('validation.needInputs', { n: 1 }))
  else if (!editList.value.length) b.push(t('textEdit.noEdits'))
  if (!runner.output.value) b.push(t('validation.needOutput'))
  return b
})
const canRun = computed(
  () => props.available && !!doc.value && blockers.value.length === 0 && !runner.running.value,
)

async function run() {
  if (!item.value || !runner.output.value) return
  await runner.run({
    tool: 'edit-original-text',
    input: { fileId: item.value.file.id, password: item.value.password },
    edits: editList.value,
    output: runner.output.value.id,
  })
  runner.output.value = null
}

function reasonText(r: TextRun) {
  const k = `textEdit.reason.${r.reason}`
  return te(k) ? t(k) : t('textEdit.reason.other')
}
</script>

<template>
  <div class="grid gap-5 lg:grid-cols-[minmax(0,1fr)_340px]">
    <div class="space-y-4">
      <FileList
        :items="inputs.items.value"
        :multiple="false"
        is-pdf
        :add-label="t('common.addFile')"
        @add="inputs.pick()"
        @remove="inputs.remove"
        @move="inputs.move"
        @reorder="inputs.reorder"
        @unlock="(it, pw) => inputs.unlock(it, pw)"
      />
      <p v-if="error" class="text-sm text-danger">{{ t(error) }}</p>
      <div v-if="doc" class="space-y-2">
        <PageNav v-model:page="page" v-model:scale="scale" :count="pageCount" />
        <p class="text-xs text-muted">
          {{
            loadingRuns
              ? t('common.loading')
              : t('textEdit.hint', { n: runs.filter((r) => r.editable).length })
          }}
        </p>
        <div class="overflow-auto rounded-lg bg-surface-2 p-4" dir="ltr">
          <PdfPageView
            :key="page"
            :doc="doc"
            :page-number="page"
            :scale="scale"
            :text-layer="false"
            :links="false"
            :lazy="false"
          >
            <template #default>
              <div class="pointer-events-none absolute inset-0" data-testid="text-runs">
                <button
                  v-for="r in runs"
                  :key="r.id"
                  type="button"
                  class="pointer-events-auto absolute overflow-hidden rounded-[2px] text-start whitespace-nowrap outline-none focus-visible:ring-2 focus-visible:ring-ring"
                  :class="[
                    !r.editable
                      ? 'cursor-not-allowed border border-dashed border-muted/60'
                      : edits[`${page}:${r.id}`]
                        ? 'bg-white ring-2 ring-warning'
                        : selected?.id === r.id
                          ? 'ring-2 ring-primary'
                          : 'hover:bg-primary/10 hover:ring-1 hover:ring-primary',
                  ]"
                  :style="{
                    left: r.x * scale + 'px',
                    top: r.y * scale + 'px',
                    // Edited lines grow to show the whole new text in the preview.
                    width: edits[`${page}:${r.id}`] ? 'auto' : r.width * scale + 'px',
                    minWidth: r.width * scale + 'px',
                    height: r.height * scale + 'px',
                    fontSize: r.size * scale * 0.8 + 'px',
                    lineHeight: r.height * scale + 'px',
                    color: '#111',
                  }"
                  :title="r.editable ? r.text : reasonText(r)"
                  :aria-label="r.editable ? t('textEdit.editRun', { text: r.text }) : reasonText(r)"
                  :aria-disabled="!r.editable"
                  :data-testid="`run-${r.id}`"
                  :data-editable="r.editable"
                  @click="select(r)"
                >
                  <span v-if="edits[`${page}:${r.id}`]" dir="auto">{{ edits[`${page}:${r.id}`]!.text }}</span>
                </button>
              </div>
            </template>
          </PdfPageView>
        </div>
      </div>
      <JobProgress v-if="runner.job.value" :job="runner.job.value" @retry="runner.retry" />
    </div>
    <aside>
      <RunPanel
        :output="runner.output.value"
        :can-run="canRun"
        :available="available"
        :blockers="item ? blockers : []"
        warning-key="warnings.editOriginalText"
        @choose-output="runner.chooseOutput(item?.file)"
        @run="run"
      >
        <div v-if="selected" class="space-y-2 rounded-md border border-primary p-3" data-testid="run-editor">
          <div class="text-xs text-muted">{{ t('textEdit.original') }}</div>
          <p class="text-sm" dir="auto">{{ selected.text }}</p>
          <label for="text-edit-draft" class="text-sm font-medium">{{ t('textEdit.newText') }}</label>
          <Input id="text-edit-draft" v-model="draft" dir="auto" autocomplete="off" @keydown.enter="apply" />
          <p class="text-xs text-muted">
            {{ t('textEdit.fontInfo', { font: selected.font, size: selected.size }) }}
          </p>
          <p v-if="missingChars" class="text-xs text-warning" data-testid="font-fallback">
            {{ t('textEdit.fontFallback', { chars: missingChars }) }}
          </p>
          <div class="flex gap-2">
            <Button size="sm" data-testid="apply-edit" @click="apply"
              ><Check />{{ t('textEdit.apply') }}</Button
            >
            <Button size="sm" variant="ghost" @click="selected = null"><X />{{ t('common.cancel') }}</Button>
          </div>
        </div>
        <div class="space-y-1">
          <div class="text-sm font-medium">{{ t('textEdit.changes', { n: editList.length }) }}</div>
          <ul class="space-y-1 text-xs" data-testid="edit-list">
            <li v-for="e in editList" :key="`${e.page}:${e.run}`" class="flex items-start gap-2">
              <span class="ltr-isolate text-muted">{{ e.page }}</span>
              <span class="flex-1">
                <span class="line-through opacity-70" dir="auto">{{ e.original }}</span> →
                <span dir="auto">{{ e.text || t('textEdit.removed') }}</span>
              </span>
              <button
                type="button"
                class="text-muted hover:text-foreground"
                :aria-label="t('textEdit.revert')"
                @click="revert(e)"
              >
                <Undo2 class="size-3.5" />
              </button>
            </li>
          </ul>
        </div>
      </RunPanel>
    </aside>
  </div>
</template>
