import { describe, expect, it } from 'vitest'
import { handlesOf, resized } from '@/features/edit/resize'
import type { EditItem } from '@/types/contracts'

const rect = {
  type: 'shape',
  shape: 'rect',
  page: 1,
  x: 100,
  y: 100,
  width: 80,
  height: 40,
  stroke: [0, 0, 0],
  fill: null,
  strokeWidth: 1,
  opacity: 1,
} as unknown as EditItem

describe('resize handles', () => {
  it('drags one side or corner and keeps the opposite one', () => {
    expect(handlesOf(rect).map((h) => h.id)).toHaveLength(8)
    expect(resized(rect, 'se', { x: 200, y: 170 }, false)).toMatchObject({
      x: 100,
      y: 100,
      width: 100,
      height: 70,
    })
    expect(resized(rect, 'nw', { x: 90, y: 80 }, false)).toMatchObject({
      x: 90,
      y: 80,
      width: 90,
      height: 60,
    })
    expect(resized(rect, 'e', { x: 150, y: 999 }, false)).toMatchObject({ width: 50, height: 40 })
  })
  it('keeps proportions when asked and never collapses', () => {
    expect(resized(rect, 'se', { x: 260, y: 110 }, true)).toMatchObject({ width: 160, height: 80 })
    const tiny = resized(rect, 'nw', { x: 500, y: 500 }, false)
    expect(tiny).toMatchObject({ x: 176, y: 136, width: 4, height: 4 })
  })
  it('moves line ends, scales drawings and text', () => {
    const line = { ...rect, shape: 'line', x1: 0, y1: 0, x2: 10, y2: 10 } as unknown as EditItem
    expect(resized(line, 'end', { x: 50, y: 5 }, false)).toMatchObject({ x1: 0, y1: 0, x2: 50, y2: 5 })
    const ink = {
      type: 'shape',
      shape: 'ink',
      page: 1,
      points: [
        [10, 10],
        [20, 30],
      ],
      stroke: [0, 0, 0],
      strokeWidth: 1,
    } as unknown as EditItem
    expect(resized(ink, 'se', { x: 30, y: 50 }, false)).toMatchObject({
      points: [
        [10, 10],
        [30, 50],
      ],
    })
    const text = {
      type: 'text',
      page: 1,
      x: 0,
      y: 0,
      text: 'a\nb',
      size: 10,
      color: [0, 0, 0],
    } as unknown as EditItem
    expect(handlesOf(text, 50)).toMatchObject([{ id: 'se', x: 50 }])
    expect(resized(text, 'se', { x: 0, y: 62.64 }, false)).toMatchObject({ size: 20 })
    expect(
      handlesOf({ type: 'note', page: 1, x: 0, y: 0, text: '', color: [0, 0, 0] } as unknown as EditItem),
    ).toEqual([])
  })
})
