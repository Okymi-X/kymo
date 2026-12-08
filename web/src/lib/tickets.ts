import type { TicketCategory, TicketState } from '../api/tickets'

export const CATEGORIES: { value: TicketCategory; label: string }[] = [
  { value: 'instance', label: 'A challenge instance' },
  { value: 'vpn', label: 'The VPN' },
  { value: 'flag', label: 'A flag that is not accepted' },
  { value: 'scoreboard', label: 'The scoreboard' },
  { value: 'account', label: 'My account' },
  { value: 'cheating', label: 'Someone cheating' },
  { value: 'other', label: 'Something else' },
]

export const SUBJECT_MAX = 120
export const BODY_MAX = 2000
export const NOTE_MAX = 500

export const categoryLabel = (c: string): string => CATEGORIES.find((x) => x.value === c)?.label ?? c

/** What a player reads for a state: the staff side says who is on it. */
export function playerState(state: TicketState): string {
  return state === 'open' ? 'Waiting for the organizers' : state === 'answered' ? 'Answered' : 'Resolved'
}

/** "just now", "5 min ago", "3 h ago", "2 d ago". */
export function ago(unixSeconds: number, nowMs: number = Date.now()): string {
  const s = Math.max(0, Math.floor(nowMs / 1000 - unixSeconds))
  if (s < 45) return 'just now'
  if (s < 3600) return `${Math.max(1, Math.round(s / 60))} min ago`
  if (s < 86_400) return `${Math.round(s / 3600)} h ago`
  return `${Math.round(s / 86_400)} d ago`
}

/** How long a player has been waiting, for the inbox: "waiting 5 min". */
export function waiting(unixSeconds: number, nowMs: number = Date.now()): string {
  const text = ago(unixSeconds, nowMs)
  return text === 'just now' ? 'just now' : `waiting ${text.replace(' ago', '')}`
}

/** Characters left, never below zero, for a counter under a text box. */
export const remaining = (text: string, max: number): number => Math.max(0, max - [...text].length)

/** Whether a message may be sent: something besides spaces, and within the limit. */
export const sendable = (text: string, max: number): boolean => {
  const t = text.trim()
  return t.length > 0 && [...t].length <= max
}

/** `?help=12`, `?inbox=12` or `?open=12` from the address: the report to open, or null. */
export function ticketFromSearch(search: string, key: 'help' | 'inbox' | 'open'): { open: boolean; id: number | null } {
  const raw = new URLSearchParams(search).get(key)
  if (raw === null) return { open: false, id: null }
  const id = /^\d{1,12}$/.test(raw) ? Number(raw) : null
  return { open: true, id }
}
