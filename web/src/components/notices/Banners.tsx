import { useMutation, useQueryClient } from '@tanstack/react-query'
import { useEffect, useMemo, useRef, useState, useSyncExternalStore } from 'react'
import { Link, useLocation } from 'react-router'
import { session } from '../../api/client'
import { NOTICES_KEY, notices, useBanners } from '../../api/notices'
import { MESSAGE_KIND_LABEL, SEVERITY_BADGE, SEVERITY_BAR, SEVERITY_LABEL, readBannedMark, sourceOf, writeBannedMark, type Banner } from '../../lib/notices'
import { SeverityIcon } from './SeverityIcon'

/** Banners shown at once; the rest are a link away, so the page is not pushed down. */
const BANNER_MAX = 3

const BANNED: Banner = {
  kind: 'account_banned',
  severity: 'error',
  title: 'Account banned',
  body: 'Your account is banned. Contact the organizers if you think this is a mistake.',
  action: '',
  link: null,
  event_id: null,
  notice_id: null,
}

/** Shown on every page while they last. Blocking states (a banned account, a disqualification, a
 *  paused event, a lab host that is down) end with the state and cannot be closed. A notice shown
 *  as a banner (an organizer's message, a round that started) goes once it is read: "Got it", or
 *  following its link. */
function subscribeOnline(onChange: () => void) {
  window.addEventListener('online', onChange)
  window.addEventListener('offline', onChange)
  return () => {
    window.removeEventListener('online', onChange)
    window.removeEventListener('offline', onChange)
  }
}

