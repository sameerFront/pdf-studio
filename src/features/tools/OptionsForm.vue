<script setup lang="ts">
import { computed } from 'vue'
import { useI18n } from 'vue-i18n'
import { ImagePlus, FilePlus2, FileKey } from '@lucide/vue'
import Input from '@/components/ui/Input.vue'
import Textarea from '@/components/ui/Textarea.vue'
import Select from '@/components/ui/Select.vue'
import Checkbox from '@/components/ui/Checkbox.vue'
import Button from '@/components/ui/Button.vue'
import PageRangeInput from '@/components/common/PageRangeInput.vue'
import { PERMISSIONS, placementOptions, type FieldWithCondition, type Values } from '@/tools/registry'
import { isValidRangeSyntax } from '@/lib/utils'
import { api } from '@/services/api'
import type { FileRef } from '@/types/contracts'

const props = defineProps<{ fields: FieldWithCondition[]; toolId: string }>()
const values = defineModel<Values>('values', { required: true })
const extra = defineModel<Record<string, FileRef | undefined>>('extra', { required: true })
const { t } = useI18n()

const visible = computed(() => props.fields.filter((f) => !f.visibleIf || f.visibleIf(values.value)))

function str(k: string) {
  return String(values.value[k] ?? '')
}

/** Validation errors keyed by field (localized), shared with the parent for gating. */
const errors = computed(() => {
  const e: Record<string, string> = {}
  for (const f of visible.value) {
    if (f.kind === 'pages') {
      if (f.required && !str(f.key).trim()) e[f.key] = t('validation.required')
      else if (!isValidRangeSyntax(str(f.key))) e[f.key] = t('validation.invalidRange')
    }
    if (f.kind === 'password') {
      const v = str(f.key)
      const min = f.minLength ?? 4
      if (!f.optional && v.length < min) e[f.key] = t('validation.passwordShort')
      if (f.optional && v.length > 0 && v.length < min) e[f.key] = t('validation.passwordShort')
      if (f.confirm && v !== str(`${f.key}.confirm`)) e[`${f.key}.confirm`] = t('validation.passwordMismatch')
    }
    if (f.kind === 'text' && f.required && !str(f.key).trim())
      e[f.key] = `${t(f.labelKey)}: ${t('validation.required')}`
    if (f.kind === 'image' && !extra.value[f.key]) e[f.key] = t('validation.needImage')
    if (f.kind === 'pdf' && !extra.value[f.key]) e[f.key] = t('validation.needPdf')
    if (f.kind === 'certificate' && !extra.value[f.key]) e[f.key] = t('validation.needCertificate')
  }
  return e
})
defineExpose({ errors })

async function pickExtra(key: string, kind: 'images' | 'pdf' | 'certificate') {
  const files = await api.selectInputFiles(kind, false)
  if (files[0]) extra.value = { ...extra.value, [key]: files[0] }
}

function setNumber(key: string, v: string | number | undefined) {
  values.value = { ...values.value, [key]: Number(v) }
}
</script>

