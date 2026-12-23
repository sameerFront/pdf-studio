<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, ref, shallowRef, watch } from 'vue'
import { useI18n } from 'vue-i18n'
import { toast } from 'vue-sonner'
import {
  ChevronLeft,
  ChevronRight,
  FolderOpen,
  ListTree,
  Maximize,
  MoveHorizontal,
  Printer,
  RotateCw,
  Save,
  Search,
  X,
  ZoomIn,
  ZoomOut,
  LayoutPanelLeft,
} from '@lucide/vue'
import Button from '@/components/ui/Button.vue'
import Input from '@/components/ui/Input.vue'
import PasswordDialog from '@/components/common/PasswordDialog.vue'
import PdfPageView from '@/components/viewer/PdfPageView.vue'
import { api, toAppError } from '@/services/api'
import {
  destinationPage,
  openPdf,
  PdfPasswordError,
  renderPage,
  type LinkBox,
  type PDFDocumentProxy,
} from '@/services/pdfjs'
import { useViewerStore } from '@/stores/viewer'
import { useDropTarget } from '@/stores/drop'
import { useJobsStore } from '@/stores/jobs'
import { invoke } from '@tauri-apps/api/core'

interface OutlineItem {
  title: string
  dest: unknown
  items: OutlineItem[]
}

const { t } = useI18n()
const viewer = useViewerStore()
const jobs = useJobsStore()
const doc = shallowRef<PDFDocumentProxy | null>(null)
const scale = ref(1.2)
const rotation = ref(0)
const currentPage = ref(1)
const pageInput = ref('1')
const sidebar = ref<'thumbs' | 'outline' | null>('thumbs')
const outline = ref<OutlineItem[]>([])
const pwOpen = ref(false)
const pwError = ref<string | null>(null)
const password = ref<string | undefined>(undefined)
const loadError = ref<string | null>(null)
const query = ref('')
const hits = ref<number[]>([])
const hitIndex = ref(0)
const scroller = ref<HTMLElement | null>(null)
const pageSizes = ref<Record<number, { w: number; h: number }>>({})
const printing = ref<string[]>([])
const active = computed(() => viewer.tabs.find((tb) => tb.key === viewer.active) ?? null)

useDropTarget((files) => files.filter((f) => f.extension === 'pdf').forEach((f) => viewer.openFile(f)))

async function load() {
  await doc.value?.loadingTask.destroy()
  doc.value = null
  outline.value = []
  loadError.value = null
  hits.value = []
  currentPage.value = 1
  if (!active.value) return
  try {
    doc.value = await openPdf(active.value.file.id, password.value)
    pwOpen.value = false
    outline.value = ((await doc.value.getOutline()) ?? []) as OutlineItem[]
  } catch (e) {
    if (e instanceof PdfPasswordError) {
      pwError.value = e.incorrect ? t('errors.invalidPassword') : null
      pwOpen.value = true
    } else {
      loadError.value = t(toAppError(e).messageKey)
    }
  }
}
watch(
  () => viewer.active,
  () => {
    password.value = undefined // passwords are cleared when switching/closing tabs
    void load()
  },
  { immediate: true },
)
onBeforeUnmount(() => {
  password.value = undefined
  void doc.value?.loadingTask.destroy()
})

function submitPassword(pw: string) {
  password.value = pw
  void load()
}

async function openFile() {
  try {
    for (const f of await api.selectInputFiles('pdf', true)) viewer.openFile(f)
  } catch (e) {
    toast.error(t(toAppError(e).messageKey))
  }
}

function goTo(n: number) {
  if (!doc.value) return
  const p = Math.min(Math.max(1, n), doc.value.numPages)
  currentPage.value = p
  pageInput.value = String(p)
  scroller.value?.querySelector(`[data-page="${p}"]`)?.scrollIntoView({ block: 'start' })
}

function onScroll() {
  const el = scroller.value
  if (!el) return
  const pages = el.querySelectorAll<HTMLElement>('[data-page]')
  const mid = el.scrollTop + el.clientHeight / 3
  for (const p of pages) {
    if (p.offsetTop + p.offsetHeight > mid) {
      currentPage.value = Number(p.dataset.page)
      pageInput.value = String(currentPage.value)
      break
    }
  }
}

