// Copies PDF.js cMaps and standard fonts into public/pdfjs so the viewer works fully
// offline (no CDN). Run automatically before dev/build.
import { cpSync, mkdirSync, existsSync } from 'node:fs'
import { join } from 'node:path'

const root = join(import.meta.dirname, '..')
const src = join(root, 'node_modules', 'pdfjs-dist')
const dst = join(root, 'public', 'pdfjs')
mkdirSync(dst, { recursive: true })
for (const dir of ['cmaps', 'standard_fonts', 'wasm', 'iccs']) {
  const from = join(src, dir)
  if (existsSync(from)) cpSync(from, join(dst, dir), { recursive: true })
}
console.log('pdf.js assets copied to public/pdfjs')
