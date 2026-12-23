// PDF.js integration (viewer only; never used to mutate documents). All assets are
// bundled: worker, cMaps, standard fonts, wasm and ICC profiles are served from the app.
import * as pdfjs from 'pdfjs-dist'
import workerUrl from 'pdfjs-dist/build/pdf.worker.min.mjs?url'
import type { PDFDocumentProxy, PDFPageProxy } from 'pdfjs-dist'
import { api } from './api'

pdfjs.GlobalWorkerOptions.workerSrc = workerUrl

export type { PDFDocumentProxy, PDFPageProxy }

export class PdfPasswordError extends Error {
  constructor(public incorrect: boolean) {
    super(incorrect ? 'INVALID_PASSWORD' : 'PASSWORD_REQUIRED')
  }
}

export async function openPdfBytes(data: Uint8Array, password?: string): Promise<PDFDocumentProxy> {
  const task = pdfjs.getDocument({
    data,
    password,
    cMapUrl: '/pdfjs/cmaps/',
    cMapPacked: true,
    standardFontDataUrl: '/pdfjs/standard_fonts/',
    wasmUrl: '/pdfjs/wasm/',
    iccUrl: '/pdfjs/iccs/',
    enableXfa: false,
    disableAutoFetch: true,
    stopAtErrors: false,
  })
  try {
    return await task.promise
  } catch (e) {
    if (e instanceof pdfjs.PasswordException) {
      throw new PdfPasswordError(e.code === pdfjs.PasswordResponses.INCORRECT_PASSWORD)
    }
    throw e
  }
}

/** Load a granted file (bounded binary IPC transfer) into PDF.js. */
export async function openPdf(fileId: string, password?: string): Promise<PDFDocumentProxy> {
  const data = await api.readGrantedFile(fileId)
  return openPdfBytes(data, password)
}

/** Render `page` into `canvas` at CSS scale `scale` (device-pixel aware). */
export async function renderPage(page: PDFPageProxy, canvas: HTMLCanvasElement, scale: number, rotation = 0) {
  const viewport = page.getViewport({ scale, rotation: (page.rotate + rotation) % 360 })
  const dpr = Math.min(window.devicePixelRatio || 1, 3)
  canvas.width = Math.floor(viewport.width * dpr)
  canvas.height = Math.floor(viewport.height * dpr)
  canvas.style.width = `${Math.floor(viewport.width)}px`
  canvas.style.height = `${Math.floor(viewport.height)}px`
  const ctx = canvas.getContext('2d')
  if (!ctx) return viewport
  const task = page.render({
    canvas,
    canvasContext: ctx,
    viewport,
    transform: dpr !== 1 ? [dpr, 0, 0, dpr, 0, 0] : undefined,
  })
  await task.promise
  return viewport
}

export async function renderTextLayer(
  page: PDFPageProxy,
  container: HTMLElement,
  scale: number,
  rotation = 0,
) {
  container.replaceChildren()
  const viewport = page.getViewport({ scale, rotation: (page.rotate + rotation) % 360 })
  container.style.setProperty('--scale-factor', String(scale))
  container.style.setProperty('--total-scale-factor', String(scale))
  const layer = new pdfjs.TextLayer({ textContentSource: page.streamTextContent(), container, viewport })
  await layer.render()
}

export interface LinkBox {
  left: number
  top: number
  width: number
  height: number
  url?: string
  dest?: unknown
}

/** Link annotations mapped to CSS pixels; actions are never executed automatically. */
export async function pageLinks(page: PDFPageProxy, scale: number, rotation = 0): Promise<LinkBox[]> {
  const viewport = page.getViewport({ scale, rotation: (page.rotate + rotation) % 360 })
  const annots = await page.getAnnotations({ intent: 'display' })
  const out: LinkBox[] = []
  for (const a of annots as { subtype?: string; rect?: number[]; url?: string; dest?: unknown }[]) {
    if (a.subtype !== 'Link' || !a.rect) continue
    const [x1, y1] = viewport.convertToViewportPoint(a.rect[0]!, a.rect[1]!) as [number, number]
    const [x2, y2] = viewport.convertToViewportPoint(a.rect[2]!, a.rect[3]!) as [number, number]
    out.push({
      left: Math.min(x1, x2),
      top: Math.min(y1, y2),
      width: Math.abs(x2 - x1),
      height: Math.abs(y2 - y1),
      url: a.url,
      dest: a.dest,
    })
  }
  return out
}

export async function destinationPage(doc: PDFDocumentProxy, dest: unknown): Promise<number | null> {
  try {
    const explicit = typeof dest === 'string' ? await doc.getDestination(dest) : (dest as unknown[])
    if (!explicit || !explicit[0]) return null
    const ref = explicit[0] as { num: number; gen: number } | number
    const idx = typeof ref === 'number' ? ref : await doc.getPageIndex(ref)
    return idx + 1
  } catch {
    return null
  }
}

/** Display size in points (crop box after /Rotate) — the editor's canonical space. */
export function displaySize(page: PDFPageProxy): { width: number; height: number } {
  const v = page.getViewport({ scale: 1 })
  return { width: v.width, height: v.height }
}
