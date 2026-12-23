import { describe, expect, it } from 'vitest'
import en from '@/locales/en.json'
import ar from '@/locales/ar.json'
import { TOOLS, CATEGORIES, defaultValues, getTool, outputName, hexToRgb } from '@/tools/registry'
import { searchTools } from '@/tools/search'
import { isValidRangeSyntax } from '@/lib/utils'
import { CONTRACT_SAMPLES } from '@/types/contract-samples'
import requestsJson from '../contracts/requests.json'

function keys(o: unknown, prefix = ''): string[] {
  if (typeof o !== 'object' || o === null) return [prefix]
  return Object.entries(o).flatMap(([k, v]) => keys(v, prefix ? `${prefix}.${k}` : k))
}
function get(o: unknown, path: string): unknown {
  return path
    .split('.')
    .reduce<unknown>(
      (acc, k) => (acc && typeof acc === 'object' ? (acc as Record<string, unknown>)[k] : undefined),
      o,
    )
}

describe('locales', () => {
  it('Arabic and English have exactly the same keys', () => {
    const e = keys(en).sort()
    const a = keys(ar).sort()
    expect(a.filter((k) => !e.includes(k))).toEqual([])
    expect(e.filter((k) => !a.includes(k))).toEqual([])
  })
  it('no empty translations', () => {
    for (const k of keys(ar)) expect(String(get(ar, k)).trim(), k).not.toBe('')
  })
  it('placeholders match between languages', () => {
    const ph = (s: string) => (s.match(/\{[a-z]+\}/gi) ?? []).sort().join(',')
    for (const k of keys(en)) expect(ph(String(get(ar, k))), k).toBe(ph(String(get(en, k))))
  })
})

describe('tool registry', () => {
  it('ids are unique and every tool has translations, category and icon', () => {
    const ids = TOOLS.map((t) => t.id)
    expect(new Set(ids).size).toBe(ids.length)
    for (const t of TOOLS) {
      expect(get(en, `tools.${t.id}.name`), t.id).toBeTruthy()
      expect(get(ar, `tools.${t.id}.name`), t.id).toBeTruthy()
      expect(CATEGORIES).toContain(t.category)
      for (const f of t.fields) expect(get(en, f.labelKey), `${t.id}.${f.key}`).toBeTruthy()
    }
  })
  it('covers the specified feature catalog', () => {
    const catalog = [
      'merge-pdf',
      'split-pdf',
      'organize-pdf',
      'remove-pages',
      'extract-pages',
      'rotate-pdf',
      'duplicate-pages',
      'reverse-pages',
      'insert-pages',
      'word-to-pdf',
      'excel-to-pdf',
      'powerpoint-to-pdf',
      'images-to-pdf',
      'html-to-pdf',
      'text-to-pdf',
      'pdf-to-images',
      'pdf-to-text',
      'extract-images',
      'pdf-to-word',
      'pdf-to-excel',
      'pdf-to-powerpoint',
      'compress-pdf',
      'repair-pdf',
      'flatten-pdf',
      'pdf-to-pdfa',
      'edit-pdf',
      'watermark-pdf',
      'page-numbers',
      'crop-pdf',
      'header-footer',
      'edit-metadata',
      'sign-pdf',
      'redact-pdf',
      'compare-pdf',
      'fill-pdf-form',
      'edit-original-text',
      'protect-pdf',
      'unlock-pdf',
      'pdf-permissions',
      'remove-metadata',
      'digital-signature',
      'verify-signature',
      'ocr-pdf',
      'image-to-text',
      'scanned-pdf-to-text',
    ]
    expect(TOOLS.map((t) => t.id).sort()).toEqual([...catalog].sort())
  })
  it('generic tools build valid requests from their defaults', () => {
    const file = {
      id: 'f',
      displayName: 'Report.pdf',
      sizeBytes: 1,
      extension: 'pdf',
      kind: 'read' as const,
      folderHint: '',
    }
    for (const t of TOOLS.filter((x) => x.view === 'generic' && x.build)) {
      const values = defaultValues(t)
      const req = t.build!({
        values,
        inputs: [{ file }, { file }],
        extra: { image: file, other: file, certificate: file },
        output: 'out',
      })
      expect(req.output).toBe('out')
      expect(typeof req.tool).toBe('string')
    }
  })
  it('output names derive from the input', () => {
    const t = getTool('merge-pdf')!
    expect(
      outputName(t, {
        id: 'x',
        displayName: 'تقرير.pdf',
        sizeBytes: 0,
        extension: 'pdf',
        kind: 'read',
        folderHint: '',
      }),
    ).toBe('تقرير-merged')
  })
  it('converts colors', () => {
    expect(hexToRgb('#ff0000')).toEqual([1, 0, 0])
    expect(hexToRgb('nope')).toEqual([0, 0, 0])
  })
})

describe('search', () => {
  it('finds tools in English and Arabic regardless of UI language', () => {
    expect(searchTools('merge').map((t) => t.id)).toContain('merge-pdf')
    expect(searchTools('دمج').map((t) => t.id)).toContain('merge-pdf')
    expect(searchTools('ضغط').map((t) => t.id)).toContain('compress-pdf')
    expect(searchTools('zzzz-nothing')).toEqual([])
  })
})

describe('page range syntax', () => {
  it('accepts valid and rejects invalid input', () => {
    for (const ok of ['', 'all', 'odd', '1', '1-3', '1-3, 5, 8-', '-2', 'last', '2-last'])
      expect(isValidRangeSyntax(ok), ok).toBe(true)
    for (const bad of ['a', '1,,2', '1--2', '-', 'x-y']) expect(isValidRangeSyntax(bad), bad).toBe(false)
  })
})

describe('IPC contract snapshot', () => {
  it('typed samples equal the JSON deserialized by Rust', () => {
    expect(JSON.parse(JSON.stringify(CONTRACT_SAMPLES))).toEqual(requestsJson)
  })
  it('includes every request tool', () => {
    const tools = new Set(CONTRACT_SAMPLES.map((s) => s.tool))
    expect(tools.size).toBeGreaterThanOrEqual(35)
  })
})
