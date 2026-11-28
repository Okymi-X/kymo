import { describe, expect, it } from 'vitest'
import type { HealthPoint } from '../api/platformTypes'
import { gauges, pct, rows, runs } from './labHealth'

const point = (at: number, over: Partial<HealthPoint> = {}): HealthPoint => ({
  at,
  reachable: true,
  mem_used_mb: 512,
  mem_total_mb: 1024,
  cpu_pct: 10,
  disk_free_mb: 75,
  disk_total_mb: 100,
  running: 2,
  starting: 0,
  fullness: 50,
  guard_active: false,
  ...over,
})

describe('labHealth', () => {
  it('rounds percentages up and knows when a part is unknown', () => {
    expect(pct(1, 3)).toBe(34)
    expect(pct(5, 0)).toBeNull()
    expect(pct(null, 10)).toBeNull()
    expect(pct(20, 10)).toBe(100)
  })

  it('turns samples into percentages and leaves gaps where the host did not answer', () => {
    const r = rows([point(0), point(30, { reachable: false })])
    expect(r[0]).toMatchObject({ fullness: 50, memory: 50, disk: 25, cpu: 10 })
    expect(r[1]).toMatchObject({ fullness: null, memory: null, disk: null, cpu: null })
  })

  it('splits a series into runs at each gap', () => {
    expect(runs([1, 2, null, 3, null, null])).toEqual([
      [
        { i: 0, v: 1 },
        { i: 1, v: 2 },
      ],
      [{ i: 3, v: 3 }],
    ])
    expect(runs([])).toEqual([])
  })

  it('shows an older host without memory as unknown, not zero', () => {
    const g = gauges({ mem_total_mb: null, mem_used_mb: null, memory_starting_mb: null, disk_total_mb: null, disk_free_mb: null, cpu_pct: null, running: 1, starting: 0, max_instances: 10, fullness: 10, guard_active: false, estimated: true })
    expect(g.map((x) => x.value)).toEqual([10, null, null, null])
  })
})
