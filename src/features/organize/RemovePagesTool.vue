<script setup lang="ts">
import { computed, ref, watch } from 'vue'
import { useI18n } from 'vue-i18n'
import { Trash2, Undo2, X } from '@lucide/vue'
import Button from '@/components/ui/Button.vue'
import FileList from '@/components/common/FileList.vue'
import JobProgress from '@/components/common/JobProgress.vue'
import RunPanel from '@/components/common/RunPanel.vue'
import PdfThumb from '@/components/common/PdfThumb.vue'
import PageRangeInput from '@/components/common/PageRangeInput.vue'
import { useInputs } from '@/composables/useInputs'
import { useToolRun } from '@/composables/useToolRun'
import { useDropTarget } from '@/stores/drop'
import { formatPageSet, parsePageSet } from '@/lib/utils'
import type { ToolDefinition } from '@/tools/registry'

const props = defineProps<{ tool: ToolDefinition; available: boolean }>()
const { t } = useI18n()
const inputs = useInputs('pdf', false)
const runner = useToolRun(() => props.tool)
useDropTarget((f) => void inputs.add(f))

const item = computed(() => inputs.items.value[0] ?? null)
const pageCount = computed(() => item.value?.info?.pageCount ?? 0)
const pages = computed(() => Array.from({ length: pageCount.value }, (_, i) => i + 1))

/** Pages marked for removal. */
const marked = ref<Set<number>>(new Set())
/** Range text, kept in sync with the marks in both directions. */
const rangeText = ref('')

watch(
  () => `${item.value?.file.id ?? ''}:${pageCount.value}`,
  () => {
    marked.value = new Set()
    rangeText.value = ''
  },
)

function toggle(p: number) {
  const s = new Set(marked.value)
  if (s.has(p)) s.delete(p)
  else s.add(p)
  marked.value = s
  rangeText.value = formatPageSet(s)
}

function restoreAll() {
  marked.value = new Set()
  rangeText.value = ''
}

function onRangeInput(v: string) {
  rangeText.value = v
  const parsed = parsePageSet(v, pageCount.value)
  if (parsed) marked.value = parsed
}

const remaining = computed(() => pageCount.value - marked.value.size)

const blockers = computed(() => {
  const b: string[] = []
  if (!item.value) b.push(t('validation.needInputs', { n: 1 }))
  else if (!marked.value.size) b.push(t('removePages.noneMarked'))
  else if (remaining.value === 0) b.push(t('organizer.empty'))
  if (!runner.output.value) b.push(t('validation.needOutput'))
  return b
})
const canRun = computed(
  () =>
    props.available &&
    !!item.value &&
    !item.value.errorKey &&
    blockers.value.length === 0 &&
    !runner.running.value,
)

async function run() {
  const it = item.value
  if (!it || !runner.output.value) return
  await runner.run({
    tool: 'remove-pages',
    input: { fileId: it.file.id, password: it.password || undefined },
    pages: formatPageSet(marked.value),
    output: runner.output.value.id,
  })
  runner.output.value = null
}
</script>

<template>
  <div class="grid gap-5 lg:grid-cols-[minmax(0,1fr)_320px]">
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
      <template v-if="pageCount">
        <div
          class="sticky top-0 z-10 flex flex-wrap items-center gap-2 rounded-lg border border-border bg-surface p-2"
        >
          <span class="text-sm" data-testid="remove-summary">{{
            t('removePages.summary', { removed: marked.size, kept: remaining, total: pageCount })
          }}</span>
          <span class="flex-1" />
          <Button
            size="sm"
            variant="ghost"
            :disabled="!marked.size"
            data-testid="restore-all"
            @click="restoreAll"
            ><Undo2 />{{ t('removePages.restoreAll') }}</Button
          >
        </div>
        <p class="text-xs text-muted">{{ t('removePages.hint') }}</p>
        <ul
          class="grid grid-cols-[repeat(auto-fill,minmax(140px,1fr))] gap-3"
          :aria-label="t('tools.remove-pages.name')"
          data-testid="remove-grid"
        >
          <li v-for="p in pages" :key="p">
            <button
              type="button"
              class="group relative block w-full rounded-lg border-2 bg-surface p-2 text-center text-xs outline-none transition-colors focus-visible:ring-2 focus-visible:ring-ring"
              :class="
                marked.has(p) ? 'border-danger bg-danger-soft' : 'border-transparent hover:border-border'
              "
              :aria-pressed="marked.has(p)"
              :aria-label="
                marked.has(p) ? t('removePages.restorePage', { n: p }) : t('removePages.removePage', { n: p })
              "
              :data-testid="`page-${p}`"
              :data-marked="marked.has(p)"
              @click="toggle(p)"
            >
              <div class="relative flex h-40 items-center justify-center">
                <PdfThumb
                  :file-id="item!.file.id"
                  :page="p"
                  :password="item!.password"
                  :max-px="200"
                  class="h-full w-full transition-opacity"
                  :class="marked.has(p) ? 'opacity-40' : ''"
                />
                <X
                  v-if="marked.has(p)"
                  class="pointer-events-none absolute inset-0 m-auto size-24 text-danger drop-shadow"
                  :stroke-width="3"
                  aria-hidden="true"
                  data-testid="removed-x"
                />
              </div>
              <span
                class="absolute end-1.5 top-1.5 flex size-8 items-center justify-center rounded-full shadow-md transition-colors"
                :class="
                  marked.has(p)
                    ? 'bg-surface text-foreground hover:bg-surface-2'
                    : 'bg-danger text-white opacity-90 group-hover:opacity-100'
                "
                aria-hidden="true"
              >
                <Undo2 v-if="marked.has(p)" class="size-4" />
                <Trash2 v-else class="size-4" />
              </span>
              <span
                class="ltr-isolate mt-1 block"
                :class="marked.has(p) ? 'font-medium text-danger line-through' : 'text-muted'"
                >{{ p }}</span
              >
            </button>
          </li>
        </ul>
      </template>
      <JobProgress v-if="runner.job.value" :job="runner.job.value" @retry="runner.retry" />
    </div>
    <aside>
      <RunPanel
        :output="runner.output.value"
        :can-run="canRun"
        :available="available"
        :blockers="item ? blockers : []"
        @choose-output="runner.chooseOutput(item?.file)"
        @run="run"
      >
        <PageRangeInput
          id="remove-pages-range"
          :model-value="rangeText"
          :label="t('fields.pagesToRemove')"
          :hint="t('removePages.rangeHint')"
          @update:model-value="onRangeInput"
        />
      </RunPanel>
    </aside>
  </div>
</template>
