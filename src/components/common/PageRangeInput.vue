<script setup lang="ts">
import { computed } from 'vue'
import { useI18n } from 'vue-i18n'
import Input from '@/components/ui/Input.vue'
import { isValidRangeSyntax } from '@/lib/utils'

const model = defineModel<string>({ default: '' })
const props = defineProps<{ id: string; label: string; hint?: string; required?: boolean }>()
const { t } = useI18n()
const error = computed(() => {
  if (props.required && !model.value.trim()) return t('validation.required')
  return isValidRangeSyntax(model.value) ? null : t('validation.invalidRange')
})
defineExpose({ error })
</script>

<template>
  <div class="space-y-1">
    <label :for="id" class="text-sm font-medium">{{ label }}</label>
    <Input
      :id="id"
      v-model="model"
      class="ltr-isolate"
      dir="ltr"
      :invalid="!!error"
      :aria-describedby="`${id}-hint`"
      autocomplete="off"
    />
    <p :id="`${id}-hint`" class="text-xs" :class="error ? 'text-danger' : 'text-muted'">
      {{ error ?? hint }}
    </p>
  </div>
</template>
