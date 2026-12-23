<script setup lang="ts">
// value: 0..1 from real processed units, or null for indeterminate.
const props = defineProps<{ value: number | null; label: string }>()
</script>

<template>
  <div
    role="progressbar"
    :aria-label="props.label"
    :aria-valuemin="0"
    :aria-valuemax="100"
    :aria-valuenow="props.value === null ? undefined : Math.round(props.value * 100)"
    class="relative h-2 w-full overflow-hidden rounded-full bg-surface-2"
  >
    <div
      v-if="props.value !== null"
      class="h-full bg-primary transition-[width]"
      :style="{ width: Math.round(props.value * 100) + '%' }"
    />
    <div v-else class="absolute inset-y-0 w-1/3 animate-pulse rounded-full bg-primary/60" />
  </div>
</template>
