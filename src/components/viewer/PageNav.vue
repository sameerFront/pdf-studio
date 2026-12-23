<script setup lang="ts">
import { useI18n } from 'vue-i18n'
import { ChevronLeft, ChevronRight, ZoomIn, ZoomOut } from '@lucide/vue'
import Button from '@/components/ui/Button.vue'

const page = defineModel<number>('page', { required: true })
const scale = defineModel<number>('scale', { default: 1 })
defineProps<{ count: number }>()
const { t } = useI18n()
</script>

<template>
  <div class="flex items-center gap-1 text-sm">
    <Button
      size="icon-sm"
      variant="ghost"
      :disabled="page <= 1"
      :aria-label="t('common.previous')"
      @click="page--"
      ><ChevronLeft class="rtl:rotate-180"
    /></Button>
    <span class="ltr-isolate">{{ t('common.page') }} {{ page }} / {{ count }}</span>
    <Button
      size="icon-sm"
      variant="ghost"
      :disabled="page >= count"
      :aria-label="t('common.next')"
      @click="page++"
      ><ChevronRight class="rtl:rotate-180"
    /></Button>
    <span class="mx-1 h-5 w-px bg-border" />
    <Button
      size="icon-sm"
      variant="ghost"
      :aria-label="t('viewer.zoomOut')"
      @click="scale = Math.max(0.4, +(scale / 1.2).toFixed(2))"
      ><ZoomOut
    /></Button>
    <span class="ltr-isolate w-12 text-center text-xs">{{ Math.round(scale * 100) }}%</span>
    <Button
      size="icon-sm"
      variant="ghost"
      :aria-label="t('viewer.zoomIn')"
      @click="scale = Math.min(3, +(scale * 1.2).toFixed(2))"
      ><ZoomIn
    /></Button>
    <slot />
  </div>
</template>
