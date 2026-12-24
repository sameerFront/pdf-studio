// Geometry of the resize handles in Edit PDF (display points, y down).
import type { EditItem } from '@/types/contracts'

export type Handle = 'nw' | 'n' | 'ne' | 'e' | 'se' | 's' | 'sw' | 'w' | 'start' | 'end'
export interface HandlePos {
  id: Handle
  x: number
  y: number
}
interface Box {
  x: number
  y: number
  width: number
  height: number
}
type Point = { x: number; y: number }

const MIN = 4
export const TEXT_LINE = 1.566

function boxOf(it: EditItem, textWidth: number): Box | null {
  if (it.type === 'shape' && it.shape === 'ink') {
    const xs = it.points.map((p) => p[0])
    const ys = it.points.map((p) => p[1])
    const x = Math.min(...xs)
    const y = Math.min(...ys)
    return { x, y, width: Math.max(...xs) - x, height: Math.max(...ys) - y }
  }
  if (it.type === 'text')
    return {
      x: it.x,
      y: it.y,
      width: textWidth,
      height: it.text.split('\n').length * it.size * TEXT_LINE,
    }
  if ('width' in it && 'x' in it) return { x: it.x, y: it.y, width: it.width, height: it.height }
  return null
}

const corner = (b: Box, id: Handle): Point => ({
  x: id.includes('w') ? b.x : id.includes('e') ? b.x + b.width : b.x + b.width / 2,
  y: id.includes('n') ? b.y : id.includes('s') ? b.y + b.height : b.y + b.height / 2,
})

/** Handles of an item; none for comments, whose icon has a fixed size. */
export function handlesOf(it: EditItem, textWidth = 0): HandlePos[] {
  if (it.type === 'note') return []
  if (it.type === 'shape' && it.shape === 'line')
    return [
      { id: 'start', x: it.x1, y: it.y1 },
      { id: 'end', x: it.x2, y: it.y2 },
    ]
  const b = boxOf(it, textWidth)
  if (!b) return []
  const ids: Handle[] =
    it.type === 'text'
      ? ['se']
      : it.type === 'shape' && it.shape === 'ink'
        ? ['nw', 'ne', 'se', 'sw']
        : ['nw', 'n', 'ne', 'e', 'se', 's', 'sw', 'w']
  return ids.map((id) => ({ id, ...corner(b, id) }))
}

/** `orig` with its handle `id` dragged to `p`; the opposite side stays where it is. */
export function resized<T extends EditItem>(orig: T, id: Handle, p: Point, keepRatio: boolean): T {
  const it = JSON.parse(JSON.stringify(orig)) as T
  if (it.type === 'shape' && it.shape === 'line') {
    if (id === 'start') {
      it.x1 = p.x
      it.y1 = p.y
    } else {
      it.x2 = p.x
      it.y2 = p.y
    }
    return it
  }
  if (it.type === 'text') {
    const size = (p.y - it.y) / (it.text.split('\n').length * TEXT_LINE)
    it.size = Math.round(Math.min(400, Math.max(4, size)) * 2) / 2
    return it
  }
  const b = boxOf(it, 0)
  if (!b) return it
  let width = id.includes('e') ? p.x - b.x : id.includes('w') ? b.x + b.width - p.x : b.width
  let height = id.includes('s') ? p.y - b.y : id.includes('n') ? b.y + b.height - p.y : b.height
  width = Math.max(MIN, width)
  height = Math.max(MIN, height)
  if (keepRatio && id.length === 2 && b.width > 0 && b.height > 0) {
    const k = Math.max(width / b.width, height / b.height)
    width = b.width * k
    height = b.height * k
  }
  const x = id.includes('w') ? b.x + b.width - width : b.x
  const y = id.includes('n') ? b.y + b.height - height : b.y
  if (it.type === 'shape' && it.shape === 'ink') {
    const kx = b.width > 0 ? width / b.width : 1
    const ky = b.height > 0 ? height / b.height : 1
    it.points = it.points.map(([px, py]) => [x + (px - b.x) * kx, y + (py - b.y) * ky])
  } else if ('width' in it && 'x' in it) {
    Object.assign(it, { x, y, width, height })
  }
  return it
}
