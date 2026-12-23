import { ref } from 'vue'
import { api, isTauri, toAppError, type InputKind } from '@/services/api'
import type { DocumentInfo, FileRef } from '@/types/contracts'

export interface InputItem {
  key: string
  file: FileRef
  info: DocumentInfo | null
  password?: string
  pages: string
  errorKey: string | null
  loading: boolean
}

const PDF_EXT = ['pdf']
const EXT: Record<InputKind, string[]> = {
  pdf: PDF_EXT,
  images: ['jpg', 'jpeg', 'png', 'webp', 'tif', 'tiff', 'bmp', 'gif'],
  text: ['txt', 'text', 'md', 'csv', 'log'],
  word: ['doc', 'docx', 'odt', 'rtf'],
  excel: ['xls', 'xlsx', 'ods'],
  powerpoint: ['ppt', 'pptx', 'odp'],
  html: ['html', 'htm'],
  certificate: ['pfx', 'p12'],
}

export function acceptsExtension(kind: InputKind, ext: string): boolean {
  return EXT[kind].includes(ext.toLowerCase())
}

/** Input list for a tool: selection through native dialogs/drop only, PDF inspection,
 *  password unlock (validated by the backend, kept in memory only for this screen). */
export function useInputs(kind: InputKind, multiple: boolean) {
  const items = ref<InputItem[]>([])

  async function inspect(item: InputItem) {
    if (kind !== 'pdf' || !isTauri()) return
    item.loading = true
    try {
      item.info = await api.getPdfInfo(item.file.id, item.password)
      item.errorKey =
        item.info.encryption === 'requiresPassword' && !item.password ? 'errors.passwordRequired' : null
    } catch (e) {
      const err = toAppError(e)
      item.errorKey = err.messageKey
      if (err.code === 'INVALID_PASSWORD') item.password = undefined
    } finally {
      item.loading = false
    }
  }

  async function add(files: FileRef[]) {
    const accepted = files.filter((f) => acceptsExtension(kind, f.extension))
    const next = accepted.map(
      (file) =>
        ({
          key: `${file.id}-${Math.random().toString(36).slice(2)}`,
          file,
          info: null,
          pages: '',
          errorKey: null,
          loading: false,
        }) as InputItem,
    )
    if (!multiple) items.value = next.slice(0, 1)
    else items.value.push(...next)
    for (const it of items.value.filter((i) => next.some((n) => n.key === i.key))) await inspect(it)
    return files.length - accepted.length
  }

  async function pick() {
    const files = await api.selectInputFiles(kind, multiple)
    return add(files)
  }

  async function unlock(item: InputItem, password: string) {
    item.password = password
    await inspect(item)
    return item.errorKey === null
  }

  function remove(key: string) {
    items.value = items.value.filter((i) => i.key !== key)
  }

  function move(index: number, delta: number) {
    const to = index + delta
    if (to < 0 || to >= items.value.length) return
    const list = [...items.value]
    const [it] = list.splice(index, 1)
    if (it) list.splice(to, 0, it)
    items.value = list
  }

  function reorder(from: number, to: number) {
    const list = [...items.value]
    const [it] = list.splice(from, 1)
    if (it) list.splice(to, 0, it)
    items.value = list
  }

  function clearPasswords() {
    for (const i of items.value) i.password = undefined
  }

  return { items, add, pick, unlock, remove, move, reorder, inspect, clearPasswords }
}
