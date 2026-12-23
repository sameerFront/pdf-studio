<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, onMounted, ref, watch } from 'vue'
import { useI18n } from 'vue-i18n'
import Sortable from 'sortablejs'
import { Copy, FilePlus2, RotateCcw, RotateCw, SquarePlus, Trash2 } from '@lucide/vue'
import Button from '@/components/ui/Button.vue'
import FileList from '@/components/common/FileList.vue'
import JobProgress from '@/components/common/JobProgress.vue'
import RunPanel from '@/components/common/RunPanel.vue'
import PdfThumb from '@/components/common/PdfThumb.vue'
import { useInputs } from '@/composables/useInputs'
import { useToolRun } from '@/composables/useToolRun'
import { useDropTarget } from '@/stores/drop'
import type { OrganizedPage } from '@/types/contracts'
import type { ToolDefinition } from '@/tools/registry'

type Tile =
  | { key: string; kind: 'source'; fileId: string; page: number; rotate: number }
  | { key: string; kind: 'blank'; rotate: number }

const props = defineProps<{ tool: ToolDefinition; available: boolean }>()
const { t } = useI18n()
const inputs = useInputs('pdf', true)
const runner = useToolRun(() => props.tool)
const tiles = ref<Tile[]>([])
const selected = ref<Set<string>>(new Set())
const anchor = ref<number | null>(null)
const grid = ref<HTMLElement | null>(null)
let sortable: Sortable | null = null
let counter = 0
const key = () => `t${++counter}`

useDropTarget((f) => void addFiles(f))

async function addFiles(files?: Parameters<typeof inputs.add>[0]) {
  const before = new Set(inputs.items.value.map((i) => i.key))
  if (files) await inputs.add(files)
  else await inputs.pick()
  for (const it of inputs.items.value.filter((i) => !before.has(i.key))) appendInput(it.key)
}

function appendInput(itemKey: string) {
  const it = inputs.items.value.find((i) => i.key === itemKey)
  if (!it?.info?.pageCount) return
  for (let p = 1; p <= it.info.pageCount; p++)
    tiles.value.push({ key: key(), kind: 'source', fileId: it.file.id, page: p, rotate: 0 })
}
// Inputs unlocked later (password) get their pages once their page count is known.
watch(
  () => inputs.items.value.map((i) => `${i.key}:${i.info?.pageCount ?? 0}`).join(','),
  () => {
    for (const it of inputs.items.value)
      if (it.info?.pageCount && !tiles.value.some((x) => x.kind === 'source' && x.fileId === it.file.id))
        appendInput(it.key)
  },
)

function removeInput(k: string) {
  const it = inputs.items.value.find((i) => i.key === k)
  if (it) tiles.value = tiles.value.filter((x) => !(x.kind === 'source' && x.fileId === it.file.id))
  inputs.remove(k)
}

function click(e: MouseEvent, i: number, tile: Tile) {
  const s = new Set(e.ctrlKey || e.metaKey ? selected.value : [])
  if (e.shiftKey && anchor.value !== null) {
    const [a, b] = [Math.min(anchor.value, i), Math.max(anchor.value, i)]
    for (let j = a; j <= b; j++) s.add(tiles.value[j]!.key)
  } else if (s.has(tile.key) && (e.ctrlKey || e.metaKey)) s.delete(tile.key)
  else {
    s.add(tile.key)
    anchor.value = i
  }
  selected.value = s
}