function zoom(f: number) {
  scale.value = Math.min(4, Math.max(0.3, +(scale.value * f).toFixed(2)))
}

async function fit(mode: 'width' | 'page') {
  if (!doc.value || !scroller.value) return
  const page = await doc.value.getPage(currentPage.value)
  const vp = page.getViewport({ scale: 1, rotation: (page.rotate + rotation.value) % 360 })
  const w = scroller.value.clientWidth - 48
  const h = scroller.value.clientHeight - 32
  scale.value = +(mode === 'width' ? w / vp.width : Math.min(w / vp.width, h / vp.height)).toFixed(2)
  await nextTick()
  goTo(currentPage.value)
}

async function search() {
  hits.value = []
  hitIndex.value = 0
  const q = query.value.trim().toLocaleLowerCase()
  if (!doc.value || !q) return
  for (let i = 1; i <= doc.value.numPages; i++) {
    const page = await doc.value.getPage(i)
    const tc = await page.getTextContent()
    const text = tc.items
      .map((it) => ('str' in it ? it.str : ''))
      .join(' ')
      .toLocaleLowerCase()
    if (text.includes(q)) hits.value.push(i)
  }
  if (hits.value[0]) goTo(hits.value[0])
  highlight()
}
function nextHit(d: number) {
  if (!hits.value.length) return
  hitIndex.value = (hitIndex.value + d + hits.value.length) % hits.value.length
  goTo(hits.value[hitIndex.value]!)
}
function highlight() {
  const q = query.value.trim().toLocaleLowerCase()
  scroller.value?.querySelectorAll('.pdf-text-layer span').forEach((s) => {
    s.classList.toggle('highlight', !!q && (s.textContent ?? '').toLocaleLowerCase().includes(q))
  })
}

async function onLink(l: LinkBox) {
  if (l.url) {
    // External links require explicit consent and are opened by Rust (http/https/mailto only).
    if (window.confirm(t('viewer.externalLink', { url: l.url }))) {
      try {
        await invoke('open_external_url', { url: l.url })
      } catch (e) {
        toast.error(t(toAppError(e).messageKey))
      }
    }
  } else if (l.dest && doc.value) {
    const p = await destinationPage(doc.value, l.dest)
    if (p) goTo(p)
  }
}

async function outlineClick(item: OutlineItem) {
  if (!doc.value) return
  const p = await destinationPage(doc.value, item.dest)
  if (p) goTo(p)
}

async function print() {
  if (!doc.value) return
  const imgs: string[] = []
  for (let i = 1; i <= doc.value.numPages; i++) {
    const page = await doc.value.getPage(i)
    const c = document.createElement('canvas')
    await renderPage(page, c, 2, rotation.value)
    imgs.push(c.toDataURL('image/png'))
  }
  printing.value = imgs
  await nextTick()
  window.print()
  printing.value = []
}

async function saveCopy() {
  if (!active.value) return
  const out = await api.selectOutputFile(
    active.value.file.displayName.replace(/\.pdf$/i, '') + '-copy',
    'pdf',
  )
  if (!out) return
  try {
    await jobs.start({
      tool: 'extract-pages',
      input: { fileId: active.value.file.id, password: password.value },
      pages: '',
      separate: false,
      output: out.id,
    })
    toast.success(t('jobs.running'))
  } catch (e) {
    toast.error(t(toAppError(e).messageKey))
  }
}

function onKey(e: KeyboardEvent) {
  if (!doc.value || (e.target as HTMLElement)?.tagName === 'INPUT') return
  if (e.key === 'PageDown' || (e.key === 'ArrowRight' && e.altKey)) goTo(currentPage.value + 1)
  if (e.key === 'PageUp' || (e.key === 'ArrowLeft' && e.altKey)) goTo(currentPage.value - 1)
  if ((e.ctrlKey || e.metaKey) && (e.key === '=' || e.key === '+')) {
    e.preventDefault()
    zoom(1.2)
  }
  if ((e.ctrlKey || e.metaKey) && e.key === '-') {
    e.preventDefault()
    zoom(1 / 1.2)
  }
}
</script>