<template>
  <div class="space-y-4">
    <template v-for="f in visible" :key="f.key">
      <PageRangeInput
        v-if="f.kind === 'pages'"
        :id="`${toolId}-${f.key}`"
        :model-value="str(f.key)"
        :label="t(f.labelKey)"
        :hint="f.hintKey ? t(f.hintKey) : t('fields.pagesHint')"
        :required="f.required"
        @update:model-value="values = { ...values, [f.key]: $event }"
      />
      <div v-else-if="f.kind === 'select'" class="space-y-1">
        <label :for="`${toolId}-${f.key}`" class="text-sm font-medium">{{ t(f.labelKey) }}</label>
        <Select
          :id="`${toolId}-${f.key}`"
          :model-value="str(f.key)"
          :options="f.options.map((o) => ({ value: o.value, label: t(o.labelKey) }))"
          @update:model-value="values = { ...values, [f.key]: $event ?? '' }"
        />
        <p v-if="f.hintKey" class="text-xs text-muted">{{ t(f.hintKey) }}</p>
      </div>
      <div v-else-if="f.kind === 'placement'" class="space-y-1">
        <label :for="`${toolId}-${f.key}`" class="text-sm font-medium">{{ t(f.labelKey) }}</label>
        <Select
          :id="`${toolId}-${f.key}`"
          :model-value="str(f.key)"
          :options="placementOptions.map((p) => ({ value: p, label: t(`fields.placements.${p}`) }))"
          @update:model-value="values = { ...values, [f.key]: $event ?? 'center' }"
        />
      </div>
      <div v-else-if="f.kind === 'number'" class="space-y-1">
        <label :for="`${toolId}-${f.key}`" class="text-sm font-medium">{{ t(f.labelKey) }}</label>
        <Input
          :id="`${toolId}-${f.key}`"
          type="number"
          dir="ltr"
          :min="f.min"
          :max="f.max"
          :step="f.step ?? 1"
          :model-value="Number(values[f.key])"
          :invalid="Number(values[f.key]) < f.min || Number(values[f.key]) > f.max"
          @update:model-value="setNumber(f.key, $event)"
        />
      </div>
      <div v-else-if="f.kind === 'text'" class="space-y-1">
        <label :for="`${toolId}-${f.key}`" class="text-sm font-medium">{{ t(f.labelKey) }}</label>
        <Input
          :id="`${toolId}-${f.key}`"
          :model-value="str(f.key)"
          :maxlength="f.maxLength ?? 2000"
          :placeholder="f.placeholderKey ? t(f.placeholderKey) : undefined"
          dir="auto"
          @update:model-value="values = { ...values, [f.key]: String($event ?? '') }"
        />
      </div>
      <div v-else-if="f.kind === 'textarea'" class="space-y-1">
        <label :for="`${toolId}-${f.key}`" class="text-sm font-medium">{{ t(f.labelKey) }}</label>
        <Textarea
          :id="`${toolId}-${f.key}`"
          :model-value="str(f.key)"
          dir="auto"
          class="font-mono text-xs"
          :placeholder="f.placeholderKey ? t(f.placeholderKey) : undefined"
          @update:model-value="values = { ...values, [f.key]: $event ?? '' }"
        />
      </div>
      <Checkbox
        v-else-if="f.kind === 'checkbox'"
        :id="`${toolId}-${f.key}`"
        :label="t(f.labelKey)"
        :model-value="Boolean(values[f.key])"
        @update:model-value="values = { ...values, [f.key]: $event }"
      />
      <div v-else-if="f.kind === 'color'" class="flex items-center gap-3">
        <input
          :id="`${toolId}-${f.key}`"
          type="color"
          class="h-9 w-12 cursor-pointer rounded border border-border bg-surface"
          :value="str(f.key)"
          @input="values = { ...values, [f.key]: ($event.target as HTMLInputElement).value }"
        />
        <label :for="`${toolId}-${f.key}`" class="text-sm font-medium">{{ t(f.labelKey) }}</label>
      </div>
      <div v-else-if="f.kind === 'password'" class="space-y-2">
        <div class="space-y-1">
          <label :for="`${toolId}-${f.key}`" class="text-sm font-medium">{{ t(f.labelKey) }}</label>
          <Input
            :id="`${toolId}-${f.key}`"
            type="password"
            :autocomplete="f.confirm ? 'new-password' : 'off'"
            :model-value="str(f.key)"
            :invalid="!!errors[f.key]"
            @update:model-value="values = { ...values, [f.key]: String($event ?? '') }"
          />
          <p v-if="errors[f.key]" class="text-xs text-danger">{{ errors[f.key] }}</p>
        </div>
        <div v-if="f.confirm" class="space-y-1">
          <label :for="`${toolId}-${f.key}-confirm`" class="text-sm font-medium">{{
            t('fields.confirmPassword')
          }}</label>
          <Input
            :id="`${toolId}-${f.key}-confirm`"
            type="password"
            autocomplete="new-password"
            :model-value="str(`${f.key}.confirm`)"
            :invalid="!!errors[`${f.key}.confirm`]"
            @update:model-value="values = { ...values, [`${f.key}.confirm`]: String($event ?? '') }"
          />
          <p v-if="errors[`${f.key}.confirm`]" class="text-xs text-danger">
            {{ errors[`${f.key}.confirm`] }}
          </p>
        </div>
      </div>
      <fieldset v-else-if="f.kind === 'permissions'" class="space-y-2">
        <legend class="mb-1 text-sm font-medium">{{ t(f.labelKey) }}</legend>
        <Checkbox
          v-for="p in PERMISSIONS"
          :key="p"
          :label="t(`fields.perm.${p}`)"
          :model-value="Boolean(values[`allow.${p}`])"
          @update:model-value="values = { ...values, [`allow.${p}`]: $event }"
        />
      </fieldset>
      <div v-else-if="f.kind === 'certificate'" class="space-y-1">
        <div class="text-sm font-medium">{{ t(f.labelKey) }}</div>
        <div class="flex items-center gap-2">
          <Button
            variant="outline"
            size="sm"
            data-testid="pick-certificate"
            @click="pickExtra(f.key, 'certificate')"
          >
            <FileKey />{{ t('fields.chooseCertificate') }}
          </Button>
          <span class="ltr-isolate truncate text-xs text-muted" data-testid="certificate-name">{{
            extra[f.key]?.displayName ?? t('common.notSet')
          }}</span>
        </div>
        <p class="text-xs text-muted">{{ t('fields.certificateHint') }}</p>
      </div>
      <div v-else-if="f.kind === 'image' || f.kind === 'pdf'" class="space-y-1">
        <div class="text-sm font-medium">{{ t(f.labelKey) }}</div>
        <div class="flex items-center gap-2">
          <Button
            variant="outline"
            size="sm"
            @click="pickExtra(f.key, f.kind === 'image' ? 'images' : 'pdf')"
          >
            <ImagePlus v-if="f.kind === 'image'" /><FilePlus2 v-else />{{ t('common.addFile') }}
          </Button>
          <span class="ltr-isolate truncate text-xs text-muted">{{
            extra[f.key]?.displayName ?? t('common.notSet')
          }}</span>
        </div>
      </div>
    </template>
  </div>
</template>
