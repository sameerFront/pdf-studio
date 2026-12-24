<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, ref, watch } from 'vue'
import { useI18n } from 'vue-i18n'
import {
  Circle,
  Highlighter,
  ImagePlus,
  Minus,
  MousePointer2,
  MessageSquare,
  Pencil,
  Redo2,
  Square,
  Trash2,
  Type,
  Undo2,
} from '@lucide/vue'
import Button from '@/components/ui/Button.vue'
import Input from '@/components/ui/Input.vue'
import Textarea from '@/components/ui/Textarea.vue'
import FileList from '@/components/common/FileList.vue'
import JobProgress from '@/components/common/JobProgress.vue'
import RunPanel from '@/components/common/RunPanel.vue'
import PdfPageView from '@/components/viewer/PdfPageView.vue'
import PageNav from '@/components/viewer/PageNav.vue'
import { useSingleDoc } from '@/composables/useSingleDoc'
import { useToolRun } from '@/composables/useToolRun'
import { api } from '@/services/api'
import { hexToRgb, type ToolDefinition } from '@/tools/registry'
import type { EditItem, ImageSrc, Rgb } from '@/types/contracts'
import { handlesOf, resized, type Handle } from './resize'

type Mode = 'select' | 'text' | 'image' | 'rect' | 'ellipse' | 'line' | 'draw' | 'highlight' | 'note'
type Item = EditItem & { id: string }

const props = defineProps<{ tool: ToolDefinition; available: boolean }>()
const { t } = useI18n()
const { inputs, item, doc, page, pageCount, error } = useSingleDoc()
const runner = useToolRun(() => props.tool)
const scale = ref(1)
const mode = ref<Mode>('select')
const items = ref<Item[]>([])
const undoStack = ref<string[]>([])
const redoStack = ref<string[]>([])
const selectedId = ref<string | null>(null)
const images = ref<ImageSrc[]>([])
const previews = ref<Record<number, string>>({})
const pendingImage = ref<number | null>(null)
const color = ref('#dc2626')
const strokeWidth = ref(2)
const fontSize = ref(14)
const drag = ref<{
  id: string
  sx: number
  sy: number
  orig: string
  kind: 'move' | 'draw' | 'create' | 'resize'
  handle?: Handle
} | null>(null)
let idc = 0
const nid = () => `i${++idc}`

const pageItems = computed(() => items.value.filter((i) => i.page === page.value))
const selected = computed(() => items.value.find((i) => i.id === selectedId.value) ?? null)
const toRgb = (hex: string): Rgb => hexToRgb(hex)
type Box = Item & { x: number; y: number; width: number; height: number }
const isBox = (i: Item | null | undefined): i is Box => !!i && 'height' in i && 'x' in i
const css = (c: Rgb | null | undefined) =>
  c ? `rgb(${c.map((v) => Math.round(v * 255)).join(',')})` : 'none'

const canvas = ref<SVGSVGElement | null>(null)
/** Rendered width of the selected text (only the browser knows it). */
const textWidth = ref(0)
watch(
  [selected, scale, page],
  async () => {
    await nextTick()
    if (selected.value?.type !== 'text') return
    const el = canvas.value?.querySelector<SVGGElement>(`[data-id="${selected.value.id}"]`)
    textWidth.value = el?.getBBox().width ?? 0
  },
  { deep: true },
)
const handles = computed(() =>
  selected.value?.page === page.value ? handlesOf(selected.value, textWidth.value) : [],
)
const cursors: Record<Handle, string> = {
  nw: 'nwse-resize',
  se: 'nwse-resize',
  ne: 'nesw-resize',
  sw: 'nesw-resize',
  n: 'ns-resize',
  s: 'ns-resize',
  e: 'ew-resize',
  w: 'ew-resize',
  start: 'move',
  end: 'move',
}

