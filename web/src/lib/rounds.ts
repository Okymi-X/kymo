import type { RoundClock, RoundsView } from '../api/platformTypes'
import { fromLocalInput } from './platform'

/** Seconds as a clock: "41:20", or "1:05:00" from an hour up. Never below zero. */
export function clock(seconds: number): string {
  const s = Math.max(0, Math.floor(seconds))
  const h = Math.floor(s / 3600)
  const m = Math.floor((s % 3600) / 60)
  const sec = s % 60
  const two = (n: number) => String(n).padStart(2, '0')
  return h > 0 ? `${h}:${two(m)}:${two(sec)}` : `${two(m)}:${two(sec)}`
}

/** "Round 2 of 3", with its name when it has one: "Round 2 of 3 · Manche 2". */
export function roundTitle(r: Pick<RoundClock, 'number' | 'name'>, total: number): string {
  return `Round ${r.number} of ${total}${r.name ? ` · ${r.name}` : ''}`
}

/** What the rounds panel shows now. */
export type RoundState =
  | { kind: 'running'; title: string; left: number }
  /** The last round's time is up. */
  | { kind: 'over'; title: string }
  /** Between two rounds: the rest before the next one, with a countdown when its start is set. */
  | { kind: 'rest'; title: string; minutes: number; startsIn: number | null }
  /** Before the first round. */
  | { kind: 'next'; title: string; minutes: number; startsIn: number | null }
  | { kind: 'done' }

export function roundState(view: RoundsView, nowSeconds: number): RoundState {
  const startsIn = (r: RoundClock) => (r.starts_at === null ? null : Math.max(0, r.starts_at - nowSeconds))
  if (view.current) {
    const left = (view.current.ends_at ?? nowSeconds) - nowSeconds
    const title = roundTitle(view.current, view.total)
    if (left > 0) return { kind: 'running', title, left }
    // Time is up: the rest before the next round, which is the gap to its start.
    if (view.next) return { kind: 'rest', title: roundTitle(view.next, view.total), minutes: view.next.minutes, startsIn: startsIn(view.next) }
    return { kind: 'over', title }
  }
  if (view.next) {
    const kind = view.next.number > 1 ? 'rest' : 'next'
    return { kind, title: roundTitle(view.next, view.total), minutes: view.next.minutes, startsIn: startsIn(view.next) }
  }
  return { kind: 'done' }
}

/** How each round stands, for the track: done, running or waiting. */
export function roundTrack(view: RoundsView): ('done' | 'running' | 'waiting')[] {
  const at = view.current?.number ?? (view.next ? view.next.number - 1 : view.total)
  return Array.from({ length: view.total }, (_, i) => {
    const n = i + 1
    if (view.current && n === view.current.number) return 'running'
    return n <= at ? 'done' : 'waiting'
  })
}

/** The next-round countdown opens as a modal when it is this close, in seconds. */
export const MODAL_WITHIN = 15 * 60

/** When a round starts, for a player: the time (with the day when it is not today), or a line when it is started by hand. */
export function roundWhen(startsAt: number | null, nowSeconds: number): string {
  if (startsAt === null) return 'starts when the organizers say'
  const at = new Date(startsAt * 1000)
  const time = at.toLocaleTimeString([], { hour: '2-digit', minute: '2-digit' })
  const sameDay = at.toDateString() === new Date(nowSeconds * 1000).toDateString()
  return sameDay ? time : `${at.toLocaleDateString([], { weekday: 'short' })} ${time}`
}

/** How long a round lasted: seconds under a minute, else whole minutes. */
export function lastedText(seconds: number): string {
  return seconds < 60 ? `${Math.max(0, Math.round(seconds))} s` : `${Math.round(seconds / 60)} min`
}

/** The line for one round in the list: when it starts, that it is running, or how long it lasted. */
export function roundLine(r: RoundClock, nowSeconds: number): string {
  if (r.state === 'over') return `ended · lasted ${lastedText(r.lasted_secs ?? r.minutes * 60)}`
  if (r.state === 'running') return `in progress · ${r.minutes} min`
  return `${r.starts_at === null ? roundWhen(null, nowSeconds) : `starts ${roundWhen(r.starts_at, nowSeconds)}`} · ${r.minutes} min`
}

/** What an organizer typed for one round. */
export interface RoundRow {
  name: string
  minutes: string
  /** Flags found in all that it takes to continue, or empty. */
  min: string
  /** A `datetime-local` value, or empty to start it by hand. */
  at: string
  /** How many top places continue after it, or empty. */
  keep: string
}

/** The problem with a round setup, or null. */
export function roundProblem(rows: RoundRow[]): string | null {
  if (rows.length === 0) return 'Set at least one round.'
  let previousEnd: number | null = null
  for (const [i, r] of rows.entries()) {
    const m = Number(r.minutes)
    if (!Number.isInteger(m) || m < 1 || m > 720) return `Round ${i + 1} lasts 1 to 720 minutes.`
    if (r.name.length > 60) return `Round ${i + 1}: the name is at most 60 characters.`
    if (r.keep.trim() !== '') {
      const k = Number(r.keep)
      if (!Number.isInteger(k) || k < 1 || k > 100000) return `Round ${i + 1}: places that continue is a whole number from 1.`
    }
    if (r.min.trim() !== '') {
      const k = Number(r.min)
      if (!Number.isInteger(k) || k < 1 || k > 100000) return `Round ${i + 1}: the minimum of flags is a whole number from 1.`
    }
    if (r.at !== '') {
      const at = fromLocalInput(r.at)
      if (at === null) return `Round ${i + 1}: the start time is not valid.`
      if (previousEnd !== null && at < previousEnd) return `Round ${i + 1} starts before round ${i} is over.`
      previousEnd = at + m * 60
    }
  }
  return null
}
