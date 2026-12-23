<script setup lang="ts">
import { cn } from '@/lib/utils'
defineOptions({ inheritAttrs: false })
const model = defineModel<string>()
const props = withDefaults(defineProps<{ class?: string }>(), { class: '' })
</script>

<template>
  <textarea
    v-model="model"
    v-bind="$attrs"
    :class="
      cn(
        'min-h-24 w-full rounded-md border border-border bg-surface p-3 text-sm text-foreground placeholder:text-muted focus-visible:outline-2 focus-visible:outline-ring',
        props.class,
      )
    "
  />
</template>
