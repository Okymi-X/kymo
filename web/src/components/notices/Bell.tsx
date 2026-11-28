import { Bell as BellIcon } from 'lucide-react'
import { Link, useLocation } from 'react-router'
import { useUnreadCount } from '../../api/notices'

/** The header bell: links to the Notifications page and shows how many are unread. */
export function Bell() {
  const count = useUnreadCount().data?.count ?? 0
  const { pathname } = useLocation()
  const shown = count > 99 ? '99+' : String(count)
  return (
    <Link
      to="/notifications"
      aria-current={pathname === '/notifications' ? 'page' : undefined}
      aria-label={count > 0 ? `Notifications, ${count} unread` : 'Notifications'}
      className="relative flex size-9 items-center justify-center rounded-control text-muted transition-colors hover:bg-line/50 hover:text-ink"
    >
      <BellIcon size={18} aria-hidden="true" />
      {count > 0 && (
        <span
          aria-hidden="true"
          className="absolute -top-0.5 -right-0.5 min-w-4 rounded-full bg-danger px-1 text-center font-mono text-[10px] leading-4 font-semibold text-bg"
        >
          {shown}
        </span>
      )}
    </Link>
  )
}