const targets = computed(() =>
  selected.value.size ? tiles.value.filter((x) => selected.value.has(x.key)) : [],
)
function rotate(d: number) {
  for (const x of targets.value) x.rotate = (x.rotate + d + 360) % 360
}
function remove() {
  tiles.value = tiles.value.filter((x) => !selected.value.has(x.key))
  selected.value = new Set()
}
function duplicate() {
  const out: Tile[] = []
  for (const x of tiles.value) {
    out.push(x)
    if (selected.value.has(x.key)) out.push({ ...x, key: key() })
  }
  tiles.value = out
}
function insertBlank() {
  const idx = selected.value.size
    ? Math.max(...tiles.value.map((x, i) => (selected.value.has(x.key) ? i : -1))) + 1
    : tiles.value.length
  tiles.value.splice(idx, 0, { key: key(), kind: 'blank', rotate: 0 })
}
function move(i: number, d: number) {
  const j = i + d
  if (j < 0 || j >= tiles.value.length) return
  const l = [...tiles.value]
  const [x] = l.splice(i, 1)
  l.splice(j, 0, x!)
  tiles.value = l
  nextTick(() => (grid.value?.children[j] as HTMLElement | undefined)?.focus())
}
function onKey(e: KeyboardEvent, i: number, tile: Tile) {
  const next = (d: number) => (grid.value?.children[i + d] as HTMLElement | undefined)?.focus()
  const rtl = document.documentElement.dir === 'rtl'
  const fwd = rtl ? 'ArrowLeft' : 'ArrowRight'
  const back = rtl ? 'ArrowRight' : 'ArrowLeft'
  if (e.key === fwd || e.key === back) {
    const d = e.key === fwd ? 1 : -1
    if (e.ctrlKey) move(i, d)
    else next(d)
    e.preventDefault()
  } else if (e.key === ' ' || e.key === 'Enter') {
    click(e as unknown as MouseEvent, i, tile)
    e.preventDefault()
  } else if (e.key === 'Delete') {
    selected.value = new Set([tile.key])
    remove()
  } else if (e.key.toLowerCase() === 'r') {
    selected.value = new Set([tile.key])
    rotate(e.shiftKey ? -90 : 90)
  }
}

function setupSortable() {
  sortable?.destroy()
  if (!grid.value) return
  sortable = Sortable.create(grid.value, {
    animation: 120,
    onEnd: (e) => {
      if (e.oldIndex === undefined || e.newIndex === undefined || e.oldIndex === e.newIndex) return
      const el = e.item
      e.from.removeChild(el)
      e.from.insertBefore(el, e.from.children[e.oldIndex] ?? null)
      const l = [...tiles.value]
      const [x] = l.splice(e.oldIndex, 1)
      l.splice(e.newIndex, 0, x!)
      tiles.value = l
    },
  })
}
onMounted(() => nextTick(setupSortable))
watch(
  () => tiles.value.length > 0,
  () => nextTick(setupSortable),
)
onBeforeUnmount(() => sortable?.destroy())

function pwFor(fileId: string) {
  return inputs.items.value.find((i) => i.file.id === fileId)?.password
}

const blockers = computed(() => {
  const b: string[] = []
  if (!inputs.items.value.length) b.push(t('validation.needInputs', { n: 1 }))
  if (!tiles.value.length && inputs.items.value.length) b.push(t('organizer.empty'))
  if (!runner.output.value) b.push(t('validation.needOutput'))
  return b
})
const canRun = computed(
  () =>
    props.available &&
    blockers.value.length === 0 &&
    inputs.items.value.every((i) => !i.errorKey) &&
    !runner.running.value,
)

async function run() {
  if (!runner.output.value) return
  const ids = inputs.items.value.map((i) => i.file.id)
  const pages: OrganizedPage[] = tiles.value.map((x) =>
    x.kind === 'blank'
      ? { kind: 'blank', widthPt: 595.28, heightPt: 841.89 }
      : { kind: 'source', input: ids.indexOf(x.fileId), page: x.page, rotate: x.rotate },
  )
  await runner.run({
    tool: 'organize-pdf',
    inputs: inputs.items.value.map((i) => ({ fileId: i.file.id, password: i.password })),
    pages,
    output: runner.output.value.id,
  })
  runner.output.value = null
}
</script>

