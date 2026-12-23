<script setup lang="ts">
import { cn } from '@/lib/utils'
defineOptions({ inheritAttrs: false })
const model = defineModel<string | number>()
const props = withDefaults(defineProps<{ class?: string; invalid?: boolean }>(), {
  class: '',
  invalid: false,
})
</script>

<template>
  <input
    v-model="model"
    v-bind="$attrs"
    :aria-invalid="props.invalid || undefined"
    :class="
      cn(
        'h-9 w-full rounded-md border border-border bg-surface px-3 text-sm text-foreground placeholder:text-muted focus-visible:outline-2 focus-visible:outline-ring disabled:opacity-50',
        props.invalid && 'border-danger',
        props.class,
      )
    "
  />
</template>
