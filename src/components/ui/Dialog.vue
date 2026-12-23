<script setup lang="ts">
import {
  DialogClose,
  DialogContent,
  DialogDescription,
  DialogOverlay,
  DialogPortal,
  DialogRoot,
  DialogTitle,
} from 'reka-ui'
import { X } from '@lucide/vue'
const open = defineModel<boolean>('open', { default: false })
defineProps<{ title: string; description?: string; closeLabel: string }>()
</script>

<template>
  <DialogRoot v-model:open="open">
    <DialogPortal>
      <DialogOverlay class="fixed inset-0 z-40 bg-black/40" />
      <DialogContent
        class="fixed inset-x-0 top-1/2 z-50 mx-auto w-[min(92vw,28rem)] -translate-y-1/2 rounded-lg border border-border bg-surface p-5 text-foreground shadow-xl"
      >
        <DialogTitle class="text-base font-semibold">{{ title }}</DialogTitle>
        <DialogDescription v-if="description" class="mt-1 text-sm text-muted">{{
          description
        }}</DialogDescription>
        <div class="mt-4"><slot /></div>
        <DialogClose
          class="absolute end-3 top-3 rounded p-1 text-muted hover:bg-surface-2"
          :aria-label="closeLabel"
        >
          <X class="size-4" />
        </DialogClose>
      </DialogContent>
    </DialogPortal>
  </DialogRoot>
</template>