<template>
  <div class="grid gap-5 lg:grid-cols-[minmax(0,1fr)_320px]">
    <div class="space-y-4">
      <FileList
        :items="inputs.items.value"
        :multiple="true"
        is-pdf
        :add-label="t('organizer.addDocument')"
        @add="addFiles()"
        @remove="removeInput"
        @move="inputs.move"
        @reorder="inputs.reorder"
        @unlock="(it, pw) => inputs.unlock(it, pw)"
      />
      <template v-if="tiles.length || inputs.items.value.length">
        <div
          class="sticky top-0 z-10 flex flex-wrap items-center gap-1 rounded-lg border border-border bg-surface p-2"
        >
          <Button size="sm" variant="ghost" :disabled="!selected.size" @click="rotate(-90)"
            ><RotateCcw />{{ t('organizer.rotateLeft') }}</Button
          >
          <Button size="sm" variant="ghost" :disabled="!selected.size" @click="rotate(90)"
            ><RotateCw />{{ t('organizer.rotateRight') }}</Button
          >
          <Button size="sm" variant="ghost" :disabled="!selected.size" @click="duplicate"
            ><Copy />{{ t('organizer.duplicate') }}</Button
          >
          <Button size="sm" variant="ghost" :disabled="!selected.size" @click="remove"
            ><Trash2 />{{ t('common.delete') }}</Button
          >
          <Button size="sm" variant="ghost" @click="insertBlank"
            ><SquarePlus />{{ t('organizer.addBlank') }}</Button
          >
          <Button size="sm" variant="ghost" @click="addFiles()"
            ><FilePlus2 />{{ t('organizer.addDocument') }}</Button
          >
          <span class="flex-1" />
          <span class="text-xs text-muted"
            >{{ t('organizer.selected', { n: selected.size }) }} · {{ tiles.length }}
            {{ t('common.pages') }}</span
          >
        </div>
        <p class="text-xs text-muted">{{ t('organizer.hint') }}</p>
        <div
          ref="grid"
          class="grid grid-cols-[repeat(auto-fill,minmax(130px,1fr))] gap-3"
          role="listbox"
          aria-multiselectable="true"
          :aria-label="t('tools.organize-pdf.name')"
          data-testid="organizer-grid"
        >
          <div
            v-for="(tile, i) in tiles"
            :key="tile.key"
            role="option"
            tabindex="0"
            :aria-selected="selected.has(tile.key)"
            :aria-label="
              tile.kind === 'blank' ? t('organizer.blank') : t('viewer.pageLabel', { n: tile.page })
            "
            class="cursor-pointer rounded-lg border-2 bg-surface p-2 text-center text-xs outline-none focus-visible:ring-2 focus-visible:ring-ring"
            :class="selected.has(tile.key) ? 'border-primary' : 'border-transparent hover:border-border'"
            @click="click($event, i, tile)"
            @keydown="onKey($event, i, tile)"
          >
            <div class="flex h-36 items-center justify-center">
              <PdfThumb
                v-if="tile.kind === 'source'"
                :file-id="tile.fileId"
                :page="tile.page"
                :password="pwFor(tile.fileId)"
                :rotate="tile.rotate"
                :max-px="180"
                class="h-full w-full"
              />
              <div
                v-else
                class="flex h-32 w-24 items-center justify-center border border-dashed border-border bg-white text-muted"
                :style="{ transform: `rotate(${tile.rotate}deg)` }"
              >
                {{ t('organizer.blank') }}
              </div>
            </div>
            <div class="ltr-isolate mt-1 text-muted">
              {{ i + 1
              }}<template v-if="tile.kind === 'source' && inputs.items.value.length > 1">
                · {{ inputs.items.value.findIndex((x) => x.file.id === tile.fileId) + 1 }}:{{
                  tile.page
                }}</template
              >
            </div>
          </div>
        </div>
      </template>
      <JobProgress v-if="runner.job.value" :job="runner.job.value" @retry="runner.retry" />
    </div>
    <aside>
      <RunPanel
        :output="runner.output.value"
        :can-run="canRun"
        :available="available"
        :blockers="inputs.items.value.length ? blockers : []"
        @choose-output="runner.chooseOutput(inputs.items.value[0]?.file)"
        @run="run"
      />
    </aside>
  </div>
</template>
