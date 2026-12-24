<script setup lang="ts">
// Check the tables PDF to Excel found and correct their columns.
import { computed, ref, watch } from 'vue'
import { useI18n } from 'vue-i18n'
import { RotateCcw } from '@lucide/vue'
import Button from '@/components/ui/Button.vue'
import Checkbox from '@/components/ui/Checkbox.vue'
import PdfPageView from '@/components/viewer/PdfPageView.vue'
import PageNav from '@/components/viewer/PageNav.vue'
import { usePdfDoc } from '@/composables/usePdfDoc'
import { api, toAppError } from '@/services/api'
import type { DetectedTable, ManualTable } from '@/types/contracts'
import type { PanelData } from '@/tools/registry'

const props = defineProps<{ fileId: string; password?: string }>()
const model = defineModel<PanelData>({ required: true })
const { t } = useI18n()
const on = ref(false)
const scale = ref(1)
const { doc, page, pageCount, failed } = usePdfDoc(() => (on.value ? props : null))
/** Pages the user changed; every other page keeps the automatic detection. */
const edited = ref<Record<number, ManualTable[]>>({})
const detected = ref<ManualTable[]>([])
const preview = ref<DetectedTable[]>([])
const errorKey = ref<string | null>(null)
const tables = computed(() => edited.value[page.value] ?? detected.value)

let turn = 0
async function refresh() {
  const mine = ++turn
  if (!doc.value) return
  errorKey.value = null
  const n = page.value
  const manual = edited.value[n]
  try {
    const found = await api.listTables(props.fileId, n, props.password, manual ?? null)
    if (mine !== turn) return
    preview.value = found
    if (!manual)
      detected.value = found.map((f) => ({
        page: n,
        x: f.x,
        y: f.y,
        width: f.width,
        height: f.height,
        columns: f.columns,
      }))
  } catch (e) {
    if (mine === turn) {
      errorKey.value = toAppError(e).messageKey
      preview.value = []
      if (!manual) detected.value = []
    }
  }
}
watch([doc, page], () => {
  detected.value = []
  preview.value = []
  void refresh()
})
watch(
  () => props.fileId,
  () => (edited.value = {}),
)
watch(
  [on, edited],
  () => {
    const pages = on.value ? Object.keys(edited.value).map(Number) : []
    model.value = pages.length
      ? { tables: pages.flatMap((p) => edited.value[p] ?? []), manualPages: pages }
      : {}
  },
  { deep: true, immediate: true },
)

const copy = () => JSON.parse(JSON.stringify(tables.value)) as ManualTable[]
function commit(list: ManualTable[]) {
  edited.value = { ...edited.value, [page.value]: list }
  void refresh()
}
function resetPage() {
  const rest = { ...edited.value }
  delete rest[page.value]
  edited.value = rest
  void refresh()
}

type Drag =
  | { kind: 'column'; table: number; column: number; x: number }
  | { kind: 'table'; table: number; x: number }
  | { kind: 'new'; x: number; y: number; x2: number; y2: number }
const drag = ref<Drag | null>(null)

function pt(e: PointerEvent) {
  const r = (e.currentTarget as SVGSVGElement).getBoundingClientRect()
  return { x: (e.clientX - r.left) / scale.value, y: (e.clientY - r.top) / scale.value }
}
function down(e: PointerEvent) {
  const p = pt(e)
  const el = (e.target as Element).closest('[data-act]') as SVGElement | null
  const { act, table, column } = el?.dataset ?? {}
  if (act === 'remove-column') return removeColumn(Number(table), Number(column))
  if (act === 'remove-table') return commit(copy().filter((_, i) => i !== Number(table)))
  ;(e.currentTarget as Element).setPointerCapture(e.pointerId)
  if (act === 'column') drag.value = { kind: 'column', table: Number(table), column: Number(column), x: p.x }
  else if (act === 'table') drag.value = { kind: 'table', table: Number(table), x: p.x }
  else drag.value = { kind: 'new', ...p, x2: p.x, y2: p.y }
}
function move(e: PointerEvent) {
  const d = drag.value
  if (!d) return
  const p = pt(e)
  if (d.kind === 'column') d.x = p.x
  if (d.kind === 'new') {
    d.x2 = p.x
    d.y2 = p.y
  }
}
const inside = (tb: ManualTable, x: number) => Math.min(tb.x + tb.width - 2, Math.max(tb.x + 2, x))
function up() {
  const d = drag.value
  drag.value = null
  if (!d) return
  const list = copy()
  if (d.kind === 'new') {
    const width = Math.abs(d.x2 - d.x)
    const height = Math.abs(d.y2 - d.y)
    if (width < 20 || height < 10) return
    list.push({
      page: page.value,
      x: Math.min(d.x, d.x2),
      y: Math.min(d.y, d.y2),
      width,
      height,
      columns: [],
    })
  } else {
    const tb = list[d.table]
    if (!tb) return
    if (d.kind === 'column') tb.columns[d.column] = inside(tb, d.x)
    else tb.columns.push(inside(tb, d.x))
    tb.columns.sort((a, b) => a - b)
  }
  commit(list)
}
function removeColumn(table: number, column: number) {
  const list = copy()
  list[table]?.columns.splice(column, 1)
  commit(list)
}
function columnKey(e: KeyboardEvent, table: number, column: number) {
  if (e.key === 'Delete') removeColumn(table, column)
  else if (e.key === 'ArrowLeft' || e.key === 'ArrowRight') {
    const list = copy()
    const tb = list[table]
    if (!tb) return
    tb.columns[column] = inside(tb, (tb.columns[column] ?? 0) + (e.key === 'ArrowLeft' ? -2 : 2))
    commit(list)
  } else return
  e.preventDefault()
}
const columnX = (table: number, column: number, x: number) => {
  const d = drag.value
  return d?.kind === 'column' && d.table === table && d.column === column ? d.x : x
}
</script>

