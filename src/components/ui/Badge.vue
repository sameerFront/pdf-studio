<script setup lang="ts">
import { computed } from 'vue'
import { cn } from '@/lib/utils'
const props = withDefaults(
  defineProps<{ tone?: 'neutral' | 'primary' | 'success' | 'warning' | 'danger'; class?: string }>(),
  {
    tone: 'neutral',
    class: '',
  },
)
const tones = {
  neutral: 'bg-surface-2 text-muted',
  primary: 'bg-primary-soft text-primary',
  success: 'bg-success-soft text-success',
  warning: 'bg-warning-soft text-warning',
  danger: 'bg-danger-soft text-danger',
}
const classes = computed(() =>
  cn(
    'inline-flex items-center gap-1 rounded px-1.5 py-0.5 text-xs font-medium',
    tones[props.tone],
    props.class,
  ),
)
</script>

<template>
  <span :class="classes"><slot /></span>
</template>
