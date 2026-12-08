import { LifeBuoy, Maximize2, Minimize2, X } from 'lucide-react'
import { useEffect, useRef, useState } from 'react'
import { useLocation, useNavigate } from 'react-router'
import { useWho } from '../../api/client'
import { useMyPermissions } from '../../api/platformHooks'
import { useSummary, useUnreadTickets } from '../../api/ticketHooks'
import { ticketFromSearch } from '../../lib/tickets'
import { useHelp } from './helpContext'
import { PlayerPanel } from './PlayerPanel'
import { StaffPanel } from './StaffPanel'

/** The help drawer on the right edge of every page. Closed, it is a thin handle with a badge; open, it slides over the
 *  page without moving it. Players write to the organizers here; organizers answer here. The panel stays mounted while
 *  closed, so a half written message survives a page change. */
export function HelpDock() {
  const who = useWho()
  const perms = useMyPermissions().data
  const staff = perms?.permissions.includes('handle_tickets') ?? false
  const player = !staff && who !== null && who.role !== 'referee'
  const help = useHelp()
  const unread = useUnreadTickets(player).data?.unread ?? 0
  const waiting = useSummary(staff).data?.waiting ?? 0
  const badge = staff ? waiting : unread
  const [expanded, setExpanded] = useState(false)
  const panel = useRef<HTMLElement>(null)
  const { search, pathname } = useLocation()
  const navigate = useNavigate()

  // A link in a notice (`?help=12` for a player, `?inbox=12` for staff) opens the drawer on that report.
  useEffect(() => {
    const { open, id } = ticketFromSearch(search, staff ? 'inbox' : 'help')
    if (!open || (!staff && !player)) return
    help.show(id ? { id } : undefined)
    const next = new URLSearchParams(search)
    next.delete(staff ? 'inbox' : 'help')
    const rest = next.toString()
    navigate({ pathname, search: rest ? `?${rest}` : '' }, { replace: true })
    // The drawer only needs to react to the address.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [search, staff, player])

  useEffect(() => {
    if (help.open) panel.current?.focus({ preventScroll: true })
  }, [help.open])

  if (!staff && !player) return null
  const label = staff ? 'Help inbox' : 'Help'
  const wide = staff && expanded
  const width = staff ? (wide ? 'w-[min(1100px,100vw)]' : 'w-[min(460px,100vw)]') : 'w-[min(380px,100vw)]'
  return (
    <>
      {!help.open && (
        <button
          type="button"
          onClick={() => help.show()}
          aria-label={badge > 0 ? `${label}, ${badge} ${staff ? 'waiting' : 'new'}` : label}
          className="no-print fixed right-0 top-1/2 z-30 flex -translate-y-1/2 flex-col items-center gap-2 rounded-l-card border border-r-0 border-line bg-surface px-2 py-3 text-muted shadow-[var(--shadow-lift)] transition-colors hover:text-ink"
        >
          <LifeBuoy size={18} aria-hidden="true" />
          {badge > 0 && <span className="min-w-5 rounded-full bg-accent px-1 text-center text-xs font-semibold text-bg">{badge > 99 ? '99+' : badge}</span>}
        </button>
      )}
      <aside
        ref={panel}
        tabIndex={-1}
        aria-label={label}
        aria-hidden={!help.open}
        inert={!help.open}
        onKeyDown={(e) => e.key === 'Escape' && help.hide()}
        className={`no-print fixed bottom-0 right-0 top-14 z-30 flex max-w-full flex-col border-l border-line bg-surface shadow-[var(--shadow-lift)] focus:outline-none motion-safe:transition-transform motion-safe:duration-200 ${width} ${help.open ? 'translate-x-0' : 'translate-x-full'}`}
      >
        <div className="flex items-center justify-end gap-1 border-b border-line px-2 py-1">
          <span className="mr-auto flex items-center gap-2 px-2 text-sm font-medium text-muted">
            <LifeBuoy size={15} aria-hidden="true" /> {label}
          </span>
          {staff && (
            <button type="button" aria-label={expanded ? 'Make the inbox narrower' : 'Make the inbox wider'} onClick={() => setExpanded((v) => !v)} className="rounded p-2 text-muted hover:text-ink">
              {expanded ? <Minimize2 size={16} aria-hidden="true" /> : <Maximize2 size={16} aria-hidden="true" />}
            </button>
          )}
          <button type="button" aria-label="Close help" onClick={() => help.hide()} className="rounded p-2 text-muted hover:text-ink">
            <X size={16} aria-hidden="true" />
          </button>
        </div>
        {staff ? <StaffPanel expanded={wide} /> : <PlayerPanel />}
      </aside>
    </>
  )
}