function snapshot() {
  undoStack.value.push(JSON.stringify(items.value))
  if (undoStack.value.length > 200) undoStack.value.shift()
  redoStack.value = []
}
function undo() {
  const s = undoStack.value.pop()
  if (s === undefined) return
  redoStack.value.push(JSON.stringify(items.value))
  items.value = JSON.parse(s)
  selectedId.value = null
}
function redo() {
  const s = redoStack.value.pop()
  if (s === undefined) return
  undoStack.value.push(JSON.stringify(items.value))
  items.value = JSON.parse(s)
}

function pt(e: PointerEvent) {
  const svg = (e.currentTarget as SVGSVGElement).getBoundingClientRect()
  return { x: (e.clientX - svg.left) / scale.value, y: (e.clientY - svg.top) / scale.value }
}

async function pickImage() {
  const f = await api.selectInputFiles('images', false)
  if (!f[0]) return
  const idx = images.value.push({ kind: 'file', fileId: f[0].id }) - 1
  const bytes = await api.readGrantedFile(f[0].id)
  previews.value[idx] = URL.createObjectURL(new Blob([bytes]))
  pendingImage.value = idx
  mode.value = 'image'
}
onBeforeUnmount(() => Object.values(previews.value).forEach((u) => URL.revokeObjectURL(u)))

function down(e: PointerEvent) {
  const p = pt(e)
  const target = (e.target as Element).closest('[data-id]') as HTMLElement | null
  ;(e.currentTarget as Element).setPointerCapture(e.pointerId)
  // Handles work with every tool, so a shape can be corrected right after drawing it.
  const handle = (e.target as SVGElement).dataset.handle as Handle | undefined
  if (handle && selected.value) {
    drag.value = {
      id: selected.value.id,
      sx: p.x,
      sy: p.y,
      orig: JSON.stringify(selected.value),
      kind: 'resize',
      handle,
    }
    return
  }
  if (mode.value === 'select') {
    selectedId.value = target?.dataset.id ?? null
    if (selected.value)
      drag.value = {
        id: selected.value.id,
        sx: p.x,
        sy: p.y,
        orig: JSON.stringify(selected.value),
        kind: 'move',
      }
    return
  }
  snapshot()
  const rgb = toRgb(color.value)
  const base = { id: nid(), page: page.value }
  let it: Item | null = null
  switch (mode.value) {
    case 'text':
      it = {
        ...base,
        type: 'text',
        x: p.x,
        y: p.y,
        text: t('editor.enterText'),
        size: fontSize.value,
        color: rgb,
        opacity: 1,
        rotation: 0,
      }
      break
    case 'note':
      it = { ...base, type: 'note', x: p.x, y: p.y, text: '', color: [1, 0.8, 0.1] }
      break
    case 'rect':
    case 'ellipse':
      it = {
        ...base,
        type: 'shape',
        shape: mode.value,
        x: p.x,
        y: p.y,
        width: 1,
        height: 1,
        stroke: rgb,
        fill: null,
        strokeWidth: strokeWidth.value,
        opacity: 1,
      } as Item
      break
    case 'line':
      it = {
        ...base,
        type: 'shape',
        shape: 'line',
        x1: p.x,
        y1: p.y,
        x2: p.x,
        y2: p.y,
        stroke: rgb,
        fill: null,
        strokeWidth: strokeWidth.value,
        opacity: 1,
      } as Item
      break
    case 'draw':
      it = {
        ...base,
        type: 'shape',
        shape: 'ink',
        points: [[p.x, p.y]],
        stroke: rgb,
        fill: null,
        strokeWidth: strokeWidth.value,
        opacity: 1,
      } as Item
      break
    case 'highlight':
      it = {
        ...base,
        type: 'highlight',
        x: p.x,
        y: p.y,
        width: 1,
        height: 1,
        color: [1, 0.9, 0.1],
        opacity: 0.4,
      }
      break
    case 'image':
      if (pendingImage.value === null) return
      it = {
        ...base,
        type: 'image',
        x: p.x,
        y: p.y,
        width: 1,
        height: 1,
        image: pendingImage.value,
        opacity: 1,
        rotation: 0,
      }
      break
  }
  if (!it) return
  items.value.push(it)
  selectedId.value = it.id
  drag.value = {
    id: it.id,
    sx: p.x,
    sy: p.y,
    orig: JSON.stringify(it),
    kind: mode.value === 'draw' ? 'draw' : 'create',
  }
}

