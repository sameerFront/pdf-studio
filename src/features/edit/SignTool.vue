<script setup lang="ts">
import { computed, ref } from 'vue'
import { useI18n } from 'vue-i18n'
import FileList from '@/components/common/FileList.vue'
import JobProgress from '@/components/common/JobProgress.vue'
import RunPanel from '@/components/common/RunPanel.vue'
import PdfPageView from '@/components/viewer/PdfPageView.vue'
import PageNav from '@/components/viewer/PageNav.vue'
import RectDraw from '@/components/viewer/RectDraw.vue'
import SignatureCapture from './SignatureCapture.vue'
import type { SignatureValue } from './signature'
import { useSingleDoc } from '@/composables/useSingleDoc'
import { useToolRun } from '@/composables/useToolRun'
import type { ToolDefinition } from '@/tools/registry'

const props = defineProps<{ tool: ToolDefinition; available: boolean }>()
const { t } = useI18n()
const { inputs, item, doc, page, pageCount, error } = useSingleDoc()
const runner = useToolRun(() => props.tool)
const scale = ref(1)
const sig = ref<SignatureValue>(null)
const rect = ref<{ page: number; x: number; y: number; width: number; height: number } | null>(null)

const blockers = computed(() => {
  const b: string[] = []
  if (!item.value) b.push(t('validation.needInputs', { n: 1 }))
  if (!sig.value) b.push(t('sign.draw') + ' / ' + t('sign.type'))
  if (!rect.value) b.push(t('sign.placeHint'))
  if (!runner.output.value) b.push(t('validation.needOutput'))
  return b
})
const canRun = computed(
  () => props.available && !!doc.value && blockers.value.length === 0 && !runner.running.value,
)

async function run() {
  if (!item.value || !runner.output.value || !rect.value || !sig.value) return
  const r = rect.value
  const s = sig.value
  await runner.run({
    tool: 'sign-pdf',
    input: { fileId: item.value.file.id, password: item.value.password },
    options: {
      mark:
        s.kind === 'typed' ? { kind: 'typed', text: s.text, color: [0.05, 0.1, 0.35] } : { kind: 'image' },
      page: r.page,
      rect: [r.x, r.y, r.width, r.height],
    },
    image:
      s.kind === 'drawn'
        ? { kind: 'data', base64: s.dataUrl }
        : s.kind === 'file'
          ? { kind: 'file', fileId: s.file.id }
          : null,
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
        <p class="text-xs text-muted">{{ t('sign.placeHint') }}</p>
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
                :label="t('sign.placeHint')"
                @rect="rect = { page, ...$event }"
              >
                <div
                  v-if="rect && rect.page === page"
                  class="pointer-events-none absolute flex items-center justify-center border-2 border-dashed border-primary bg-primary/5 text-xs text-primary"
                  :style="{
                    left: rect.x * scale + 'px',
                    top: rect.y * scale + 'px',
                    width: rect.width * scale + 'px',
                    height: rect.height * scale + 'px',
                  }"
                >
                  <img
                    v-if="sig?.kind === 'drawn'"
                    :src="sig.dataUrl"
                    alt=""
                    class="max-h-full max-w-full object-contain"
                  />
                  <span v-else-if="sig?.kind === 'typed'" class="font-serif italic" dir="auto">{{
                    sig.text
                  }}</span>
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
        warning-key="warnings.visualSignature"
        @choose-output="runner.chooseOutput(item?.file)"
        @run="run"
      >
        <SignatureCapture v-model="sig" />
      </RunPanel>
    </aside>
  </div>
</template>
