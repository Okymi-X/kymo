import { describe, expect, it } from 'vitest'
import { getReady, readySummary } from './getReady'

describe('getReady', () => {
  it('starts with nothing done and counts only what the page can check', () => {
    const steps = getReady({ has_profile: false, connected: false })
    expect(steps.map((s) => s.done)).toEqual([null, false, false])
    expect(readySummary(steps)).toEqual({ done: 0, of: 2, ready: false })
  })
  it('is ready once the profile is downloaded and the tunnel is up', () => {
    expect(readySummary(getReady({ has_profile: true, connected: false }))).toEqual({ done: 1, of: 2, ready: false })
    expect(readySummary(getReady({ has_profile: true, connected: true }))).toEqual({ done: 2, of: 2, ready: true })
  })
  it('never counts a connection without a profile', () => {
    expect(getReady({ has_profile: false, connected: true })[2]?.done).toBe(false)
  })
})
