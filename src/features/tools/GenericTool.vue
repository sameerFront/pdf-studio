<script setup lang="ts">
import { computed, defineAsyncComponent, ref, watch } from 'vue'
import { useI18n } from 'vue-i18n'
import { toast } from 'vue-sonner'
import { FolderOutput, Play, TriangleAlert } from '@lucide/vue'
import Button from '@/components/ui/Button.vue'
import Card from '@/components/ui/Card.vue'
import FileList from '@/components/common/FileList.vue'
import JobProgress from '@/components/common/JobProgress.vue'
import OptionsForm from './OptionsForm.vue'
import { useInputs } from '@/composables/useInputs'
import { useToolRun } from '@/composables/useToolRun'
import { useDropTarget } from '@/stores/drop'
import { defaultValues, outputExt, type PanelData, type ToolDefinition, type Values } from '@/tools/registry'
import { toAppError } from '@/services/api'
import type { FileRef } from '@/types/contracts'

const props = defineProps<{ tool: ToolDefinition; available: boolean }>()
const { t } = useI18n()
const inputs = useInputs(props.tool.accepts, props.tool.multipleInputs)
const runner = useToolRun(() => props.tool)
const values = ref<Values>(defaultValues(props.tool))
const extra = ref<Record<string, FileRef | undefined>>({})
const form = ref<InstanceType<typeof OptionsForm> | null>(null)

const panels = {
  stamp: defineAsyncComponent(() => import('@/features/edit/StampPanel.vue')),
  tables: defineAsyncComponent(() => import('@/features/convert/TablesPanel.vue')),
}
const panelData = ref<PanelData>({})
const panelInput = computed(() => {
  const i = inputs.items.value[0]
  return props.tool.panel && i && !i.loading && !i.errorKey ? i : null
})

useDropTarget(async (files) => {
  const rejected = await inputs.add(files)
  if (rejected > 0) toast.warning(t('errors.unsupportedFormat'))
})

async function addFiles() {
  try {
    const rejected = await inputs.pick()
    if (rejected > 0) toast.warning(t('errors.unsupportedFormat'))
  } catch (e) {
    toast.error(t(toAppError(e).messageKey))
  }
}

const htmlPasted = computed(
  () => props.tool.id === 'html-to-pdf' && String(values.value.html ?? '').trim().length > 0,
)
const needInputs = computed(() => (htmlPasted.value ? 0 : Math.max(props.tool.minInputs, 1)))
const inputsReady = computed(
  () =>
    inputs.items.value.length >= needInputs.value &&
    inputs.items.value.every((i) => !i.errorKey && !i.loading),
)
const formErrors = computed(() => Object.values(form.value?.errors ?? {}))
const encryptedInput = computed(() =>
  inputs.items.value.some((i) => i.info && i.info.encryption !== 'notEncrypted'),
)
const signedInput = computed(() => inputs.items.value.some((i) => i.info?.hasSignatures))

const blockers = computed(() => {
  const b: string[] = []
  if (!props.available) return b
  if (inputs.items.value.length < needInputs.value)
    b.push(t('validation.needInputs', { n: needInputs.value }))
  b.push(...formErrors.value)
  if (panelData.value.blocked) b.push(panelData.value.blocked)
  if (!runner.output.value) b.push(t('validation.needOutput'))
  return b
})
const canRun = computed(
  () =>
    props.available &&
    inputsReady.value &&
    blockers.value.length === 0 &&
    !runner.running.value &&
    !runner.starting.value,
)

watch(
  // Another file type needs another file name.
  [() => inputs.items.value[0]?.file.id, () => outputExt(props.tool, values.value)],
  () => {
    runner.output.value = null
  },
)

async function start() {
  if (!props.tool.build || !runner.output.value) return
  const request = props.tool.build({
    values: values.value,
    inputs: inputs.items.value.map((i) => ({ file: i.file, password: i.password, pages: i.pages })),
    extra: extra.value,
    panel: panelData.value,
    output: runner.output.value.id,
  })
  await runner.run(request)
  // Output grants are single-use in the UI: choose again for another run.
  runner.output.value = null
}
</script>

<template>
  <div class="grid gap-5 lg:grid-cols-[minmax(0,1fr)_320px]">
    <div class="space-y-4">
      <FileList
        :items="inputs.items.value"
        :multiple="tool.multipleInputs"
        :is-pdf="tool.accepts === 'pdf'"
        :per-input-pages="tool.perInputPages"
        :add-label="tool.multipleInputs ? t('common.addFiles') : t('common.addFile')"
        @add="addFiles"
        @remove="inputs.remove"
        @move="inputs.move"
        @reorder="inputs.reorder"
        @unlock="(it, pw) => inputs.unlock(it, pw)"
      />
      <component
        :is="panels[tool.panel]"
        v-if="tool.panel && panelInput && available"
        v-model="panelData"
        :file-id="panelInput.file.id"
        :password="panelInput.password"
      />
      <JobProgress v-if="runner.job.value" :job="runner.job.value" @retry="runner.retry" />
    </div>
    <aside class="space-y-4">
      <Card class="space-y-4 p-4">
        <OptionsForm
          v-if="tool.fields.length"
          ref="form"
          v-model:values="values"
          v-model:extra="extra"
          :fields="tool.fields"
          :tool-id="tool.id"
        />
        <div v-if="tool.warningKey || encryptedInput || signedInput" class="space-y-2">
          <p v-if="tool.warningKey" class="flex gap-2 rounded-md bg-warning-soft p-2 text-xs text-warning">
            <TriangleAlert class="size-4 shrink-0" />{{ t(tool.warningKey) }}
          </p>
          <p
            v-if="signedInput && tool.category !== 'convert' && tool.id !== 'digital-signature'"
            class="flex gap-2 rounded-md bg-warning-soft p-2 text-xs text-warning"
          >
            <TriangleAlert class="size-4 shrink-0" />{{ t('warnings.signed') }}
          </p>
        </div>
        <div
          class="space-y-1"
          :class="tool.fields.length || tool.warningKey ? 'border-t border-border pt-4' : ''"
        >
          <div class="text-sm font-medium">
            {{ tool.output.kind === 'folder' ? t('common.outputFolder') : t('common.outputFile') }}
          </div>
          <Button
            variant="outline"
            class="w-full justify-start"
            :disabled="!available"
            data-testid="choose-output"
            @click="runner.chooseOutput(inputs.items.value[0]?.file, outputExt(tool, values))"
          >
            <FolderOutput />
            <span class="ltr-isolate truncate">{{
              runner.output.value?.displayName ??
              (tool.output.kind === 'folder' ? t('common.chooseFolder') : t('common.chooseOutput'))
            }}</span>
          </Button>
          <p v-if="runner.output.value?.folderHint" class="ltr-isolate truncate text-xs text-muted">
            {{ runner.output.value.folderHint }}
          </p>
        </div>
        <Button class="w-full" size="lg" :disabled="!canRun" data-testid="run" @click="start"
          ><Play />{{ t('common.run') }}</Button
        >
        <ul v-if="blockers.length && inputs.items.value.length" class="space-y-0.5 text-xs text-muted">
          <li v-for="b in blockers" :key="b">• {{ b }}</li>
        </ul>
      </Card>
    </aside>
  </div>
</template>
