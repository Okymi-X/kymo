import { describe, expect, it } from 'vitest'
import { fetchPageFor, offsetIn, viewRange, viewRows } from './paging'

describe('paging', () => {
  it('fetches again only on the third screen page', () => {
    expect([1, 2, 3, 4, 5].map((p) => fetchPageFor(p))).toEqual([1, 1, 2, 2, 3])
    expect([1, 2, 3, 4].map((p) => offsetIn(p))).toEqual([0, 25, 0, 25])
  })
  it('cuts a screen page out of the fetched chunk', () => {
    const chunk = Array.from({ length: 50 }, (_, i) => i + 1)
    expect(viewRows(chunk, 1, 2)).toEqual(chunk.slice(25))
    expect(viewRows(chunk, 1, 3)).toEqual([])
    expect(viewRows(chunk.map((n) => n + 50), 2, 3)[0]).toBe(51)
  })
  it('says which rows a page shows', () => {
    expect(viewRange(1830, 2)).toEqual({ from: 26, to: 50, pages: 74 })
    expect(viewRange(0, 1)).toEqual({ from: 0, to: 0, pages: 1 })
    expect(viewRange(30, 9)).toEqual({ from: 26, to: 30, pages: 2 })
  })
})
