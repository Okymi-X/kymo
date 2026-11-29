import { Bell as BellIcon } from 'lucide-react'
import { useEffect, useRef, useState } from 'react'
import { Link, useLocation } from 'react-router'
import { useUnreadCount } from '../../api/notices'

/** Puts the unread count in front of the tab title, "(3) Kymo", so it shows from another tab. */
function useTitleCount(count: number) {
  useEffect(() => {
    const strip = (t: string) => t.replace(/^(\(\d+\+?\) )+/, '')
    const apply = () => {
      const base = strip(document.title)
      const next = count > 0 ? `(${count > 99 ? '99+' : count}) ${base}` : base
      if (document.title !== next) document.title = next
    }
    apply()
    // Pages set their own title on navigation; put the count back in front.
    const head = document.querySelector('title')
    const watch = head ? new MutationObserver(apply) : null
    if (head && watch) watch.observe(head, { childList: true })
    return () => {
      watch?.disconnect()
      document.title = strip(document.title)
    }
  }, [count])
}

/** The header bell: links to the Notifications page and shows how many are unread. It rings for
 *  a moment when a new one arrives. */
export function Bell() {
  const count = useUnreadCount().data?.count ?? 0
  const { pathname } = useLocation()
  const shown = count > 99 ? '99+' : String(count)
  const last = useRef(count)
  const [ringing, setRinging] = useState(false)
  useEffect(() => {
    if (count > last.current) {
      setRinging(true)
      const t = window.setTimeout(() => setRinging(false), 2400)
      last.current = count
      return () => window.clearTimeout(t)
    }
    last.current = count
  }, [count])
  useTitleCount(count)
  return (
    <Link
      to="/notifications"
      aria-current={pathname === '/notifications' ? 'page' : undefined}
      aria-label={count > 0 ? `Notifications, ${count} unread` : 'Notifications'}
      className={`relative flex size-9 items-center justify-center rounded-control transition-colors hover:bg-line/50 hover:text-ink ${count > 0 ? 'text-ink' : 'text-muted'}`}
    >
      <BellIcon size={20} aria-hidden="true" className={ringing ? 'motion-safe:animate-[bell-ring_0.8s_ease-in-out_3]' : ''} />
      {count > 0 && (
        <span aria-hidden="true" className="absolute -top-1 -right-1 flex">
          {ringing && <span className="absolute inset-0 rounded-full bg-danger opacity-60 motion-safe:animate-ping" />}
          <span className="relative min-w-5 rounded-full bg-danger px-1.5 text-center font-mono text-[11px] leading-5 font-semibold text-bg ring-2 ring-surface">{shown}</span>
        </span>
      )}
    </Link>
  )
}