function moveEvt(e: PointerEvent) {
  if (!drag.value) return
  const p = pt(e)
  const it = items.value.find((i) => i.id === drag.value!.id)
  if (!it) return
  const o = JSON.parse(drag.value.orig) as Item
  const dx = p.x - drag.value.sx
  const dy = p.y - drag.value.sy
  if (drag.value.kind === 'resize' && drag.value.handle) {
    // Pictures keep their proportions unless Shift is held; other objects the reverse.
    const at = handlesOf(o, textWidth.value).find((h) => h.id === drag.value!.handle)
    const target = at && o.type !== 'text' ? { x: at.x + dx, y: at.y + dy } : p
    Object.assign(it, resized(o, drag.value.handle, target, (o.type === 'image') !== e.shiftKey))
  } else if (drag.value.kind === 'move') {
    if ('x' in it && 'x' in o) {
      it.x = o.x + dx
      it.y = o.y + dy
    }
    if (it.type === 'shape' && it.shape === 'line' && o.type === 'shape' && o.shape === 'line') {
      it.x1 = o.x1 + dx
      it.y1 = o.y1 + dy
      it.x2 = o.x2 + dx
      it.y2 = o.y2 + dy
    }
    if (it.type === 'shape' && it.shape === 'ink' && o.type === 'shape' && o.shape === 'ink')
      it.points = o.points.map(([x, y]) => [x + dx, y + dy])
  } else if (drag.value.kind === 'draw' && it.type === 'shape' && it.shape === 'ink') {
    it.points.push([p.x, p.y])
  } else if (drag.value.kind === 'create') {
    if (it.type === 'shape' && it.shape === 'line') {
      it.x2 = p.x
      it.y2 = p.y
    } else if (isBox(it) && isBox(o)) {
      it.x = Math.min(o.x, p.x)
      it.y = Math.min(o.y, p.y)
      it.width = Math.max(1, Math.abs(p.x - o.x))
      it.height = Math.max(1, Math.abs(p.y - o.y))
    }
  }
}

function upEvt() {
  const d = drag.value
  drag.value = null
  if (!d) return
  const it = items.value.find((i) => i.id === d.id)
  if ((d.kind === 'move' || d.kind === 'resize') && it && JSON.stringify(it) !== d.orig) {
    // record the pre-move state for undo
    undoStack.value.push(JSON.stringify(items.value.map((i) => (i.id === d.id ? JSON.parse(d.orig) : i))))
    redoStack.value = []
  }
  if (d.kind === 'create' && isBox(it) && (it.width < 4 || it.height < 4)) {
    // click without drag: default size
    if (it.type === 'image') {
      it.width = 150
      it.height = 100
    } else {
      it.width = 120
      it.height = 60
    }
  }
  if (it && it.type === 'shape' && it.shape === 'ink' && it.points.length < 2)
    items.value = items.value.filter((x) => x.id !== it.id)
  if (mode.value === 'text' || mode.value === 'note' || mode.value === 'image') mode.value = 'select'
}

function removeSelected() {
  if (!selectedId.value) return
  snapshot()
  items.value = items.value.filter((i) => i.id !== selectedId.value)
  selectedId.value = null
}
function onKey(e: KeyboardEvent) {
  if ((e.target as HTMLElement).closest('input,textarea')) return
  if (e.key === 'Delete') removeSelected()
  if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === 'z') {
    if (e.shiftKey) redo()
    else undo()
    e.preventDefault()
  }
  if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === 'y') {
    redo()
    e.preventDefault()
  }
}

