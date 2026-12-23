<script setup lang="ts">
// Native <select>: fully keyboard and screen-reader accessible, RTL-aware.
import { cn } from '@/lib/utils'
defineOptions({ inheritAttrs: false })
const model = defineModel<string>()
const props = withDefaults(defineProps<{ options: { value: string; label: string }[]; class?: string }>(), {
  class: '',
})
</script>

<template>
  <select
    v-model="model"
    v-bind="$attrs"
    :class="
      cn(
        'h-9 w-full rounded-md border border-border bg-surface px-2 text-sm text-foreground focus-visible:outline-2 focus-visible:outline-ring',
        props.class,
      )
    "
  >
    <option v-for="o in props.options" :key="o.value" :value="o.value">{{ o.label }}</option>
  </select>
</template>
