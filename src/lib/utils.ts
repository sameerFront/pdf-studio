import { type ClassValue, clsx } from 'clsx'
import { twMerge } from 'tailwind-merge'

export function cn(...inputs: ClassValue[]) {
  return twMerge(clsx(inputs))
}

export function formatBytes(n: number, t: (k: string, p: Record<string, unknown>) => string): string {
  if (n < 1024) return t('common.bytes', { n })
  if (n < 1024 * 1024) return t('common.kb', { n: (n / 1024).toFixed(1) })
  return t('common.mb', { n: (n / 1024 / 1024).toFixed(1) })
}

/** Client-side page-range syntax check (Rust re-validates against the real page count). */
export function isValidRangeSyntax(s: string): boolean {
  const v = s.trim()
  if (v === '' || /^(all|odd|even)$/i.test(v)) return true
  return v
    .split(',')
    .every((tok) => /^\s*(\d+|last)?\s*-?\s*(\d+|last)?\s*$/i.test(tok) && /\d|last/i.test(tok))
}

export function stem(name: string): string {
  return name.replace(/\.[^.]+$/, '')
}

/**
 * Parse a page selection ("1-3, 5, 8-", "last", "odd", "even", "all") into a set of
 * 1-based page numbers within `count`. Returns null when the syntax is invalid.
 * Out-of-range numbers are ignored (the user is still typing).
 */
export function parsePageSet(s: string, count: number): Set<number> | null {
  const out = new Set<number>()
  const v = s.trim().toLowerCase()
  if (v === '') return out
  if (!isValidRangeSyntax(v)) return null
  const all = Array.from({ length: count }, (_, i) => i + 1)
  if (v === 'all') return new Set(all)
  if (v === 'odd') return new Set(all.filter((p) => p % 2 === 1))
  if (v === 'even') return new Set(all.filter((p) => p % 2 === 0))
  const num = (x: string, def: number) => {
    const t = x.trim()
    if (t === '') return def
    return t === 'last' ? count : Number(t)
  }
  for (const tok of v.split(',')) {
    if (tok.includes('-')) {
      const [a = '', b = ''] = tok.split('-')
      let start = num(a, 1)
      let end = num(b, count)
      if (start > end) [start, end] = [end, start]
      for (let p = Math.max(1, start); p <= Math.min(count, end); p++) out.add(p)
    } else {
      const p = num(tok, NaN)
      if (p >= 1 && p <= count) out.add(p)
    }
  }
  return out
}

/** Compact, sorted range text for a set of pages: {1,2,3,5,7,8} → "1-3, 5, 7-8". */
export function formatPageSet(pages: Iterable<number>): string {
  const v = [...new Set(pages)].sort((a, b) => a - b)
  const parts: string[] = []
  for (let i = 0; i < v.length;) {
    let j = i
    while (j + 1 < v.length && v[j + 1] === v[j]! + 1) j++
    parts.push(j > i ? `${v[i]}-${v[j]}` : `${v[i]}`)
    i = j + 1
  }
  return parts.join(', ')
}
