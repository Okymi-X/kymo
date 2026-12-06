import { describe, expect, it } from 'vitest'
import { createCoalescer } from './coalesce'

/** A clock the test moves by hand. */
function clock() {
  let now = 0
  const timers = new Map<number, { at: number; fn: () => void }>()
  let next = 1
  return {
    setTimer: (fn: () => void, ms: number) => {
      const id = next++
      timers.set(id, { at: now + ms, fn })
      return id
    },
    clearTimer: (id: unknown) => void timers.delete(id as number),
    advance(ms: number) {
      now += ms
      for (const [id, t] of [...timers]) {
        if (t.at <= now) {
          timers.delete(id)
          t.fn()
        }
      }
    },
    waiting: () => timers.size,
  }
}

describe('createCoalescer', () => {
  it('turns a burst of signals into one refresh after the delay', () => {
    const c = clock()
    let runs = 0
    const gate = createCoalescer(() => runs++, { minMs: 10_000, maxMs: 15_000, random: () => 0.5, ...c })
    for (let i = 0; i < 40; i++) gate.request()
    expect(c.waiting()).toBe(1)
    c.advance(12_499)
    expect(runs).toBe(0)
    c.advance(2)
    expect(runs).toBe(1)
    expect(gate.pending()).toBe(false)
  })

  it('spreads pages over the window with a random delay', () => {
    const c = clock()
    let runs = 0
    const early = createCoalescer(() => runs++, { minMs: 10_000, maxMs: 15_000, random: () => 0, ...c })
    const late = createCoalescer(() => runs++, { minMs: 10_000, maxMs: 15_000, random: () => 0.999, ...c })
    early.request()
    late.request()
    c.advance(10_000)
    expect(runs).toBe(1)
    c.advance(5_000)
    expect(runs).toBe(2)
  })

  it('starts again after it fired, for the next change', () => {
    const c = clock()
    let runs = 0
    const gate = createCoalescer(() => runs++, { minMs: 1_000, maxMs: 1_000, ...c })
    gate.request()
    c.advance(1_000)
    gate.request()
    c.advance(1_000)
    expect(runs).toBe(2)
  })

  it('drops a waiting refresh when the page refreshed by itself', () => {
    const c = clock()
    let runs = 0
    const gate = createCoalescer(() => runs++, { minMs: 10_000, maxMs: 15_000, ...c })
    gate.request()
    gate.cancel()
    c.advance(60_000)
    expect(runs).toBe(0)
    expect(gate.pending()).toBe(false)
    gate.cancel()
    gate.request()
    c.advance(15_000)
    expect(runs).toBe(1)
  })
})
