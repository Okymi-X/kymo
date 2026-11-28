import { describe, expect, it } from 'vitest'
import { fraction, share, unitCount, unitHeading } from './units'

describe('units', () => {
  it('names the column after what is counted', () => {
    expect(unitHeading('flags')).toBe('Flags')
    expect(unitHeading('answers')).toBe('Answers')
    expect(unitCount(1, 'answers')).toBe('1 answer')
    expect(unitCount(7, 'flags')).toBe('7 flags')
  })

  it('shows done over total', () => {
    expect(fraction(7, 12)).toBe('7/12')
    expect(fraction(12, 12)).toBe('12/12')
    expect(fraction(2, 3)).toBe('2/3')
  })

  it('never shows done above the total', () => {
    for (const [done, total] of [
      [13, 12],
      [5, 0],
      [-1, 4],
    ]) {
      const [shown, of] = fraction(done, total).split('/').map(Number)
      expect(shown).toBeLessThanOrEqual(of)
      expect(share(done, total)).toBeLessThanOrEqual(100)
      expect(share(done, total)).toBeGreaterThanOrEqual(0)
    }
    expect(share(6, 12)).toBe(50)
    expect(share(0, 0)).toBe(0)
  })
})
