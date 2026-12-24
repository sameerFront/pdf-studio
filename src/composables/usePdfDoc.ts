import { computed, onBeforeUnmount, ref, shallowRef, watch } from 'vue'
import { openPdf, type PDFDocumentProxy } from '@/services/pdfjs'

/** Opens a granted PDF for a page preview while `source` is set. */
export function usePdfDoc(source: () => { fileId: string; password?: string } | null) {
  const doc = shallowRef<PDFDocumentProxy | null>(null)
  const page = ref(1)
  const failed = ref(false)
  let turn = 0
  async function load() {
    const mine = ++turn
    const old = doc.value
    doc.value = null
    failed.value = false
    page.value = 1
    await old?.loadingTask.destroy()
    const s = source()
    if (!s) return
    try {
      const d = await openPdf(s.fileId, s.password)
      if (mine === turn) doc.value = d
      else void d.loadingTask.destroy()
    } catch {
      if (mine === turn) failed.value = true
    }
  }
  watch(() => [source()?.fileId, source()?.password], load, { immediate: true })
  onBeforeUnmount(() => {
    turn++
    void doc.value?.loadingTask.destroy()
  })
  return { doc, page, failed, pageCount: computed(() => doc.value?.numPages ?? 0) }
}
