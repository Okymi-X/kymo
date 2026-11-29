import { describe, expect, it } from 'vitest'
import { blockedText, defaultKeptMb, loadTone, move, parseTags, toggle } from './labPool'

describe('lab pool', () => {
  it('reads the load as calm, past the threshold, or full', () => {
    expect(loadTone(10)).toBe('ok')
    expect(loadTone(80)).toBe('busy')
    expect(loadTone(60, 50)).toBe('busy')
    expect(loadTone(95)).toBe('full')
  })

  it('moves a host within the order and never out of it', () => {
    expect(move([1, 2, 3], 3, -1)).toEqual([1, 3, 2])
    expect(move([1, 2, 3], 1, -1)).toEqual([1, 2, 3])
    expect(move([1, 2, 3], 3, 1)).toEqual([1, 2, 3])
    expect(move([1, 2], 9, 1)).toEqual([1, 2])
  })

  it('adds a host last and removes one without reordering the rest', () => {
    expect(toggle([2, 1], 3, true)).toEqual([2, 1, 3])
    expect(toggle([2, 1], 1, true)).toEqual([2, 1])
    expect(toggle([2, 1, 3], 1, false)).toEqual([2, 3])
  })

  it('reads tags typed with commas or spaces', () => {
    expect(parseTags(' Docker, vm  windows,docker ')).toEqual(['docker', 'vm', 'windows'])
    expect(parseTags('')).toEqual([])
  })
})

describe('blockedText', () => {
  it('says all challenges when nothing is blocked', () => {
    expect(blockedText([])).toBe('All challenges')
  })
  it('gives only the count of what a VPN cannot run', () => {
    expect(blockedText(['Windows AD'])).toBe("1 can't run")
    expect(blockedText(['A', 'B', 'C'])).toBe("3 can't run")
  })
})

describe('defaultKeptMb', () => {
  it('is a tenth of the memory, at least 1 GB and at most 5 GB', () => {
    expect(defaultKeptMb(4096)).toBe(1024)
    expect(defaultKeptMb(32768)).toBe(3276)
    expect(defaultKeptMb(262144)).toBe(5120)
  })
})
