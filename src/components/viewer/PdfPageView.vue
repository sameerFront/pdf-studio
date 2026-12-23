<script setup lang="ts">
import { onBeforeUnmount, onMounted, ref, shallowRef, watch } from 'vue'
import {
  pageLinks,
  renderPage,
  renderTextLayer,
  type LinkBox,
  type PDFDocumentProxy,
  type PDFPageProxy,
} from '@/services/pdfjs'

const props = withDefaults(
  defineProps<{
    doc: PDFDocumentProxy
    pageNumber: number
    scale: number
    rotation?: number
    textLayer?: boolean
    links?: boolean
    lazy?: boolean
  }>(),
  {
    rotation: 0,
    textLayer: true,
    links: true,
    lazy: true,
  },
)
const emit = defineEmits<{ link: [link: LinkBox]; size: [w: number, h: number] }>()
const root = ref<HTMLElement | null>(null)
const canvas = ref<HTMLCanvasElement | null>(null)
const text = ref<HTMLElement | null>(null)
const page = shallowRef<PDFPageProxy | null>(null)
const size = ref({ w: 0, h: 0 })
const linkBoxes = ref<LinkBox[]>([])
const visible = ref(!props.lazy)
let observer: IntersectionObserver | null = null
let renderToken = 0

async function draw() {
  if (!visible.value || !canvas.value) return
  const token = ++renderToken
  page.value ??= await props.doc.getPage(props.pageNumber)
  if (token !== renderToken) return
  const vp = await renderPage(page.value, canvas.value, props.scale, props.rotation)
  size.value = { w: vp.width, h: vp.height }
  emit('size', vp.width, vp.height)
  if (props.textLayer && text.value)
    await renderTextLayer(page.value, text.value, props.scale, props.rotation)
  if (props.links) linkBoxes.value = await pageLinks(page.value, props.scale, props.rotation)
}

async function measure() {
  page.value ??= await props.doc.getPage(props.pageNumber)
  const vp = page.value.getViewport({
    scale: props.scale,
    rotation: (page.value.rotate + props.rotation) % 360,
  })
  size.value = { w: vp.width, h: vp.height }
}

onMounted(async () => {
  await measure()
  if (props.lazy && root.value) {
    observer = new IntersectionObserver(
      (entries) => {
        if (entries.some((e) => e.isIntersecting) && !visible.value) {
          visible.value = true
          void draw()
        }
      },
      { rootMargin: '600px' },
    )
    observer.observe(root.value)
  } else {
    await draw()
  }
})
watch(
  () => [props.scale, props.rotation, props.pageNumber, props.doc],
  async () => {
    page.value = props.doc ? page.value : null
    await measure()
    await draw()
  },
)
onBeforeUnmount(() => observer?.disconnect())
defineExpose({ size, root })
</script>

<template>
  <div
    ref="root"
    class="relative mx-auto bg-white shadow"
    :style="{ width: size.w + 'px', height: size.h + 'px' }"
    :data-page="pageNumber"
  >
    <canvas ref="canvas" class="block" />
    <div v-if="textLayer" ref="text" class="pdf-text-layer" />
    <button
      v-for="(l, i) in linkBoxes"
      :key="i"
      type="button"
      class="absolute cursor-pointer hover:bg-primary/10"
      :style="{ left: l.left + 'px', top: l.top + 'px', width: l.width + 'px', height: l.height + 'px' }"
      :aria-label="l.url ?? 'link'"
      @click="emit('link', l)"
    />
    <div class="absolute inset-0" style="pointer-events: none"><slot :width="size.w" :height="size.h" /></div>
  </div>
</template>
