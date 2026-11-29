import { useEffect, useRef, useSyncExternalStore } from 'react'
import { useLocation } from 'react-router'
import { useQueryClient } from '@tanstack/react-query'
import { session, useWho } from '../../api/client'
import { NOTICES_KEY, notices, readNoticeStream } from '../../api/notices'
import { isBannerNotice, nextLastShown, readLastShown, readMuteInfo, refreshKeysFor, replayable, shouldToast, toastOf, writeBannedMark, writeLastShown, type Notice } from '../../lib/notices'
import { useMyPermissions } from '../../api/platformHooks'
import { useToast } from './toastContext'

const POLL_MS = 30_000
/** Toasts replayed when a page loads; older unread notices are summed up in one. */
const REPLAY_MAX = 3
const FIRST_RETRY_MS = 5_000

function wait(ms: number, signal: AbortSignal): Promise<void> {
  return new Promise((resolve) => {
    const timer = window.setTimeout(resolve, ms)
    signal.addEventListener('abort', () => {
      window.clearTimeout(timer)
      resolve()
    })
  })
}

/** Delivers the signed in account's notices: on load it toasts only unread notices newer than the
 *  last toast this browser showed, then follows the live stream. While the stream is down it polls
 *  `?since=` every 30 seconds and keeps trying to reconnect. Renders nothing. */
export function NoticeCenter() {
  const token = useSyncExternalStore(session.subscribe, session.token)
  const { pathname } = useLocation()
  // Stage and embed pages are shown to an audience: no personal toasts there.
  const quiet = pathname.startsWith('/embed/') || /^\/t\/[^/]+\/stage/.test(pathname)
  const who = useWho()
  const userId = who?.id ?? 0
  const toast = useToast()
  const client = useQueryClient()
  const show = useRef(toast.showToast)
  const close = useRef(toast.close)
  useEffect(() => {
    show.current = toast.showToast
    close.current = toast.close
  }, [toast.showToast, toast.close])

  // The signed in role is stored at sign-in. When the server says it is another one (an organizer
  // assigned a role, or changed what a role may do), keep the stored copy in step so the menus and
  // pages follow without signing out.
  const mine = useMyPermissions()
  const serverRole = mine.data?.role
  useEffect(() => {
    const stored = session.who()
    const current = session.token()
    if (!stored || !current || !serverRole || serverRole === 'visitor' || serverRole === stored.role) return
    session.set(current, session.scope(), { ...stored, role: serverRole })
  }, [serverRole])

  useEffect(() => {
    if (!token || quiet) return
    const abort = new AbortController()
    let lastShown = readLastShown(userId)
    let lastSeen = lastShown
    let poll: number | undefined
    const refresh = () => void client.invalidateQueries({ queryKey: NOTICES_KEY })

    const handle = (n: Notice) => {
      if (n.kind === 'account_banned') writeBannedMark(true)
      // A banner says it already when the top of the page is in view: no second copy on top of it.
      const bannerInView = isBannerNotice(n) && window.scrollY < 120
      if (!bannerInView && shouldToast(n, lastShown, readMuteInfo())) show.current(toastOf(n), n.replaces)
      if (n.id > 0) {
        lastSeen = Math.max(lastSeen, n.id)
        lastShown = nextLastShown(lastShown, [n])
        writeLastShown(userId, lastShown)
      }
      refresh()
      // What the notice is about changes on screen now, not after the next refresh.
      for (const key of refreshKeysFor(n)) void client.invalidateQueries({ queryKey: [key] })
    }
    const catchUp = async () => {
      try {
        const { notices: newer } = await notices.list({ since: lastSeen, limit: 100 })
        newer.sort((a, b) => a.id - b.id).forEach(handle)
      } catch {
        /* the next poll tries again */
      }
    }
    const stopPolling = () => {
      if (poll !== undefined) window.clearInterval(poll)
      poll = undefined
    }
    const startPolling = () => {
      if (poll === undefined) poll = window.setInterval(() => void catchUp(), POLL_MS)
    }

    const run = async () => {
      try {
        const { notices: unread } = await notices.list({ unread: true, limit: 20 })
        // On load the banners are on screen; only what they do not say becomes a toast.
        // At most the newest three pop up; the rest wait in the inbox, said in one line.
        const fresh = replayable(unread, lastShown, readMuteInfo()).filter((n) => !isBannerNotice(n))
        const extra = fresh.length - REPLAY_MAX
        if (extra > 0)
          show.current({
            key: 'replay-more',
            severity: 'info',
            source: 'Notifications',
            title: `${extra} more unread`,
            body: 'Older notifications are waiting in your inbox.',
            action: { label: 'Open inbox', href: '/notifications' },
          })
        for (const n of fresh.slice(-REPLAY_MAX)) show.current(toastOf(n))
        lastShown = nextLastShown(lastShown, unread)
        lastSeen = Math.max(lastSeen, lastShown)
        writeLastShown(userId, lastShown)
      } catch {
        /* the stream or the polling catches up */
      }
      let delay = FIRST_RETRY_MS
      while (!abort.signal.aborted) {
        try {
          await readNoticeStream(
            lastSeen,
            {
              onOpen: () => {
                stopPolling()
                delay = FIRST_RETRY_MS
              },
              onNotice: handle,
              onResync: () => void catchUp(),
              onGone: (id) => {
                close.current(`n${id}`)
                refresh()
              },
            },
            abort.signal,
          )
        } catch {
          /* refused or dropped: fall back to polling below */
        }
        if (abort.signal.aborted) return
        startPolling()
        await wait(delay, abort.signal)
        delay = POLL_MS
      }
    }
    void run()
    return () => {
      abort.abort()
      stopPolling()
    }
  }, [token, userId, client, quiet])

  return null
}
