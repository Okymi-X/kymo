import { ChevronDown, LogOut, Swords, User as UserIcon, UsersRound } from 'lucide-react'
import { useEffect, useRef, useState, type KeyboardEvent } from 'react'
import { Link, useNavigate } from 'react-router'
import { api, session, useCanMonitor, useIsAdmin, useWho } from '../api/client'
import { useMyPermissions } from '../api/platformHooks'
import { ORG_LINKS } from '../lib/organizer'
import { REF, REF_LINKS } from '../lib/referee'
import { ConfirmDialog } from './ConfirmDialog'
import { useOpenAlerts } from './monitor/useOpenAlerts'

const ITEM = 'flex w-full items-center gap-2.5 rounded-[calc(var(--radius-control)-2px)] px-3 py-2 text-left text-sm hover:bg-line/60 focus:bg-line/60 focus:outline-none'

/** Organizer menu: appearance, tokens and sign out behind one button. */
export function AccountMenu() {
  const who = useWho()
  const admin = useIsAdmin()
  const monitor = useCanMonitor()
  const staff = admin || monitor || who?.role === 'referee'
  const openAlerts = useOpenAlerts(monitor)
  // A referee's console is the referee console. Admins and monitors keep the organizer console.
  const granted = new Set(useMyPermissions().data?.permissions ?? [])
  const refereeOnly = !ORG_LINKS.some((l) => granted.has(l.needs)) && REF_LINKS.some((l) => granted.has(l.needs))
  const [open, setOpen] = useState(false)
  const [confirmSignOut, setConfirmSignOut] = useState(false)
  const root = useRef<HTMLDivElement>(null)
  const navigate = useNavigate()

  useEffect(() => {
    if (!open) return
    const close = (e: Event) => {
      if (!root.current?.contains(e.target as Node)) setOpen(false)
    }
    document.addEventListener('pointerdown', close)
    return () => document.removeEventListener('pointerdown', close)
  }, [open])

  useEffect(() => {
    if (open) root.current?.querySelector<HTMLElement>('[role="menuitem"]')?.focus()
  }, [open])

  const onKeyDown = (e: KeyboardEvent) => {
    const items = [...(root.current?.querySelectorAll<HTMLElement>('[role="menuitem"]') ?? [])]
    const index = items.indexOf(document.activeElement as HTMLElement)
    if (!open) return
    if (e.key === 'Escape') {
      setOpen(false)
      root.current?.querySelector<HTMLElement>('button[aria-haspopup]')?.focus()
    } else if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
      e.preventDefault()
      const step = e.key === 'ArrowDown' ? 1 : -1
      items[(index + step + items.length) % items.length]?.focus()
    } else if (e.key === 'Home' || e.key === 'End') {
      e.preventDefault()
      items[e.key === 'Home' ? 0 : items.length - 1]?.focus()
    } else if (e.key === 'Tab') {
      // A menu is not a tab stop of its own: Tab leaves it, closed.
      setOpen(false)
    }
  }

  const signOut = () => {
    setConfirmSignOut(false)
    void api.logout().catch(() => undefined)
    session.clear()
    navigate('/')
  }

  return (
    <div ref={root} className="relative" onKeyDown={onKeyDown}>
      <button
        type="button"
        aria-haspopup="menu"
        aria-expanded={open}
        aria-label={`${who ? 'Account menu' : 'Organizer menu'}${openAlerts > 0 ? `, ${openAlerts} open alerts` : ''}`}
        onClick={() => setOpen((v) => !v)}
        className="relative flex h-9 items-center gap-1.5 rounded-full border border-line pl-1 pr-2 text-muted transition-colors hover:text-ink"
      >
        <span className="flex size-7 items-center justify-center rounded-full bg-accent text-xs font-semibold text-bg" aria-hidden="true">
          {who ? who.username.slice(0, 1).toUpperCase() : 'O'}
        </span>
        {openAlerts > 0 && <span className="absolute -right-0.5 -top-0.5 size-3 rounded-full border-2 border-surface bg-danger" aria-hidden="true" />}
        <ChevronDown size={14} aria-hidden="true" className={`transition-transform duration-150 ${open ? 'rotate-180' : ''}`} />
      </button>
      {open && (
        <div role="menu" aria-label={who ? 'Account' : 'Organizer'} className="menu-pop absolute right-0 top-11 z-30 w-52 origin-top-right rounded-card border border-line bg-surface p-1.5 shadow-[var(--shadow-lift)]">
          <p className="truncate px-3 pb-1 pt-1.5 text-xs text-muted">{who ? `Signed in as ${who.username}` : 'Signed in as organizer'}</p>
          {who && (
            <>
              <Link role="menuitem" to="/profile" className={ITEM} onClick={() => setOpen(false)}>
                <UserIcon size={16} aria-hidden="true" /> Profile
              </Link>
              <Link role="menuitem" to="/team" className={ITEM} onClick={() => setOpen(false)}>
                <UsersRound size={16} aria-hidden="true" /> My team
              </Link>
            </>
          )}
          {staff && (
            <>
              {who && <div className="my-1 border-t border-line" />}
              <Link role="menuitem" to={refereeOnly ? REF : '/organizer'} className={ITEM} onClick={() => setOpen(false)}>
                <Swords size={16} aria-hidden="true" /> {refereeOnly ? 'Referee console' : 'Organizer console'}
                {openAlerts > 0 && <span className="ml-auto rounded-full bg-danger px-1.5 text-xs font-semibold text-bg">{openAlerts}</span>}
              </Link>
            </>
          )}
          <div className="my-1 border-t border-line" />
          <button
            role="menuitem"
            type="button"
            className={ITEM}
            onClick={() => {
              setOpen(false)
              setConfirmSignOut(true)
            }}
          >
            <LogOut size={16} aria-hidden="true" /> Sign out
          </button>
        </div>
      )}
      {confirmSignOut && (
        <ConfirmDialog
          title="Sign out?"
          message="You will need your password to sign in again on this device."
          confirmLabel="Sign out"
          onConfirm={signOut}
          onClose={() => setConfirmSignOut(false)}
        />
      )}
    </div>
  )
}
