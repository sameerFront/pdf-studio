<script setup lang="ts">
// Pointer overlay that reports rectangles in display points (CSS px / scale).
import { ref } from 'vue'

const props = defineProps<{ scale: number; width: number; height: number; label: string }>()
const emit = defineEmits<{ rect: [r: { x: number; y: number; width: number; height: number }] }>()
const start = ref<{ x: number; y: number } | null>(null)
const cur = ref<{ x: number; y: number } | null>(null)

function pos(e: PointerEvent) {
  const r = (e.currentTarget as HTMLElement).getBoundingClientRect()
  return {
    x: Math.min(Math.max(0, e.clientX - r.left), props.width),
    y: Math.min(Math.max(0, e.clientY - r.top), props.height),
  }
}
function down(e: PointerEvent) {
  ;(e.currentTarget as HTMLElement).setPointerCapture(e.pointerId)
  start.value = pos(e)
  cur.value = start.value
}
function move(e: PointerEvent) {
  if (start.value) cur.value = pos(e)
}
function up() {
  if (start.value && cur.value) {
    const x = Math.min(start.value.x, cur.value.x)
    const y = Math.min(start.value.y, cur.value.y)
    const w = Math.abs(cur.value.x - start.value.x)
    const h = Math.abs(cur.value.y - start.value.y)
    if (w > 4 && h > 4)
      emit('rect', {
        x: x / props.scale,
        y: y / props.scale,
        width: w / props.scale,
        height: h / props.scale,
      })
  }
  start.value = null
  cur.value = null
}
</script>

<template>
  <div
    class="absolute inset-0 cursor-crosshair touch-none"
    style="pointer-events: auto"
    role="application"
    :aria-label="label"
    @pointerdown="down"
    @pointermove="move"
    @pointerup="up"
  >
    <slot />
    <div
      v-if="start && cur"
      class="absolute border-2 border-dashed border-primary bg-primary/10"
      :style="{
        left: Math.min(start.x, cur.x) + 'px',
        top: Math.min(start.y, cur.y) + 'px',
        width: Math.abs(cur.x - start.x) + 'px',
        height: Math.abs(cur.y - start.y) + 'px',
      }"
    />
  </div>
</template>
