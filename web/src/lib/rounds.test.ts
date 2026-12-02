import { describe, expect, it } from 'vitest'
import type { RoundsView } from '../api/platformTypes'
import { clock, roundProblem, roundState, roundTitle, roundLine, roundTrack, roundWhen } from './rounds'

describe('round clock', () => {
  it('shows minutes and seconds, and hours from one hour', () => {
    expect(clock(0)).toBe('00:00')
    expect(clock(41 * 60 + 20)).toBe('41:20')
    expect(clock(55 * 60)).toBe('55:00')
    expect(clock(3600 + 5 * 60)).toBe('1:05:00')
    expect(clock(-30)).toBe('00:00')
  })
  it('names a round with its number, the total and its name', () => {
    expect(roundTitle({ number: 2, name: '' }, 3)).toBe('Round 2 of 3')
    expect(roundTitle({ number: 2, name: 'Manche 2' }, 3)).toBe('Round 2 of 3 · Manche 2')
  })
})

describe('what the panel says', () => {
  const view = (current: RoundsView['current'], next: RoundsView['next'], total = 3): RoundsView => ({ total, rounds: [], current, next })
  const r = (number: number, started: number | null) => ({ number, name: '', minutes: 55, started_at: started, starts_at: started, ends_at: started === null ? null : started + 3300, min_flags: null })
  it('counts down the running round', () => {
    expect(roundState(view(r(1, 1000), r(2, 5000)), 1000 + 600)).toEqual({ kind: 'running', title: 'Round 1 of 3', left: 2700 })
  })
  it('rests between two rounds once time is up, counting to the next start', () => {
    expect(roundState(view(r(1, 1000), r(2, 5000)), 1000 + 3300 + 60)).toEqual({ kind: 'rest', title: 'Round 2 of 3', minutes: 55, startsIn: 5000 - 4360 })
  })
  it('rests without a countdown when the next round is started by hand', () => {
    expect(roundState(view(r(1, 1000), r(2, null)), 1000 + 3300 + 60)).toEqual({ kind: 'rest', title: 'Round 2 of 3', minutes: 55, startsIn: null })
  })
  it('says time is up for the last round', () => {
    expect(roundState(view(r(3, 1000), null), 1000 + 3300).kind).toBe('over')
  })
  it('announces the first round before it starts, and a rest after one ended by hand', () => {
    expect(roundState(view(null, r(1, null)), 0)).toEqual({ kind: 'next', title: 'Round 1 of 3', minutes: 55, startsIn: null })
    expect(roundState(view(null, r(1, 5000)), 4000)).toEqual({ kind: 'next', title: 'Round 1 of 3', minutes: 55, startsIn: 1000 })
    expect(roundState(view(null, r(2, 9000)), 4000).kind).toBe('rest')
    expect(roundState(view(null, null), 0)).toEqual({ kind: 'done' })
  })
  it('draws the track: done, running, waiting', () => {
    expect(roundTrack(view(r(2, 1), r(3, null)))).toEqual(['done', 'running', 'waiting'])
    expect(roundTrack(view(null, r(1, null)))).toEqual(['waiting', 'waiting', 'waiting'])
    expect(roundTrack(view(null, r(2, 9)))).toEqual(['done', 'waiting', 'waiting'])
    expect(roundTrack(view(null, null))).toEqual(['done', 'done', 'done'])
  })
})

describe('when a round starts', () => {
  it('says so when an organizer starts it by hand', () => {
    expect(roundWhen(null, 0)).toBe('starts when the organizers say')
  })
  it('gives a time of day for a set start', () => {
    expect(roundWhen(1_767_225_600, 1_767_225_600)).toMatch(/\d{1,2}[:.]\d{2}/)
  })
})

describe('the line for a round in the list', () => {
  const base = { number: 1, name: '', minutes: 2, started_at: null, starts_at: null, ends_at: null, min_flags: null }
  it('says when it starts, that it is in progress, and how long it lasted', () => {
    expect(roundLine({ ...base, state: 'waiting' }, 0)).toBe('starts when the organizers say · 2 min')
    expect(roundLine({ ...base, state: 'running' }, 0)).toBe('in progress · 2 min')
    expect(roundLine({ ...base, state: 'over', lasted_secs: 120 }, 0)).toBe('ended · lasted 2 min')
    expect(roundLine({ ...base, state: 'over', lasted_secs: 45 }, 0)).toBe('ended · lasted 45 s')
    expect(roundLine({ ...base, state: 'over', lasted_secs: null }, 0)).toBe('ended · lasted 2 min')
  })
  it('gives a time of day for a set start', () => {
    expect(roundLine({ ...base, state: 'waiting', starts_at: 1_767_225_600 }, 1_767_225_600)).toMatch(/^starts .*\d.* · 2 min$/)
  })
})

describe('round setup problems', () => {
  const row = (extra: Partial<{ name: string; minutes: string; at: string; keep: string; min: string }> = {}) => ({ name: '', minutes: '55', at: '', keep: '', min: '', ...extra })
  it('needs a round, and whole minutes from 1 to 720', () => {
    expect(roundProblem([])).toMatch(/at least one/)
    expect(roundProblem([row()])).toBeNull()
    expect(roundProblem([row({ minutes: '0' })])).toMatch(/Round 1/)
    expect(roundProblem([row(), row({ minutes: '1.5' })])).toMatch(/Round 2/)
    expect(roundProblem([row({ name: 'x'.repeat(61) })])).toMatch(/name/)
  })
  it('takes how many places continue as a whole number, or nothing', () => {
    expect(roundProblem([row({ keep: '100' })])).toBeNull()
    expect(roundProblem([row({ keep: '0' })])).toMatch(/places/)
    expect(roundProblem([row({ keep: '2.5' })])).toMatch(/places/)
  })
  it('takes a minimum of flags as a whole number, or nothing', () => {
    expect(roundProblem([row({ min: '3' })])).toBeNull()
    expect(roundProblem([row({ min: '0' })])).toMatch(/minimum/)
    expect(roundProblem([row({ min: 'x' })])).toMatch(/minimum/)
  })
  it('starts a round after the previous one is over', () => {
    expect(roundProblem([row({ at: '2026-12-05T20:00' }), row({ at: '2026-12-05T21:00' })])).toBeNull()
    expect(roundProblem([row({ at: '2026-12-05T20:00' }), row({ at: '2026-12-05T20:30' })])).toMatch(/starts before round 1 is over/)
    expect(roundProblem([row({ at: '2026-12-05T20:00' }), row(), row({ at: '2026-12-05T22:00' })])).toBeNull()
  })
})
