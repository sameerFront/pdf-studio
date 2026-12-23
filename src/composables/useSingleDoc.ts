import { computed, onBeforeUnmount, ref, shallowRef, watch } from 'vue'
import { useInputs } from './useInputs'
import { openPdf, PdfPasswordError, type PDFDocumentProxy } from '@/services/pdfjs'
import { useDropTarget } from '@/stores/drop'

/** One PDF input + its PDF.js document for interactive tools (editor, sign, crop…). */
export function useSingleDoc() {
  const inputs = useInputs('pdf', false)
  const doc = shallowRef<PDFDocumentProxy | null>(null)
  const page = ref(1)
  const error = ref<string | null>(null)
  const item = computed(() => inputs.items.value[0] ?? null)

  useDropTarget((files) => void inputs.add(files))

  async function load() {
    await doc.value?.loadingTask.destroy()
    doc.value = null
    error.value = null
    page.value = 1
    const it = item.value
    if (!it || it.loading || it.errorKey) return
    try {
      doc.value = await openPdf(it.file.id, it.password)
    } catch (e) {
      error.value = e instanceof PdfPasswordError ? 'errors.passwordRequired' : 'errors.unsupportedFormat'
    }
  }
  watch(() => [item.value?.file.id, item.value?.password, item.value?.loading, item.value?.errorKey], load)
  onBeforeUnmount(() => void doc.value?.loadingTask.destroy())

  const pageCount = computed(() => doc.value?.numPages ?? 0)
  return { inputs, item, doc, page, pageCount, error }
}
