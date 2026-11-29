// How an event's pool of lab hosts reads on screen. Pure: the panels show these answers.

import type { InstanceMode, Placement } from '../api/platformTypes'

export const PLACEMENT_LABEL: Record<Placement, string> = {
  single: 'One lab host',
  load_balance: 'Load balance',
  fill_first: 'Fill first',
}

export const PLACEMENT_HINT: Record<Placement, string> = {
  single: 'Every instance runs on the one lab host chosen above.',
  load_balance: 'Each new player or team goes to the least full host, so the hosts fill evenly.',
  fill_first: 'New players and teams go to the first host until it reaches the threshold, then to the next one.',
}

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
