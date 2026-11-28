// How a lab host's health history reads on the monitor. Pure: the tab draws these answers.

import type { HealthPoint, LabHostHealth } from '../api/platformTypes'

/** A percentage, rounded up, or null when a part is unknown. */
export function pct(used: number | null, total: number | null): number | null {
  if (used === null || total === null || total <= 0) return null
  return Math.min(100, Math.ceil((used * 100) / total))
}

export interface HealthRow {
  at: number
  reachable: boolean
  fullness: number | null
  memory: number | null
  disk: number | null
  cpu: number | null
  running: number | null
  guard: boolean
}

/** Every sample as percentages; an unreachable sample has none, so the lines break there. */
export function rows(points: HealthPoint[]): HealthRow[] {
  return points.map((p) => ({
    at: p.at,
    reachable: p.reachable,
    fullness: p.reachable ? p.fullness : null,
    memory: p.reachable ? pct(p.mem_used_mb, p.mem_total_mb) : null,
    disk: p.reachable && p.disk_total_mb !== null && p.disk_free_mb !== null ? pct(p.disk_total_mb - p.disk_free_mb, p.disk_total_mb) : null,
    cpu: p.reachable ? p.cpu_pct : null,
    running: p.reachable ? p.running : null,
    guard: p.guard_active,
  }))
}

/** Polyline runs of one series: a gap (null) starts a new run. */
export function runs(values: (number | null)[]): { i: number; v: number }[][] {
  const out: { i: number; v: number }[][] = []
  let current: { i: number; v: number }[] = []
  values.forEach((v, i) => {
    if (v === null) {
      if (current.length > 0) out.push(current)
      current = []
    } else current.push({ i, v })
  })
  if (current.length > 0) out.push(current)
  return out
}

/** The gauges of a host now. */
export function gauges(h: LabHostHealth): { label: string; value: number | null }[] {
  return [
    { label: 'Fullness', value: h.fullness },
    { label: 'Memory', value: pct(h.mem_used_mb, h.mem_total_mb) },
    { label: 'Disk', value: h.disk_total_mb !== null && h.disk_free_mb !== null ? pct(h.disk_total_mb - h.disk_free_mb, h.disk_total_mb) : null },
    { label: 'CPU', value: h.cpu_pct },
  ]
}

export const RANGES = [
  { id: '6h', label: '6 hours', secs: 6 * 3600 },
  { id: '48h', label: '48 hours', secs: 48 * 3600 },
  { id: '7d', label: '7 days', secs: 7 * 86400 },
  { id: '30d', label: '30 days', secs: 30 * 86400 },
] as const
