<script setup lang="ts">
import { computed, ref, watch } from 'vue'
import { useI18n } from 'vue-i18n'
import FileList from '@/components/common/FileList.vue'
import JobProgress from '@/components/common/JobProgress.vue'
import RunPanel from '@/components/common/RunPanel.vue'
import Input from '@/components/ui/Input.vue'
import Textarea from '@/components/ui/Textarea.vue'
import Select from '@/components/ui/Select.vue'
import Checkbox from '@/components/ui/Checkbox.vue'
import { useInputs } from '@/composables/useInputs'
import { useToolRun } from '@/composables/useToolRun'
import { useDropTarget } from '@/stores/drop'
import { api, toAppError } from '@/services/api'
import type { FieldValue, FormInfo } from '@/types/contracts'
import type { ToolDefinition } from '@/tools/registry'

const props = defineProps<{ tool: ToolDefinition; available: boolean }>()
const { t } = useI18n()
const inputs = useInputs('pdf', false)
useDropTarget((f) => void inputs.add(f))
const runner = useToolRun(() => props.tool)
const form = ref<FormInfo | null>(null)
const values = ref<Record<string, string | boolean>>({})
const touched = ref<Set<string>>(new Set())
const flatten = ref(false)
const loadError = ref<string | null>(null)
const item = computed(() => inputs.items.value[0] ?? null)

watch(
  () => [item.value?.file.id, item.value?.password, item.value?.errorKey, item.value?.loading],
  async () => {
    form.value = null
    values.value = {}
    touched.value = new Set()
    loadError.value = null
    const it = item.value
    if (!it || it.errorKey || it.loading) return
    try {
      form.value = await api.getFormFields(it.file.id, it.password)
      for (const f of form.value.fields)
        values.value[f.name] = f.kind === 'checkbox' ? f.value !== null && f.value !== 'Off' : (f.value ?? '')
    } catch (e) {
      loadError.value = t(toAppError(e).messageKey)
    }
  },
)

function set(name: string, v: string | boolean) {
  values.value[name] = v
  touched.value.add(name)
}

const fillable = computed(
  () => form.value?.fields.filter((f) => ['text', 'checkbox', 'radio', 'choice'].includes(f.kind)) ?? [],
)
const blockers = computed(() => {
  const b: string[] = []
  if (!item.value) b.push(t('validation.needInputs', { n: 1 }))
  if (form.value && !fillable.value.length) b.push(t('form.noFields'))
  if (!touched.value.size) b.push(t('errors.nothingToSave'))
  if (!runner.output.value) b.push(t('validation.needOutput'))
  return b
})
const canRun = computed(
  () => props.available && !!form.value && blockers.value.length === 0 && !runner.running.value,
)

async function run() {
  if (!item.value || !runner.output.value || !form.value) return
  const out: FieldValue[] = []
  for (const f of form.value.fields) {
    if (!touched.value.has(f.name)) continue
    const v = values.value[f.name]
    out.push(
      f.kind === 'checkbox' ? { name: f.name, checked: Boolean(v) } : { name: f.name, text: String(v ?? '') },
    )
  }
  await runner.run({
    tool: 'fill-pdf-form',
    input: { fileId: item.value.file.id, password: item.value.password },
    values: out,
    flatten: flatten.value,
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
      <p v-if="loadError" class="text-sm text-danger">{{ loadError }}</p>
      <p v-if="form?.hasXfa" class="rounded-md bg-warning-soft p-2 text-xs text-warning">
        {{ t('warnings.xfa') }}
      </p>
      <p v-if="form && !form.fields.length" class="text-sm text-muted">{{ t('form.noFields') }}</p>
      <div v-if="form?.fields.length" class="space-y-3 rounded-lg border border-border bg-surface p-4">
        <div v-for="f in form.fields" :key="f.name" class="space-y-1">
          <label :for="`ff-${f.name}`" class="flex items-center gap-2 text-sm font-medium">
            <span class="ltr-isolate">{{ f.name }}</span>
            <span v-if="f.page" class="text-xs text-muted">· {{ t('viewer.pageLabel', { n: f.page }) }}</span>
            <span v-if="f.readOnly" class="text-xs text-muted">({{ t('form.readOnly') }})</span>
          </label>
          <template v-if="f.kind === 'text'">
            <Textarea
              v-if="f.multiline"
              :id="`ff-${f.name}`"
              :model-value="String(values[f.name] ?? '')"
              :disabled="f.readOnly"
              dir="auto"
              @update:model-value="set(f.name, $event ?? '')"
            />
            <Input
              v-else
              :id="`ff-${f.name}`"
              :model-value="String(values[f.name] ?? '')"
              :disabled="f.readOnly"
              dir="auto"
              @update:model-value="set(f.name, String($event ?? ''))"
            />
          </template>
          <Checkbox
            v-else-if="f.kind === 'checkbox'"
            :id="`ff-${f.name}`"
            :label="f.name"
            :model-value="Boolean(values[f.name])"
            :disabled="f.readOnly"
            @update:model-value="set(f.name, $event)"
          />
          <Select
            v-else-if="f.kind === 'radio' || f.kind === 'choice'"
            :id="`ff-${f.name}`"
            :model-value="String(values[f.name] ?? '')"
            :disabled="f.readOnly"
            :options="[{ value: '', label: '—' }, ...f.options.map((o) => ({ value: o, label: o }))]"
            @update:model-value="set(f.name, $event ?? '')"
          />
          <p v-else class="text-xs text-muted">{{ t('form.unsupported') }}</p>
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
        @choose-output="runner.chooseOutput(item?.file)"
        @run="run"
      >
        <Checkbox v-model="flatten" :label="t('form.flatten')" />
      </RunPanel>
    </aside>
  </div>
</template>