<template>
  <div class="flex h-full flex-col" tabindex="-1" @keydown="onKey">
    <div class="flex items-center gap-1 border-b border-border bg-surface px-2 py-1.5 print:hidden">
      <div class="flex min-w-0 flex-1 items-center gap-1 overflow-x-auto" role="tablist">
        <div
          v-for="tab in viewer.tabs"
          :key="tab.key"
          role="tab"
          :aria-selected="tab.key === viewer.active"
          class="flex max-w-56 items-center gap-1 rounded-md px-2 py-1 text-sm"
          :class="tab.key === viewer.active ? 'bg-primary-soft text-primary' : 'hover:bg-surface-2'"
        >
          <button type="button" class="ltr-isolate truncate" @click="viewer.active = tab.key">
            {{ tab.file.displayName }}
          </button>
          <button
            type="button"
            class="rounded p-0.5 hover:bg-border"
            :aria-label="t('viewer.closeTab')"
            @click="viewer.close(tab.key)"
          >
            <X class="size-3.5" />
          </button>
        </div>
      </div>
      <Button size="sm" variant="outline" data-testid="viewer-open" @click="openFile"
        ><FolderOpen />{{ t('viewer.open') }}</Button
      >
    </div>
    <div
      v-if="doc"
      class="flex flex-wrap items-center gap-1 border-b border-border bg-surface px-2 py-1 print:hidden"
    >
      <Button
        size="icon-sm"
        variant="ghost"
        :aria-label="t('viewer.thumbnails')"
        :aria-pressed="sidebar === 'thumbs'"
        @click="sidebar = sidebar === 'thumbs' ? null : 'thumbs'"
        ><LayoutPanelLeft
      /></Button>
      <Button
        size="icon-sm"
        variant="ghost"
        :aria-label="t('viewer.outline')"
        :aria-pressed="sidebar === 'outline'"
        @click="sidebar = sidebar === 'outline' ? null : 'outline'"
        ><ListTree
      /></Button>
      <span class="mx-1 h-5 w-px bg-border" />
      <Button size="icon-sm" variant="ghost" :aria-label="t('common.previous')" @click="goTo(currentPage - 1)"
        ><ChevronLeft class="rtl:rotate-180"
      /></Button>
      <Input
        v-model="pageInput"
        class="ltr-isolate h-7 w-14 text-center"
        dir="ltr"
        :aria-label="t('common.page')"
        @keydown.enter="goTo(Number(pageInput))"
      />
      <span class="ltr-isolate text-xs text-muted">/ {{ doc.numPages }}</span>
      <Button size="icon-sm" variant="ghost" :aria-label="t('common.next')" @click="goTo(currentPage + 1)"
        ><ChevronRight class="rtl:rotate-180"
      /></Button>
      <span class="mx-1 h-5 w-px bg-border" />
      <Button size="icon-sm" variant="ghost" :aria-label="t('viewer.zoomOut')" @click="zoom(1 / 1.2)"
        ><ZoomOut
      /></Button>
      <span class="ltr-isolate w-12 text-center text-xs">{{ Math.round(scale * 100) }}%</span>
      <Button size="icon-sm" variant="ghost" :aria-label="t('viewer.zoomIn')" @click="zoom(1.2)"
        ><ZoomIn
      /></Button>
      <Button size="icon-sm" variant="ghost" :aria-label="t('viewer.fitWidth')" @click="fit('width')"
        ><MoveHorizontal
      /></Button>
      <Button size="icon-sm" variant="ghost" :aria-label="t('viewer.fitPage')" @click="fit('page')"
        ><Maximize
      /></Button>
      <Button
        size="icon-sm"
        variant="ghost"
        :aria-label="t('viewer.rotateView')"
        @click="rotation = (rotation + 90) % 360"
        ><RotateCw
      /></Button>
      <span class="mx-1 h-5 w-px bg-border" />
      <form class="flex items-center gap-1" @submit.prevent="search">
        <Input
          v-model="query"
          class="h-7 w-44"
          :placeholder="t('viewer.search')"
          :aria-label="t('viewer.search')"
          dir="auto"
        />
        <Button size="icon-sm" variant="ghost" type="submit" :aria-label="t('viewer.search')"
          ><Search
        /></Button>
      </form>
      <template v-if="hits.length">
        <span class="text-xs text-muted">{{ t('viewer.searchResults', { n: hits.length }) }}</span>
        <Button size="icon-sm" variant="ghost" :aria-label="t('common.previous')" @click="nextHit(-1)"
          ><ChevronLeft class="rtl:rotate-180"
        /></Button>
        <Button size="icon-sm" variant="ghost" :aria-label="t('common.next')" @click="nextHit(1)"
          ><ChevronRight class="rtl:rotate-180"
        /></Button>
      </template>
      <div class="flex-1" />
      <Button size="icon-sm" variant="ghost" :aria-label="t('viewer.print')" @click="print"
        ><Printer
      /></Button>
      <Button size="icon-sm" variant="ghost" :aria-label="t('viewer.saveCopy')" @click="saveCopy"
        ><Save
      /></Button>
    </div>
    <div class="flex min-h-0 flex-1 print:hidden">
      <aside
        v-if="doc && sidebar"
        class="w-48 shrink-0 overflow-y-auto border-e border-border bg-surface p-2"
      >
        <template v-if="sidebar === 'thumbs'">
          <button
            v-for="n in doc.numPages"
            :key="n"
            type="button"
            class="mb-2 block w-full rounded p-1 text-center text-xs"
            :class="n === currentPage ? 'bg-primary-soft text-primary' : 'hover:bg-surface-2'"
            :aria-label="t('viewer.pageLabel', { n })"
            @click="goTo(n)"
          >
            <PdfPageView
              :doc="doc"
              :page-number="n"
              :scale="0.18"
              :rotation="rotation"
              :text-layer="false"
              :links="false"
              class="pointer-events-none"
            />
            <span class="ltr-isolate">{{ n }}</span>
          </button>
        </template>
        <template v-else>
          <p v-if="!outline.length" class="p-2 text-xs text-muted">{{ t('viewer.noOutline') }}</p>
          <ul v-else class="space-y-0.5 text-sm">
            <li v-for="(o, i) in outline" :key="i">
              <button
                type="button"
                class="w-full truncate rounded px-2 py-1 text-start hover:bg-surface-2"
                @click="outlineClick(o)"
              >
                {{ o.title }}
              </button>
              <ul v-if="o.items.length" class="ps-3">
                <li v-for="(c, j) in o.items" :key="j">
                  <button
                    type="button"
                    class="w-full truncate rounded px-2 py-0.5 text-start text-xs hover:bg-surface-2"
                    @click="outlineClick(c)"
                  >
                    {{ c.title }}
                  </button>
                </li>
              </ul>
            </li>
          </ul>
        </template>
      </aside>
      <div
        ref="scroller"
        class="min-w-0 flex-1 overflow-auto bg-surface-2 p-4"
        data-testid="viewer-pages"
        @scroll.passive="onScroll"
      >
        <div v-if="!active" class="flex h-full flex-col items-center justify-center gap-3 text-muted">
          <p>{{ t('viewer.noDocument') }}</p>
          <Button @click="openFile"><FolderOpen />{{ t('viewer.open') }}</Button>
        </div>
        <p v-else-if="loadError" class="text-danger">{{ loadError }}</p>
        <div v-else-if="doc" class="space-y-4" dir="ltr">
          <PdfPageView
            v-for="n in doc.numPages"
            :key="`${viewer.active}-${n}`"
            :doc="doc"
            :page-number="n"
            :scale="scale"
            :rotation="rotation"
            @link="onLink"
            @size="(w, h) => (pageSizes[n] = { w, h })"
          />
        </div>
      </div>
    </div>
    <div class="hidden print:block">
      <img
        v-for="(src, i) in printing"
        :key="i"
        :src="src"
        alt=""
        style="width: 100%; page-break-after: always"
      />
    </div>
    <PasswordDialog
      v-model:open="pwOpen"
      :file-name="active?.file.displayName ?? ''"
      :error="pwError"
      @submit="submitPassword"
    />
  </div>
</template>