const tools: { m: Mode; icon: unknown; label: string }[] = [
  { m: 'select', icon: MousePointer2, label: 'editor.select' },
  { m: 'text', icon: Type, label: 'editor.text' },
  { m: 'rect', icon: Square, label: 'editor.rect' },
  { m: 'ellipse', icon: Circle, label: 'editor.ellipse' },
  { m: 'line', icon: Minus, label: 'editor.line' },
  { m: 'draw', icon: Pencil, label: 'editor.draw' },
  { m: 'highlight', icon: Highlighter, label: 'editor.highlight' },
  { m: 'note', icon: MessageSquare, label: 'editor.note' },
]

const blockers = computed(() => {
  const b: string[] = []
  if (!item.value) b.push(t('validation.needInputs', { n: 1 }))
  if (!items.value.length) b.push(t('errors.nothingToSave'))
  if (!runner.output.value) b.push(t('validation.needOutput'))
  return b
})
const canRun = computed(
  () => props.available && !!doc.value && blockers.value.length === 0 && !runner.running.value,
)

async function run() {
  if (!item.value || !runner.output.value) return
  const clean: EditItem[] = items.value.map((i) => {
    const copy: Partial<Item> = { ...i }
    delete copy.id
    return copy as EditItem
  })
  await runner.run({
    tool: 'edit-pdf',
    input: { fileId: item.value.file.id, password: item.value.password },
    items: clean,
    images: images.value,
    output: runner.output.value.id,
  })
  runner.output.value = null
}
function lines(s: string) {
  return s.split('\n')
}
</script>