export function Banners() {
  const token = useSyncExternalStore(session.subscribe, session.token)
  const online = useSyncExternalStore(subscribeOnline, () => navigator.onLine)
  const query = useBanners()
  const list = useMemo(() => query.data?.banners ?? [], [query.data])
  const serverSaysBanned = list.some((b) => b.kind === 'account_banned')
  // The ban ended the session, so the remembered ban speaks until someone signs in again; a
  // session whose banners no longer say banned clears it.
  useEffect(() => {
    if (token && query.isSuccess && !serverSaysBanned) writeBannedMark(false)
  }, [token, query.isSuccess, serverSaysBanned])
  const { pathname } = useLocation()
  const client = useQueryClient()
  const box = useRef<HTMLDivElement>(null)
  // After "Got it" the banner leaves; focus goes to the next one's button, or to the page.
  const refocus = useRef(false)
  const read = useMutation({
    mutationFn: (id: number) => notices.read(id),
    onSettled: () => void client.invalidateQueries({ queryKey: NOTICES_KEY }),
  })
  // Without a session nothing of the last account shows, cached or not.
  const banned = !token && readBannedMark()
  const shown = useMemo(() => (token ? list : banned ? [BANNED] : []), [token, list, banned])
  const keyOf = (b: Banner) => `${b.kind}:${b.event_id ?? ''}:${b.notice_id ?? ''}`
  const keys = shown.map(keyOf).join('|')
  useEffect(() => {
    if (!refocus.current) return
    refocus.current = false
    const next = box.current?.querySelector<HTMLElement>('[data-banner-ack]')
    ;(next ?? document.getElementById('main'))?.focus()
  }, [keys])
  // A banner that arrives while the page is open is read out, urgent ones at once; the ones
  // there when the page loads are on screen before any reading starts.
  const seen = useRef<Set<string> | null>(null)
  const [said, setSaid] = useState({ polite: '', assertive: '' })
  useEffect(() => {
    const now = new Set(keys ? keys.split('|') : [])
    if (seen.current) {
      const fresh = shown.filter((b) => !seen.current!.has(keyOf(b)))
      const last = fresh[fresh.length - 1]
      if (last) {
        const text = `${kindLabel(last)}: ${last.title}${last.body ? `. ${last.body}` : ''}`
        setSaid((s) => ({ ...s, [last.severity === 'warning' || last.severity === 'error' ? 'assertive' : 'polite']: text }))
      }
    }
    seen.current = now
  }, [keys, shown])
  const live = (
    <>
      {!online && (
        <p role="status" className="no-print mx-auto mt-4 max-w-6xl px-4 text-sm font-medium text-warning">
          You are offline. Nothing you send now arrives; send it again once the connection is back.
        </p>
      )}
      <div className="sr-only" aria-live="polite" aria-atomic="true">
        {said.polite}
      </div>
      <div className="sr-only" aria-live="assertive" aria-atomic="true">
        {said.assertive}
      </div>
    </>
  )
  if (shown.length === 0) return live
  return (
    <div ref={box} role="region" aria-label="Important" className="no-print mx-auto flex max-w-6xl flex-col gap-2 px-4 pt-4">
      {live}
      {shown.slice(0, BANNER_MAX).map((b, i) => (
        <div
          key={keyOf(b)}
          className={`relative flex flex-col gap-3 overflow-hidden rounded-card border border-line bg-surface py-3.5 pr-4 pl-5 shadow-[var(--shadow-lift)] sm:flex-row sm:items-center ${i > 0 ? 'max-sm:hidden' : ''}`}
        >
          <span aria-hidden="true" className={`absolute inset-y-0 left-0 w-1 ${SEVERITY_BAR[b.severity]}`} />
          <div className="relative flex min-w-0 flex-1 items-start gap-3">
            <span className={`flex size-9 shrink-0 items-center justify-center rounded-full ${SEVERITY_BADGE[b.severity]}`}>
              <SeverityIcon severity={b.severity} size={18} />
            </span>
            <div className="min-w-0 flex-1">
              <p className="text-xs font-medium text-muted">
                <span className="sr-only">{kindLabel(b)}: </span>
                {sourceOf({ kind: b.kind, data: {} })}
              </p>
              <p className="mt-0.5 leading-snug font-semibold [overflow-wrap:anywhere] text-ink">{b.title}</p>
              {b.body && <p className="mt-0.5 whitespace-pre-line text-sm leading-relaxed [overflow-wrap:anywhere] text-muted">{b.body}</p>}
            </div>
          </div>
          <div className="relative flex shrink-0 items-center gap-2 self-end sm:self-center">
            {b.link && b.action && b.link !== pathname && (
              <Link
                to={b.link}
                onClick={b.notice_id !== null ? () => read.mutate(b.notice_id!) : undefined}
                className="inline-flex h-10 items-center rounded-control bg-ink px-3 text-sm font-medium text-bg transition-opacity hover:opacity-90 sm:h-8"
              >
                {b.action}
              </Link>
            )}
            {b.notice_id !== null && (
              <button
                type="button"
                data-banner-ack
                disabled={read.isPending}
                onClick={() => {
                  refocus.current = box.current?.contains(document.activeElement) ?? false
                  read.mutate(b.notice_id!)
                }}
                aria-label={`Got it: ${b.title}`}
                className="h-10 rounded-control border border-line bg-surface px-3 text-sm font-medium text-ink transition-colors hover:border-field-line sm:h-8"
              >
                Got it
              </button>
            )}
          </div>
        </div>
      ))}
      {shown.length > 1 && (
        <Link to="/notifications" className="self-end text-sm font-medium text-muted hover:text-ink sm:hidden">
          {shown.length - 1} more in your notifications
        </Link>
      )}
      {shown.length > BANNER_MAX && (
        <Link to="/notifications" className="hidden self-end text-sm font-medium text-muted hover:text-ink sm:inline">
          {shown.length - BANNER_MAX} more in your notifications
        </Link>
      )}
    </div>
  )
}

/** "Urgent" for an organizer message, as the organizer named it; the severity otherwise. */
function kindLabel(b: Pick<Banner, 'kind' | 'severity'>): string {
  return b.kind === 'announcement' ? MESSAGE_KIND_LABEL[b.severity] : SEVERITY_LABEL[b.severity]
}
