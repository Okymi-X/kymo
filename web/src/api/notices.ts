import { useQuery } from '@tanstack/react-query'
import { baseHeaders, request, session, useSignedIn } from './client'
import { parseSse, type Banner, type Notice, type Severity } from '../lib/notices'

/** The language notices are read in: the page's own, which is English today. */
export function noticeLang(): 'en' | 'fr' {
  const lang = typeof document === 'undefined' ? '' : document.documentElement.lang
  return lang.toLowerCase().startsWith('fr') ? 'fr' : 'en'
}

export interface InboxQuery {
  unread?: boolean
  limit?: number
  before?: number
  since?: number
}

function query(q: InboxQuery): string {
  const p = new URLSearchParams({ lang: noticeLang() })
  if (q.unread) p.set('unread', 'true')
  if (q.limit !== undefined) p.set('limit', String(q.limit))
  if (q.before !== undefined) p.set('before', String(q.before))
  if (q.since !== undefined) p.set('since', String(q.since))
  return p.toString()
}

export const notices = {
  list: (q: InboxQuery = {}) => request<{ notices: Notice[]; unread: number }>('GET', `/me/notices?${query(q)}`),
  unreadCount: () => request<{ count: number }>('GET', '/me/notices/unread-count'),
  read: (id: number) => request<void>('POST', `/me/notices/${id}/read`),
  readAll: () => request<{ marked: number }>('POST', '/me/notices/read-all'),
  dismiss: (id: number) => request<void>('DELETE', `/me/notices/${id}`),
  banners: () => request<{ banners: Banner[] }>('GET', `/me/banners?lang=${noticeLang()}`),
  announce: (eventId: number, body: { title: string; body: string; severity: 'info' | 'warning'; to: { kind: 'event' } | { kind: 'team'; team_id: number } | { kind: 'user'; user_id: number } }) =>
    request<{ sent: number }>('POST', `/admin/events/${eventId}/notices`, body),
}

/** A message an organizer sent to the platform or to one event. */
export interface BroadcastSent {
  id: number
  created_at: number
  sender_name: string
  event_id: number | null
  event_name: string | null
  severity: Severity
  title: string
  body: string
  banner: boolean
  expires_at: number | null
  recipients: number
  read: number
  withdrawn_at: number | null
}

export interface BroadcastBody {
  title: string
  body: string
  severity: Severity
  to: { kind: 'everyone' } | { kind: 'event'; event_id: number }
  banner: boolean
  expires_in_minutes: number | null
}

export const broadcasts = {
  list: () => request<{ broadcasts: BroadcastSent[] }>('GET', '/admin/broadcasts'),
  send: (body: BroadcastBody) => request<{ id: number; sent: number }>('POST', '/admin/broadcasts', body),
  withdraw: (id: number) => request<void>('DELETE', `/admin/broadcasts/${id}`),
}

export const NOTICES_KEY = ['notices'] as const

export const useInbox = () => {
  const signedIn = useSignedIn()
  return useQuery({ queryKey: [...NOTICES_KEY, 'inbox'], queryFn: () => notices.list({ limit: 100 }), enabled: signedIn })
}

export const useUnreadCount = () => {
  const signedIn = useSignedIn()
  return useQuery({ queryKey: [...NOTICES_KEY, 'unread'], queryFn: notices.unreadCount, enabled: signedIn, refetchInterval: 60_000 })
}

export const useBanners = () => {
  const signedIn = useSignedIn()
  return useQuery({ queryKey: [...NOTICES_KEY, 'banners'], queryFn: notices.banners, enabled: signedIn, refetchInterval: 60_000 })
}

export interface StreamHandlers {
  onOpen: () => void
  onNotice: (n: Notice) => void
  onResync: () => void
  /** A notice was taken back (a withdrawn organizer message). */
  onGone: (id: number) => void
}

/** Reads the caller's live notices until the stream ends or `signal` aborts. A browser's
 *  EventSource cannot send the session header, so this reads the stream with fetch and sends
 *  `Last-Event-ID` itself. Resolves when the stream closes; rejects when it cannot open. */
export async function readNoticeStream(lastId: number, handlers: StreamHandlers, signal: AbortSignal): Promise<void> {
  const token = session.token()
  if (!token) throw new Error('signed out')
  const headers: Record<string, string> = { ...baseHeaders(), authorization: `Bearer ${token}`, accept: 'text/event-stream' }
  if (lastId > 0) headers['last-event-id'] = String(lastId)
  const res = await fetch(`/api/v1/me/notices/stream?lang=${noticeLang()}`, { headers, signal })
  if (res.status === 401 && session.token() === token) session.clear()
  if (!res.ok || !res.body) throw new Error(`stream refused: ${res.status}`)
  handlers.onOpen()
  const reader = res.body.pipeThrough(new TextDecoderStream()).getReader()
  let buffer = ''
  for (;;) {
    const { value, done } = await reader.read()
    if (done) return
    const { messages, rest } = parseSse(buffer + value)
    buffer = rest
    for (const m of messages) {
      if (m.event === 'resync') handlers.onResync()
      if (m.event === 'gone' && Number.isFinite(Number(m.data))) handlers.onGone(Number(m.data))
      if (m.event !== 'notice') continue
      try {
        handlers.onNotice(JSON.parse(m.data) as Notice)
      } catch {
        /* a malformed message is skipped */
      }
    }
  }
}
