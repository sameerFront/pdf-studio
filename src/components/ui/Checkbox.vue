<script setup lang="ts">
const model = defineModel<boolean>({ default: false })
defineProps<{ id?: string; label: string; disabled?: boolean }>()
</script>

<template>
  <label class="flex cursor-pointer items-center gap-2 text-sm" :class="disabled && 'opacity-50'">
    <input
      :id="id"
      v-model="model"
      type="checkbox"
      :disabled="disabled"
      class="h-4 w-4 accent-[var(--primary)]"
    />
    <span>{{ label }}</span>
  </label>
</template>