<template>
  <div class="grid gap-5 lg:grid-cols-[minmax(0,1fr)_320px]" @keydown="onKey">
    <div class="space-y-3">
      <FileList
        :items="inputs.items.value"
        :multiple="false"
        is-pdf
        :add-label="t('common.addFile')"
        @add="inputs.pick()"
        @remove="inputs.remove"
        @move="inputs.move"
        @reorder="inputs.reorder"
        @unlock="(it, pw) => inputs.unlock(it, pw)"
      />
      <p v-if="error" class="text-sm text-danger">{{ t(error) }}</p>
      <template v-if="doc">
        <div
          class="flex flex-wrap items-center gap-1 rounded-lg border border-border bg-surface p-1.5"
          role="toolbar"
          :aria-label="t('tools.edit-pdf.name')"
        >
          <Button
            v-for="tl in tools"
            :key="tl.m"
            size="icon-sm"
            :variant="mode === tl.m ? 'default' : 'ghost'"
            :aria-label="t(tl.label)"
            :aria-pressed="mode === tl.m"
            :title="t(tl.label)"
            @click="mode = tl.m"
          >
            <component :is="tl.icon" />
          </Button>
          <Button
            size="icon-sm"
            :variant="mode === 'image' ? 'default' : 'ghost'"
            :aria-label="t('editor.image')"
            :title="t('editor.image')"
            @click="pickImage"
            ><ImagePlus
          /></Button>
          <span class="mx-1 h-5 w-px bg-border" />
          <input
            v-model="color"
            type="color"
            class="h-7 w-9 cursor-pointer rounded border border-border"
            :aria-label="t('fields.color')"
          />
          <Button
            size="icon-sm"
            variant="ghost"
            :disabled="!undoStack.length"
            :aria-label="t('common.undo')"
            @click="undo"
            ><Undo2
          /></Button>
          <Button
            size="icon-sm"
            variant="ghost"
            :disabled="!redoStack.length"
            :aria-label="t('common.redo')"
            @click="redo"
            ><Redo2
          /></Button>
          <Button
            size="icon-sm"
            variant="ghost"
            :disabled="!selectedId"
            :aria-label="t('common.delete')"
            @click="removeSelected"
            ><Trash2
          /></Button>
          <span class="flex-1" />
          <PageNav v-model:page="page" v-model:scale="scale" :count="pageCount" />
        </div>
        <div class="overflow-auto rounded-lg bg-surface-2 p-4" dir="ltr">
          <PdfPageView
            :key="page"
            :doc="doc"
            :page-number="page"
            :scale="scale"
            :text-layer="false"
            :links="false"
            :lazy="false"
          >
            <template #default="{ width, height }">
              <svg
                ref="canvas"
                class="absolute inset-0 touch-none"
                style="pointer-events: auto"
                :class="mode === 'select' ? 'cursor-default' : 'cursor-crosshair'"
                :width="width"
                :height="height"
                :viewBox="`0 0 ${width / scale} ${height / scale}`"
                data-testid="editor-canvas"
                @pointerdown="down"
                @pointermove="moveEvt"
                @pointerup="upEvt"
              >
                <g
                  v-for="it in pageItems"
                  :key="it.id"
                  :data-id="it.id"
                  :class="it.id === selectedId && 'outline-dashed'"
                >
                  <text
                    v-if="it.type === 'text'"
                    :x="it.x"
                    :y="it.y + it.size * 1.069"
                    :font-size="it.size"
                    :fill="css(it.color)"
                    :opacity="it.opacity ?? 1"
                    font-family="Noto Sans, Noto Sans Arabic, sans-serif"
                    style="white-space: pre"
                  >
                    <tspan
                      v-for="(l, li) in lines(it.text)"
                      :key="li"
                      :x="it.x"
                      :dy="li === 0 ? 0 : it.size * 1.566"
                    >
                      {{ l }}
                    </tspan>
                  </text>
                  <image
                    v-else-if="it.type === 'image'"
                    :href="previews[it.image]"
                    :x="it.x"
                    :y="it.y"
                    :width="it.width"
                    :height="it.height"
                    preserveAspectRatio="none"
                    :opacity="it.opacity ?? 1"
                  />
                  <template v-else-if="it.type === 'shape'">
                    <rect
                      v-if="it.shape === 'rect'"
                      :x="it.x"
                      :y="it.y"
                      :width="it.width"
                      :height="it.height"
                      :stroke="css(it.stroke)"
                      :fill="css(it.fill)"
                      :stroke-width="it.strokeWidth"
                    />
                    <ellipse
                      v-else-if="it.shape === 'ellipse'"
                      :cx="it.x + it.width / 2"
                      :cy="it.y + it.height / 2"
                      :rx="it.width / 2"
                      :ry="it.height / 2"
                      :stroke="css(it.stroke)"
                      :fill="css(it.fill)"
                      :stroke-width="it.strokeWidth"
                    />
                    <line
                      v-else-if="it.shape === 'line'"
                      :x1="it.x1"
                      :y1="it.y1"
                      :x2="it.x2"
                      :y2="it.y2"
                      :stroke="css(it.stroke)"
                      :stroke-width="it.strokeWidth"
                      stroke-linecap="round"
                    />
                    <polyline
                      v-else
                      :points="it.points.map((p) => p.join(',')).join(' ')"
                      fill="none"
                      :stroke="css(it.stroke)"
                      :stroke-width="it.strokeWidth"
                      stroke-linecap="round"
                      stroke-linejoin="round"
                    />
                  </template>
                  <rect
                    v-else-if="it.type === 'highlight'"
                    :x="it.x"
                    :y="it.y"
                    :width="it.width"
                    :height="it.height"
                    :fill="css(it.color)"
                    :opacity="it.opacity ?? 0.4"
                  />
                  <rect
                    v-else-if="it.type === 'note'"
                    :x="it.x"
                    :y="it.y"
                    width="20"
                    height="20"
                    :fill="css(it.color)"
                    stroke="#000"
                    stroke-width="0.5"
                  />
                </g>
                <rect
                  v-if="isBox(selected)"
                  :x="selected.x - 2"
                  :y="selected.y - 2"
                  :width="selected.width + 4"
                  :height="selected.height + 4"
                  fill="none"
                  stroke="#2563eb"
                  stroke-dasharray="4 2"
                  pointer-events="none"
                />
                <rect
                  v-for="h in handles"
                  :key="h.id"
                  :data-handle="h.id"
                  :data-testid="`handle-${h.id}`"
                  :x="h.x - 5 / scale"
                  :y="h.y - 5 / scale"
                  :width="10 / scale"
                  :height="10 / scale"
                  :style="{ cursor: cursors[h.id] }"
                  fill="#fff"
                  stroke="#2563eb"
                  :stroke-width="1.5 / scale"
                />
              </svg>
            </template>
          </PdfPageView>
        </div>
      </template>
      <JobProgress v-if="runner.job.value" :job="runner.job.value" @retry="runner.retry" />
    </div>
    <aside>
      <RunPanel
        :output="runner.output.value"
        :can-run="canRun"
        :available="available"
        :blockers="item ? blockers : []"
        @choose-output="runner.chooseOutput(item?.file)"
        @run="run"
      >
        <h2 class="text-sm font-medium">{{ t('editor.properties') }}</h2>
        <p class="text-xs text-muted">{{ t('editor.objects', { n: items.length }) }}</p>
        <div v-if="!selected" class="space-y-3">
          <p class="text-xs text-muted">{{ t('editor.noSelection') }}</p>
          <div class="space-y-1">
            <label for="ed-fs" class="text-sm">{{ t('editor.fontSize') }}</label>
            <Input id="ed-fs" v-model.number="fontSize" type="number" min="4" max="200" dir="ltr" />
          </div>
          <div class="space-y-1">
            <label for="ed-sw" class="text-sm">{{ t('editor.strokeWidth') }}</label>
            <Input
              id="ed-sw"
              v-model.number="strokeWidth"
              type="number"
              min="0.5"
              max="40"
              step="0.5"
              dir="ltr"
            />
          </div>
        </div>
        <div v-else class="space-y-3" @focusin="snapshot">
          <template v-if="selected.type === 'text'">
            <Textarea v-model="selected.text" dir="auto" :aria-label="t('editor.text')" />
            <div class="space-y-1">
              <label for="ed-sel-fs" class="text-sm">{{ t('editor.fontSize') }}</label>
              <Input
                id="ed-sel-fs"
                v-model.number="selected.size"
                type="number"
                min="4"
                max="200"
                dir="ltr"
              />
            </div>
            <div class="space-y-1">
              <label for="ed-sel-rot" class="text-sm">{{ t('editor.rotation') }}</label>
              <Input
                id="ed-sel-rot"
                v-model.number="selected.rotation"
                type="number"
                min="-180"
                max="180"
                dir="ltr"
              />
            </div>
          </template>
          <template v-if="selected.type === 'note'">
            <Textarea
              v-model="selected.text"
              dir="auto"
              :placeholder="t('editor.noteText')"
              :aria-label="t('editor.noteText')"
            />
          </template>
          <template v-if="selected.type === 'shape'">
            <div class="space-y-1">
              <label for="ed-sel-sw" class="text-sm">{{ t('editor.strokeWidth') }}</label>
              <Input
                id="ed-sel-sw"
                v-model.number="selected.strokeWidth"
                type="number"
                min="0.5"
                max="40"
                step="0.5"
                dir="ltr"
              />
            </div>
            <label
              v-if="selected.shape === 'rect' || selected.shape === 'ellipse'"
              class="flex items-center gap-2 text-sm"
            >
              <input
                type="checkbox"
                :checked="!!selected.fill"
                @change="selected.fill = ($event.target as HTMLInputElement).checked ? toRgb(color) : null"
              />
              {{ t('editor.fill') }}
            </label>
          </template>
          <div v-if="'opacity' in selected" class="space-y-1">
            <label for="ed-sel-op" class="text-sm">{{ t('editor.opacity') }}</label>
            <input
              id="ed-sel-op"
              v-model.number="selected.opacity"
              type="range"
              min="0.1"
              max="1"
              step="0.05"
              class="w-full"
            />
          </div>
          <Button size="sm" variant="outline" @click="removeSelected"
            ><Trash2 />{{ t('common.delete') }}</Button
          >
        </div>
      </RunPanel>
    </aside>
  </div>
</template>
