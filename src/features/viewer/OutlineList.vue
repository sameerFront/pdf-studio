<script setup lang="ts" generic="T extends { title: string; items: T[] }">
defineProps<{ items: T[]; depth?: number }>()
const emit = defineEmits<{ open: [item: T] }>()
</script>

<template>
  <ul class="space-y-0.5" :class="depth ? 'ps-3 text-xs' : 'text-sm'">
    <li v-for="(o, i) in items" :key="i">
      <button
        type="button"
        class="w-full truncate rounded px-2 py-0.5 text-start hover:bg-surface-2"
        dir="auto"
        @click="emit('open', o)"
      >
        {{ o.title }}
      </button>
      <OutlineList
        v-if="o.items.length && (depth ?? 0) < 12"
        :items="o.items"
        :depth="(depth ?? 0) + 1"
        @open="emit('open', $event)"
      />
    </li>
  </ul>
</template>
