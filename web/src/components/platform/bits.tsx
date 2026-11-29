import { Check, Copy } from 'lucide-react'
import { useEffect, useRef, useState, type ReactNode } from 'react'
import { Link } from 'react-router'
import { useIsAdmin, useSignedIn, useWho, useCanMonitor } from '../../api/client'
import { useMyPermissions } from '../../api/platformHooks'
import type { EventState, Permission } from '../../api/platformTypes'
import { stateLabel } from '../../lib/platform'
import { Button } from '../ui'

const stateTone: Record<EventState, string> = {
  draft: 'text-muted',
  registration_open: 'text-accent',
  live: 'text-win',
  paused: 'text-danger',
  ended: 'text-muted',
  archived: 'text-muted',
}

/** The event's state. Before the start, an event whose registration is closed (by the organizer,
 *  or because organizers add the players) is "Upcoming", never "Registration open". */
export function StatePill({ state, registrationClosed = false }: { state: EventState; registrationClosed?: boolean }) {
  const label = state === 'registration_open' && registrationClosed ? 'Upcoming' : stateLabel[state]
  return <span className={`rounded-full border border-line px-2.5 py-0.5 text-xs font-medium ${stateTone[state]}`}>{label}</span>
}

export function Pill({ children, tone = 'text-muted' }: { children: ReactNode; tone?: string }) {
  return <span className={`rounded-full border border-line px-2.5 py-0.5 text-xs font-medium ${tone}`}>{children}</span>
}

export function Panel({ children, className = '' }: { children: ReactNode; className?: string }) {
  return <section className={`rounded-card border border-line bg-surface p-5 ${className}`}>{children}</section>
}

export function Empty({ children }: { children: ReactNode }) {
  return <p className="rounded-card border border-dashed border-line p-8 text-center text-muted">{children}</p>
}

export function Loading({ label = 'Loading' }: { label?: string }) {
  return (
    <p role="status" className="py-10 text-center text-muted">
      {label}...
    </p>
  )
}

/** Ticks once a second; used for countdowns. */
export function useNow(intervalMs = 1000): number {
  const [now, setNow] = useState(() => Date.now())
  useEffect(() => {
    const id = window.setInterval(() => setNow(Date.now()), intervalMs)
    return () => window.clearInterval(id)
  }, [intervalMs])
  return now
}

export function CopyButton({ text, label = 'Copy' }: { text: string; label?: string }) {
  const [done, setDone] = useState(false)
  const copy = () => {
    void navigator.clipboard?.writeText(text).then(
      () => {
        setDone(true)
        window.setTimeout(() => setDone(false), 1500)
      },
      () => undefined,
    )
  }
  return (
    <Button onClick={copy} aria-label={`${label} ${text}`}>
      {done ? <Check size={15} aria-hidden="true" /> : <Copy size={15} aria-hidden="true" />}
      {done ? 'Copied' : label}
    </Button>
  )
}

/** Keeps a page for people who are signed in (and optionally with a role), otherwise explains. */
export function Gate({ need, permission, children }: { need: 'player' | 'admin' | 'monitor' | 'permission'; permission?: Permission; children: ReactNode }) {
  const signedIn = useSignedIn()
  const who = useWho()
  const admin = useIsAdmin()
  const monitor = useCanMonitor()
  const mine = useMyPermissions()
  if (!signedIn) {
    return (
      <Panel className="mx-auto max-w-md text-center">
        <p className="mb-4 text-muted">You need to sign in to see this page.</p>
        <Link to="/signin" className="font-medium text-accent hover:underline">
          Sign in
        </Link>
      </Panel>
    )
  }
  // A page gated on one permission waits for the server's answer instead of guessing from the role.
  if (need === 'permission' && mine.isPending) return <Loading />
  const ok =
    need === 'player' ? who !== null : need === 'admin' ? admin : need === 'permission' ? permission !== undefined && (mine.data?.permissions.includes(permission) ?? false) : monitor
  if (!ok) {
    return (
      <Panel className="mx-auto max-w-md text-center">
        <p className="text-muted">
          {need === 'player' ? 'This page is for player accounts. Sign in with a player account.' : 'Your account does not have access to this page.'}
        </p>
      </Panel>
    )
  }
  return <>{children}</>
}

/** A small stat tile. */
export function Stat({ label, value, tone }: { label: string; value: ReactNode; tone?: string }) {
  return (
    <div className="rounded-card border border-line bg-surface p-4">
      <p className="text-xs font-medium text-muted">{label}</p>
      <p className={`mt-1 font-mono text-2xl tabular-nums ${tone ?? ''}`}>{value}</p>
    </div>
  )
}

/** True while there is more to scroll to on the right, so a wide table can say so. */
function useMoreToTheRight() {
  const ref = useRef<HTMLDivElement>(null)
  const [more, setMore] = useState(false)
  useEffect(() => {
    const el = ref.current
    if (!el) return
    const check = () => setMore(el.scrollLeft + el.clientWidth < el.scrollWidth - 2)
    check()
    el.addEventListener('scroll', check, { passive: true })
    const observer = new ResizeObserver(check)
    observer.observe(el)
    if (el.firstElementChild) observer.observe(el.firstElementChild)
    return () => {
      el.removeEventListener('scroll', check)
      observer.disconnect()
    }
  }, [])
  return { ref, more }
}

/** Shared table look: a bordered card that scrolls sideways, and says so when it does. */
export function DataTable({ caption, head, headFirst, children }: { caption: string; head: string[]; headFirst?: ReactNode; children: ReactNode }) {
  const { ref, more } = useMoreToTheRight()
  return (
    <div className="flex min-w-0 flex-col gap-1.5">
      <div className="relative rounded-card border border-line bg-surface">
        <div ref={ref} className="overflow-x-auto rounded-card">
          <table className="w-full min-w-[32rem] text-sm [&_tbody_td:first-child]:sticky [&_tbody_td:first-child]:left-0 [&_tbody_td:first-child]:bg-surface [&_thead_th:first-child]:sticky [&_thead_th:first-child]:left-0 [&_thead_th:first-child]:bg-surface">
            <caption className="sr-only">{caption}</caption>
            <thead>
              <tr className="border-b border-line text-left text-xs text-muted">
                {head.map((h, i) => (
                  <th key={h} scope="col" className="px-4 py-3 font-medium">
                    {i === 0 && headFirst ? (
                      <span className="inline-flex items-center gap-2">
                        {headFirst}
                        {h}
                      </span>
                    ) : (
                      h
                    )}
                  </th>
                ))}
              </tr>
            </thead>
            <tbody>{children}</tbody>
          </table>
        </div>
        {more && <div aria-hidden="true" className="pointer-events-none absolute inset-y-0 right-0 w-14 rounded-r-card bg-gradient-to-l from-surface via-surface/80 to-transparent" />}
      </div>
      {more && (
        <p aria-hidden="true" className="text-xs font-medium text-accent sm:hidden">
          More columns to the right: swipe sideways.
        </p>
      )}
    </div>
  )
}

export const TD = 'border-b border-line px-4 py-3 align-top [tr:last-child_&]:border-b-0'

export function Toggle({ label, checked, onChange, disabled }: { label: string; checked: boolean; onChange: (v: boolean) => void; disabled?: boolean }) {
  return (
    <label className="flex items-center gap-2 text-sm">
      <input type="checkbox" checked={checked} onChange={(e) => onChange(e.target.checked)} disabled={disabled} className="size-4 accent-[var(--color-accent)]" />
      {label}
    </label>
  )
}
