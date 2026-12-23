<script setup lang="ts">
import { computed, ref } from 'vue'
import { useI18n } from 'vue-i18n'
import FileList from '@/components/common/FileList.vue'
import JobProgress from '@/components/common/JobProgress.vue'
import RunPanel from '@/components/common/RunPanel.vue'
import PageRangeInput from '@/components/common/PageRangeInput.vue'
import Checkbox from '@/components/ui/Checkbox.vue'
import PdfPageView from '@/components/viewer/PdfPageView.vue'
import PageNav from '@/components/viewer/PageNav.vue'
import RectDraw from '@/components/viewer/RectDraw.vue'
import { useSingleDoc } from '@/composables/useSingleDoc'
import { useToolRun } from '@/composables/useToolRun'
import { isValidRangeSyntax } from '@/lib/utils'
import type { ToolDefinition } from '@/tools/registry'

const props = defineProps<{ tool: ToolDefinition; available: boolean }>()
const { t } = useI18n()
const { inputs, item, doc, page, pageCount, error } = useSingleDoc()
const runner = useToolRun(() => props.tool)
const scale = ref(1)
const rect = ref<{ x: number; y: number; width: number; height: number } | null>(null)
const pages = ref('')
const reset = ref(false)

const blockers = computed(() => {
  const b: string[] = []
  if (!item.value) b.push(t('validation.needInputs', { n: 1 }))
  if (!reset.value && !rect.value) b.push(t('crop.hint'))
  if (!isValidRangeSyntax(pages.value)) b.push(t('validation.invalidRange'))
  if (!runner.output.value) b.push(t('validation.needOutput'))
  return b
})
const canRun = computed(
  () => props.available && !!doc.value && blockers.value.length === 0 && !runner.running.value,
)

async function run() {
  if (!item.value || !runner.output.value) return
  const r = rect.value
  await runner.run({
    tool: 'crop-pdf',
    input: { fileId: item.value.file.id, password: item.value.password },
    options: { rect: reset.value || !r ? null : [r.x, r.y, r.width, r.height], pages: pages.value },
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
      <p v-if="error" class="text-sm text-danger">{{ t(error) }}</p>
      <div v-if="doc" class="space-y-2">
        <PageNav v-model:page="page" v-model:scale="scale" :count="pageCount" />
        <p class="text-xs text-muted">{{ t('crop.hint') }} {{ t('warnings.crop') }}</p>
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
            <template #default="{ width, height }">
              <RectDraw
                :scale="scale"
                :width="width"
                :height="height"
                :label="t('crop.hint')"
                @rect="rect = $event"
              >
                <div
                  v-if="rect"
                  class="pointer-events-none absolute border-2 border-primary"
                  :style="{
                    left: rect.x * scale + 'px',
                    top: rect.y * scale + 'px',
                    width: rect.width * scale + 'px',
                    height: rect.height * scale + 'px',
                    boxShadow: '0 0 0 9999px rgb(15 23 42 / 0.45)',
                  }"
                />
              </RectDraw>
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
        warning-key="warnings.crop"
        @choose-output="runner.chooseOutput(item?.file)"
        @run="run"
      >
        <PageRangeInput
          id="crop-pages"
          v-model="pages"
          :label="t('crop.applyTo')"
          :hint="t('fields.pagesHint')"
        />
        <Checkbox v-model="reset" :label="t('crop.resetCrop')" />
        <p v-if="rect && !reset" class="ltr-isolate text-xs text-muted">
          {{ Math.round(rect.width) }} × {{ Math.round(rect.height) }} pt
        </p>
      </RunPanel>
    </aside>
  </div>
</template>
