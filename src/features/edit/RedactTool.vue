<script setup lang="ts">
import { computed, ref } from 'vue'
import { useI18n } from 'vue-i18n'
import { X } from '@lucide/vue'
import FileList from '@/components/common/FileList.vue'
import JobProgress from '@/components/common/JobProgress.vue'
import RunPanel from '@/components/common/RunPanel.vue'
import Textarea from '@/components/ui/Textarea.vue'
import Input from '@/components/ui/Input.vue'
import Checkbox from '@/components/ui/Checkbox.vue'
import PdfPageView from '@/components/viewer/PdfPageView.vue'
import PageNav from '@/components/viewer/PageNav.vue'
import RectDraw from '@/components/viewer/RectDraw.vue'
import { useSingleDoc } from '@/composables/useSingleDoc'
import { useToolRun } from '@/composables/useToolRun'
import type { ToolDefinition } from '@/tools/registry'

interface Area {
  page: number
  x: number
  y: number
  width: number
  height: number
}
const props = defineProps<{ tool: ToolDefinition; available: boolean }>()
const { t } = useI18n()
const { inputs, item, doc, page, pageCount, error } = useSingleDoc()
const runner = useToolRun(() => props.tool)
const scale = ref(1)
const areas = ref<Area[]>([])
const terms = ref('')
const dpi = ref(200)
const keepText = ref(false)
const termList = computed(() =>
  terms.value
    .split('\n')
    .map((s) => s.trim())
    .filter(Boolean),
)
const pageAreas = computed(() =>
  areas.value.map((a, i) => ({ ...a, i })).filter((a) => a.page === page.value),
)

const blockers = computed(() => {
  const b: string[] = []
  if (!item.value) b.push(t('validation.needInputs', { n: 1 }))
  if (!areas.value.length && !termList.value.length) b.push(t('redact.areasHint'))
  if (!runner.output.value) b.push(t('validation.needOutput'))
  return b
})
const canRun = computed(
  () => props.available && !!doc.value && blockers.value.length === 0 && !runner.running.value,
)

async function run() {
  if (!item.value || !runner.output.value) return
  await runner.run({
    tool: 'redact-pdf',
    input: { fileId: item.value.file.id, password: item.value.password },
    options: { areas: areas.value, terms: termList.value, dpi: dpi.value, keepText: keepText.value },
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
        <p class="text-xs text-muted">{{ t('redact.areasHint') }}</p>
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
                :label="t('redact.areasHint')"
                @rect="areas.push({ page, ...$event })"
              >
                <div
                  v-for="a in pageAreas"
                  :key="a.i"
                  class="absolute bg-black"
                  data-testid="redact-area"
                  :style="{
                    left: a.x * scale + 'px',
                    top: a.y * scale + 'px',
                    width: a.width * scale + 'px',
                    height: a.height * scale + 'px',
                  }"
                >
                  <button
                    type="button"
                    class="absolute -end-2 -top-2 rounded-full bg-danger p-0.5 text-white"
                    :aria-label="t('common.remove')"
                    @pointerdown.stop
                    @click.stop="areas.splice(a.i, 1)"
                  >
                    <X class="size-3" />
                  </button>
                </div>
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
        :warning-key="keepText ? 'warnings.redactKeepText' : 'warnings.redact'"
        @choose-output="runner.chooseOutput(item?.file)"
        @run="run"
      >
        <p class="text-sm">{{ t('redact.areas', { n: areas.length }) }}</p>
        <div class="space-y-1">
          <label for="redact-terms" class="text-sm font-medium">{{ t('redact.terms') }}</label>
          <Textarea id="redact-terms" v-model="terms" dir="auto" />
        </div>
        <div class="space-y-1">
          <label for="redact-dpi" class="text-sm font-medium">{{ t('redact.resolution') }}</label>
          <Input id="redact-dpi" v-model.number="dpi" type="number" min="72" max="400" dir="ltr" />
        </div>
        <Checkbox id="redact-keep-text" v-model="keepText" :label="t('redact.keepText')" />
      </RunPanel>
    </aside>
  </div>
</template>
