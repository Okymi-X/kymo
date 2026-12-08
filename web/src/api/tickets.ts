import { request } from './client'

export type TicketCategory = 'instance' | 'vpn' | 'flag' | 'scoreboard' | 'account' | 'cheating' | 'other'
export type TicketState = 'open' | 'answered' | 'resolved'

/** A report as the player who made it sees it. */
export interface PlayerTicket {
  id: number
  category: TicketCategory
  subject: string
  state: TicketState
  event_name: string | null
  challenge_title: string | null
  created_at: number
  updated_at: number
  resolved_at: number | null
  unread: boolean
}

/** One line of a conversation. A player never receives `internal` lines or `author`. */
export interface TicketMessage {
  id: number
  kind: 'player' | 'staff' | 'system'
  internal: boolean
  body: string
  created_at: number
  author?: string
}

export interface MineList {
  items: PlayerTicket[]
  total: number
  page: number
  per_page: number
  unread: number
}

export interface PlayerThread {
  report: PlayerTicket
  messages: TicketMessage[]
  can_reopen: boolean
}

export interface TicketContext {
  instance?: { state: string; started_at: number; stopped_at: number | null; challenge: string }
}

export interface StaffTicket {
  id: number
  user_id: number
  username: string
  display_name: string
  category: TicketCategory
  subject: string
  state: TicketState
  event_id: number | null
  event_name: string | null
  challenge_id: number | null
  challenge_title: string | null
  assignee_id: number | null
  assignee_name: string | null
  claimed_at: number | null
  created_at: number
  updated_at: number
  last_player_at: number
  resolved_at: number | null
  context: TicketContext
  /** Set when a referee or monitor forwarded it to the admins: only an admin may act on it then. */
  escalated_at: number | null
  escalated_by_name: string | null
  /** The owner has not answered for a while: anyone may take it. */
  stale: boolean
}

export interface StaffList {
  items: StaffTicket[]
  total: number
  page: number
  per_page: number
}

export interface StaffThread {
  report: StaffTicket
  messages: TicketMessage[]
}

export interface TicketSummary {
  waiting: number
  unassigned: number
  mine: number
  active: number
  escalated: number
}

export interface TicketGroup {
  category: TicketCategory
  event_id: number | null
  event_name: string | null
  challenge_id: number | null
  challenge_title: string | null
  count: number
}

export type InboxView = 'mine' | 'unassigned' | 'all' | 'escalated' | 'history'

export interface InboxFilter {
  view: InboxView
  q: string
  category: TicketCategory | ''
  event: number | null
  challenge: number | null
}

export interface NewTicket {
  category: TicketCategory
  subject: string
  body: string
  event_id?: number
  challenge_id?: number
}

function query(params: Record<string, string | number | boolean | null | undefined>): string {
  const q = new URLSearchParams()
  for (const [key, value] of Object.entries(params)) {
    if (value !== null && value !== undefined && value !== '') q.set(key, String(value))
  }
  const text = q.toString()
  return text ? `?${text}` : ''
}

export const tickets = {
  // The player
  open: (input: NewTicket) => request<{ id: number; existing: boolean }>('POST', '/tickets', input),
  mine: (history: boolean, page: number) => request<MineList>('GET', `/tickets/mine${query({ history, page, per_page: 25 })}`),
  unread: () => request<{ unread: number }>('GET', '/tickets/unread'),
  one: (id: number) => request<PlayerThread>('GET', `/tickets/${id}`),
  reply: (id: number, body: string) => request<{ ok: true }>('POST', `/tickets/${id}/messages`, { body }),
  close: (id: number) => request<{ ok: true }>('POST', `/tickets/${id}/resolve`),
  reopen: (id: number) => request<{ ok: true }>('POST', `/tickets/${id}/reopen`),
  // The organizers
  inbox: (filter: InboxFilter, page: number) =>
    request<StaffList>(
      'GET',
      `/admin/tickets${query({ view: filter.view, q: filter.q.trim(), category: filter.category, event: filter.event, challenge: filter.challenge, page, per_page: 50 })}`,
    ),
  summary: () => request<TicketSummary>('GET', '/admin/tickets/summary'),
  groups: () => request<{ groups: TicketGroup[] }>('GET', '/admin/tickets/groups'),
  staffOne: (id: number) => request<StaffThread>('GET', `/admin/tickets/${id}`),
  take: (id: number) => request<{ ok: true }>('POST', `/admin/tickets/${id}/take`),
  release: (id: number) => request<{ ok: true }>('POST', `/admin/tickets/${id}/release`),
  staffReply: (id: number, body: string, internal: boolean) => request<{ ok: true }>('POST', `/admin/tickets/${id}/messages`, { body, internal }),
  resolve: (id: number, note: string) => request<{ ok: true }>('POST', `/admin/tickets/${id}/resolve`, { note }),
  escalate: (id: number, note: string) => request<{ ok: true }>('POST', `/admin/tickets/${id}/escalate`, { note }),
  staffReopen: (id: number) => request<{ ok: true }>('POST', `/admin/tickets/${id}/reopen`),
  bulk: (ids: number[], action: 'reply' | 'resolve', body: string, note: string) =>
    request<{ done: number; skipped: number }>('POST', '/admin/tickets/bulk', { ids, action, body, note }),
}
