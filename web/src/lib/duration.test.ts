import { describe, expect, it } from 'vitest'
import { formatDuration } from './duration'

describe('formatDuration', () => {
  it('says minutes under an hour, then hours', () => {
    expect(formatDuration(1800)).toBe('30 min')
    expect(formatDuration(3600)).toBe('1 hour')
    expect(formatDuration(5400)).toBe('1 h 30')
    expect(formatDuration(7200)).toBe('2 hours')
  })
})
