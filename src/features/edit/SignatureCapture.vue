<script setup lang="ts">
// Draw / type / import a visual signature. Emits a PNG data URL (drawn) or typed text.
import { onMounted, ref, watch } from 'vue'
import { useI18n } from 'vue-i18n'
import Button from '@/components/ui/Button.vue'
import Input from '@/components/ui/Input.vue'
import { api } from '@/services/api'
import type { SignatureValue } from './signature'

const model = defineModel<SignatureValue>({ default: null })
const { t } = useI18n()
const mode = ref<'draw' | 'type' | 'import'>('draw')
const canvas = ref<HTMLCanvasElement | null>(null)
const typed = ref('')
let drawing = false
let dirty = false

function ctx() {
  return canvas.value?.getContext('2d') ?? null
}
onMounted(() => {
  const c = ctx()
  if (c) {
    c.lineWidth = 2.5
    c.lineCap = 'round'
    c.lineJoin = 'round'
    c.strokeStyle = '#0f172a'
  }
})
function pos(e: PointerEvent) {
  const r = canvas.value!.getBoundingClientRect()
  return {
    x: ((e.clientX - r.left) / r.width) * canvas.value!.width,
    y: ((e.clientY - r.top) / r.height) * canvas.value!.height,
  }
}
function down(e: PointerEvent) {
  drawing = true
  canvas.value?.setPointerCapture(e.pointerId)
  const p = pos(e)
  ctx()?.beginPath()
  ctx()?.moveTo(p.x, p.y)
}
function move(e: PointerEvent) {
  if (!drawing) return
  const p = pos(e)
  ctx()?.lineTo(p.x, p.y)
  ctx()?.stroke()
  dirty = true
}
function up() {
  drawing = false
  if (dirty && canvas.value) model.value = { kind: 'drawn', dataUrl: canvas.value.toDataURL('image/png') }
}
function clear() {
  const c = ctx()
  if (c && canvas.value) c.clearRect(0, 0, canvas.value.width, canvas.value.height)
  dirty = false
  model.value = null
}
watch(typed, (v) => (model.value = v.trim() ? { kind: 'typed', text: v } : null))
async function pick() {
  const f = await api.selectInputFiles('images', false)
  if (f[0]) model.value = { kind: 'file', file: f[0] }
}
</script>

<template>
  <div class="space-y-3">
    <div class="flex gap-1" role="tablist">
      <Button
        v-for="m in ['draw', 'type', 'import'] as const"
        :key="m"
        size="sm"
        :variant="mode === m ? 'default' : 'outline'"
        role="tab"
        :aria-selected="mode === m"
        @click="mode = m"
      >
        {{ t(`sign.${m}`) }}
      </Button>
    </div>
    <div v-if="mode === 'draw'" class="space-y-2">
      <canvas
        ref="canvas"
        width="600"
        height="200"
        class="h-32 w-full touch-none rounded-md border border-border bg-white"
        :aria-label="t('sign.draw')"
        @pointerdown="down"
        @pointermove="move"
        @pointerup="up"
        @pointerleave="up"
      />
      <Button size="sm" variant="ghost" @click="clear">{{ t('sign.clear') }}</Button>
    </div>
    <div v-else-if="mode === 'type'" class="space-y-1">
      <label for="sig-typed" class="text-sm font-medium">{{ t('sign.typedName') }}</label>
      <Input id="sig-typed" v-model="typed" dir="auto" class="font-serif text-lg italic" />
    </div>
    <div v-else class="flex items-center gap-2">
      <Button size="sm" variant="outline" @click="pick">{{ t('sign.import') }}</Button>
      <span v-if="model?.kind === 'file'" class="ltr-isolate truncate text-xs text-muted">{{
        model.file.displayName
      }}</span>
    </div>
  </div>
</template>
