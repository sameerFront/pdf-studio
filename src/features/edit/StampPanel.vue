<script setup lang="ts">
// Optional visible signature for the certificate-signature tool.
import { computed, ref, watch } from 'vue'
import { useI18n } from 'vue-i18n'
import Checkbox from '@/components/ui/Checkbox.vue'
import PdfPageView from '@/components/viewer/PdfPageView.vue'
import PageNav from '@/components/viewer/PageNav.vue'
import RectDraw from '@/components/viewer/RectDraw.vue'
import { usePdfDoc } from '@/composables/usePdfDoc'
import type { PanelData } from '@/tools/registry'

const props = defineProps<{ fileId: string; password?: string }>()
const model = defineModel<PanelData>({ required: true })
const { t } = useI18n()
const on = ref(false)
const scale = ref(1)
const rect = ref<{ page: number; x: number; y: number; width: number; height: number } | null>(null)
const { doc, page, pageCount, failed } = usePdfDoc(() => (on.value ? props : null))
const tooSmall = computed(() => !!rect.value && (rect.value.width < 40 || rect.value.height < 15))

watch(
  [on, rect],
  () => {
    const r = rect.value
    if (!on.value) model.value = {}
    else if (!r || tooSmall.value) model.value = { blocked: t(r ? 'sign.stampTooSmall' : 'sign.placeHint') }
    else
      model.value = {
        stamp: { page: r.page, rect: [r.x, r.y, r.width, r.height], title: t('sign.stampTitle') },
      }
  },
  { immediate: true },
)
watch(
  () => props.fileId,
  () => (rect.value = null),
)
</script>

<template>
  <section class="space-y-3 rounded-lg border border-border bg-surface p-4">
    <Checkbox id="stamp-on" v-model="on" :label="t('sign.stampOn')" />
    <p v-if="failed" class="text-sm text-danger">{{ t('errors.unsupportedFormat') }}</p>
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
                class="pointer-events-none absolute flex items-center justify-center overflow-hidden border-2 border-dashed border-primary bg-primary/5 text-xs text-primary"
                data-testid="stamp-rect"
                dir="auto"
                :style="{
                  left: rect.x * scale + 'px',
                  top: rect.y * scale + 'px',
                  width: rect.width * scale + 'px',
                  height: rect.height * scale + 'px',
                }"
              >
                {{ t('sign.stampTitle') }}…
              </div>
            </RectDraw>
          </template>
        </PdfPageView>
      </div>
    </div>
  </section>
</template>