<template>
  <section class="space-y-3 rounded-lg border border-border bg-surface p-4">
    <Checkbox id="tables-on" v-model="on" :label="t('tableColumns.check')" />
    <p v-if="failed" class="text-sm text-danger">{{ t('errors.unsupportedFormat') }}</p>
    <div v-if="doc" class="space-y-2">
      <div class="flex flex-wrap items-center gap-2">
        <PageNav v-model:page="page" v-model:scale="scale" :count="pageCount" />
        <Button
          size="sm"
          variant="outline"
          :disabled="!edited[page]"
          data-testid="tables-reset"
          @click="resetPage"
          ><RotateCcw />{{ t('tableColumns.reset') }}</Button
        >
      </div>
      <p class="text-xs text-muted">{{ t('tableColumns.hint') }}</p>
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
              class="absolute inset-0 cursor-crosshair touch-none"
              style="pointer-events: auto"
              :width="width"
              :height="height"
              :viewBox="`0 0 ${width / scale} ${height / scale}`"
              data-testid="tables-canvas"
              @pointerdown="down"
              @pointermove="move"
              @pointerup="up"
            >
              <g v-for="(tb, ti) in tables" :key="ti" data-testid="table-area">
                <rect
                  data-act="table"
                  :data-table="ti"
                  class="cursor-copy fill-primary/5 stroke-primary"
                  :x="tb.x"
                  :y="tb.y"
                  :width="tb.width"
                  :height="tb.height"
                  :stroke-width="1.5 / scale"
                />
                <g v-for="(x, ci) in tb.columns" :key="ci">
                  <line
                    class="stroke-primary"
                    :x1="columnX(ti, ci, x)"
                    :x2="columnX(ti, ci, x)"
                    :y1="tb.y"
                    :y2="tb.y + tb.height"
                    :stroke-width="1.5 / scale"
                  />
                  <line
                    data-act="column"
                    :data-table="ti"
                    :data-column="ci"
                    data-testid="table-column"
                    class="cursor-col-resize stroke-transparent focus:stroke-primary/40"
                    tabindex="0"
                    role="slider"
                    :aria-label="t('tableColumns.column', { n: ci + 1 })"
                    :aria-valuenow="Math.round(x)"
                    :x1="columnX(ti, ci, x)"
                    :x2="columnX(ti, ci, x)"
                    :y1="tb.y"
                    :y2="tb.y + tb.height"
                    :stroke-width="8 / scale"
                    @keydown="columnKey($event, ti, ci)"
                  />
                  <g data-act="remove-column" :data-table="ti" :data-column="ci" class="cursor-pointer">
                    <title>{{ t('tableColumns.removeColumn') }}</title>
                    <circle
                      class="fill-danger"
                      :cx="columnX(ti, ci, x)"
                      :cy="tb.y - 7 / scale"
                      :r="6 / scale"
                    />
                    <text
                      :x="columnX(ti, ci, x)"
                      :y="tb.y - 4 / scale"
                      text-anchor="middle"
                      fill="#fff"
                      :font-size="10 / scale"
                    >
                      ×
                    </text>
                  </g>
                </g>
                <g data-act="remove-table" :data-table="ti" class="cursor-pointer" data-testid="table-remove">
                  <title>{{ t('tableColumns.removeTable') }}</title>
                  <circle class="fill-danger" :cx="tb.x + tb.width" :cy="tb.y" :r="8 / scale" />
                  <text
                    :x="tb.x + tb.width"
                    :y="tb.y + 4.5 / scale"
                    text-anchor="middle"
                    fill="#fff"
                    :font-size="13 / scale"
                  >
                    ×
                  </text>
                </g>
              </g>
              <rect
                v-if="drag?.kind === 'new'"
                class="fill-primary/10 stroke-primary"
                stroke-dasharray="4 2"
                :x="Math.min(drag.x, drag.x2)"
                :y="Math.min(drag.y, drag.y2)"
                :width="Math.abs(drag.x2 - drag.x)"
                :height="Math.abs(drag.y2 - drag.y)"
              />
            </svg>
          </template>
        </PdfPageView>
      </div>
      <p v-if="errorKey" class="text-sm text-danger">{{ t(errorKey) }}</p>
      <p v-else-if="!preview.length" class="text-sm text-muted">{{ t('tableColumns.none') }}</p>
      <div v-for="(p, i) in preview" :key="i" class="overflow-auto">
        <table class="text-xs" data-testid="table-preview">
          <tbody>
            <tr v-for="(row, ri) in p.rows.slice(0, 8)" :key="ri">
              <td
                v-for="(cell, ci) in row"
                :key="ci"
                class="border border-border px-2 py-1 whitespace-pre-line"
                dir="auto"
              >
                {{ cell }}
              </td>
            </tr>
          </tbody>
        </table>
        <p v-if="p.rows.length > 8" class="text-xs text-muted">
          {{ t('tableColumns.more', { n: p.rows.length - 8 }) }}
        </p>
      </div>
    </div>
  </section>
</template>
