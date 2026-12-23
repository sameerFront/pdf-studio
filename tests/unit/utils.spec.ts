import { describe, expect, it } from 'vitest'
import { formatPageSet, parsePageSet } from '@/lib/utils'

describe('page sets for the visual page remover', () => {
  it('parses ranges within the page count', () => {
    expect([...parsePageSet('1-3, 5, 8-', 9)!].sort((a, b) => a - b)).toEqual([1, 2, 3, 5, 8, 9])
    expect([...parsePageSet('last', 4)!]).toEqual([4])
    expect([...parsePageSet('even', 5)!]).toEqual([2, 4])
    expect(parsePageSet('', 5)!.size).toBe(0)
    expect([...parsePageSet('12, 2', 5)!]).toEqual([2])
    expect(parsePageSet('1-x', 5)).toBeNull()
  })
  it('formats marked pages compactly and round-trips', () => {
    expect(formatPageSet([7, 1, 2, 3, 5, 8])).toBe('1-3, 5, 7-8')
    expect(formatPageSet([])).toBe('')
    const s = new Set([2, 3, 4, 9])
    expect(parsePageSet(formatPageSet(s), 10)).toEqual(s)
  })
})
