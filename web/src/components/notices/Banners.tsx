import { useEffect, useSyncExternalStore } from 'react'
import { Link } from 'react-router'
import { session } from '../../api/client'
import { useBanners } from '../../api/notices'
import { SEVERITY_LABEL, SEVERITY_TONE, readBannedMark, writeBannedMark, type Banner } from '../../lib/notices'
import { SeverityIcon } from './SeverityIcon'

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

const EDGE: Record<Banner['severity'], string> = {
  info: 'border-accent/40',
  success: 'border-win/40',
  warning: 'border-warning/50',
  error: 'border-danger/50',
}

/** Blocking states shown on every page while they last: a banned account, a disqualification,
 *  a paused event, a lab host that is down. They are not dismissible; they end with the state. */
export function Banners() {
  const token = useSyncExternalStore(session.subscribe, session.token)
  const query = useBanners()
  const list = query.data?.banners ?? []
  const serverSaysBanned = list.some((b) => b.kind === 'account_banned')
  // The ban ended the session, so the remembered ban speaks until someone signs in again; a
  // session whose banners no longer say banned clears it.
  useEffect(() => {
    if (token && query.isSuccess && !serverSaysBanned) writeBannedMark(false)
  }, [token, query.isSuccess, serverSaysBanned])
  const shown = !token && readBannedMark() ? [BANNED] : list
  if (shown.length === 0) return null
  return (
    <div role="region" aria-label="Important" className="no-print mx-auto flex max-w-6xl flex-col gap-2 px-4 pt-4">
      {shown.map((b) => (
        <div key={`${b.kind}:${b.event_id ?? ''}:${b.notice_id ?? ''}`} className={`flex items-start gap-3 rounded-card border bg-surface p-3 ${EDGE[b.severity]}`}>
          <span className={`mt-0.5 shrink-0 ${SEVERITY_TONE[b.severity]}`}>
            <SeverityIcon severity={b.severity} size={18} />
          </span>
          <div className="min-w-0 flex-1">
            <p className="font-medium text-ink">
              <span className={`mr-2 text-xs font-semibold uppercase tracking-wide ${SEVERITY_TONE[b.severity]}`}>{SEVERITY_LABEL[b.severity]}</span>
              {b.title}
            </p>
            {b.body && <p className="mt-0.5 text-sm text-muted">{b.body}</p>}
          </div>
          {b.link && b.action && (
            <Link to={b.link} className="shrink-0 self-center text-sm font-medium text-accent hover:underline">
              {b.action}
            </Link>
          )}
        </div>
      ))}
    </div>
  )
}
