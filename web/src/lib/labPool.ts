// How an event's pool of lab hosts reads on screen. Pure: the panels show these answers.

import type { InstanceMode, Placement } from '../api/platformTypes'

/** The ways of spreading players over several hosts. One host or this server is not a way of
 *  spreading: it is chosen as "Run on" and has no entry here. */
export type Spread = Exclude<Placement, 'single'>

export const SPREAD_LABEL: Record<Spread, string> = {
  load_balance: 'Load balance',
  fill_first: 'Fill first',
}

export const SPREAD_HINT: Record<Spread, string> = {
  load_balance: 'Each new player or team goes to the least full host, so the hosts fill evenly.',
  fill_first: 'New players and teams go to the first host until it reaches the threshold, then to the next one.',
}

/** The way shown for an event's placement: a single place shows the first way, which is what it
 *  becomes when the organizer chooses several hosts. */
export const spreadOf = (placement: Placement): Spread => (placement === 'single' ? 'load_balance' : placement)

export const MODE_LABEL: Record<InstanceMode, string> = {
  dedicated: 'One instance per player or team',
  shared: 'Shared for challenges marked shareable',
}

/** The tone of a load meter: calm, past the event's threshold, or full. */
export function loadTone(percent: number, threshold = 80): 'ok' | 'busy' | 'full' {
  if (percent >= 95) return 'full'
  if (percent >= threshold) return 'busy'
  return 'ok'
}

export const TONE_BAR: Record<ReturnType<typeof loadTone>, string> = {
  ok: 'bg-accent',
  busy: 'bg-warning',
  full: 'bg-danger',
}

/** Moves one host up (-1) or down (+1) in the pool's order; out of range leaves it as it was. */
export function move(order: number[], id: number, by: -1 | 1): number[] {
  const at = order.indexOf(id)
  const to = at + by
  if (at < 0 || to < 0 || to >= order.length) return order
  const next = [...order]
  ;[next[at], next[to]] = [next[to], next[at]]
  return next
}

/** Adds or removes a host, keeping the order of the others; a new one goes last. */
export function toggle(order: number[], id: number, on: boolean): number[] {
  if (on) return order.includes(id) ? order : [...order, id]
  return order.filter((h) => h !== id)
}

/** Tags as typed in a field (commas or spaces), lower case and without repeats. */
export function parseTags(text: string): string[] {
  const out: string[] = []
  for (const raw of text.split(/[\s,]+/)) {
    const t = raw.trim().toLowerCase()
    if (t !== '' && !out.includes(t)) out.push(t)
  }
  return out
}

/** What a VPN cannot run, as a count; the names are one click away. */
export function blockedText(blocked: string[]): string {
  if (blocked.length === 0) return 'All challenges'
  return `${blocked.length} can't run`
}

/** The memory a lab host keeps for the machine when none is set: a tenth, from 1024 to 5120 MB.
 *  The same rule as the lab host's. */
export function defaultKeptMb(totalMb: number): number {
  return Math.min(5120, Math.max(1024, Math.floor(totalMb / 10)))
}
