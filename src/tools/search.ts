import { TOOLS, type ToolDefinition } from './registry'
import en from '@/locales/en.json'
import ar from '@/locales/ar.json'

type ToolText = { name: string; description: string }
const enTools = en.tools as Record<string, ToolText>
const arTools = ar.tools as Record<string, ToolText>

function norm(s: string): string {
  return s
    .toLocaleLowerCase()
    .normalize('NFKD')
    .replace(/[ً-ٰٟ]/g, '') // Arabic diacritics
    .replace(/[أإآ]/g, 'ا')
    .replace(/ى/g, 'ي')
    .replace(/ة/g, 'ه')
}

/** Search tools in both languages regardless of the current UI language. */
export function searchTools(query: string, t?: (k: string) => string): ToolDefinition[] {
  const words = norm(query).split(/\s+/).filter(Boolean)
  if (!words.length) return []
  return TOOLS.filter((tool) => {
    const hay = norm(
      [
        tool.id,
        enTools[tool.id]?.name,
        enTools[tool.id]?.description,
        arTools[tool.id]?.name,
        arTools[tool.id]?.description,
        t?.(`categories.${tool.category}`),
      ].join(' '),
    )
    return words.every((w) => hay.includes(w))
  })
}
