import { ExternalLink, LogOut } from 'lucide-react'
import { Suspense } from 'react'
import { Link, NavLink, Navigate, Outlet, useNavigate } from 'react-router'
import { api, session, useWho } from '../../api/client'
import { useMyPermissions } from '../../api/platformHooks'
import { useSummary } from '../../api/ticketHooks'
import { ORG, ORG_LINKS } from '../../lib/organizer'
import { REF, REF_LINKS } from '../../lib/referee'
import { Banners } from '../notices/Banners'
import { Bell } from '../notices/Bell'
import { Loading } from '../platform/bits'
import { ThemeToggle } from '../ThemeToggle'
import { useAppearance } from '../ThemeLoader'

const LINK = 'flex items-center justify-between gap-2 rounded-control px-3 py-2 text-sm font-medium transition-colors'

/** The referee's own frame: a menu of what a referee does, and nothing of the organizer's tools.
 *  An admin or a monitor can open it too, and gets a link back to the organizer console. */
export function RefereeShell() {
  const mine = useMyPermissions()
  const who = useWho()
  const navigate = useNavigate()
  const site = useAppearance().data?.site_name ?? 'Kymo'
  const waiting = useSummary(mine.data?.permissions.includes('handle_tickets') ?? false).data?.waiting ?? 0
  if (mine.isPending) return <Loading />
  const granted = new Set(mine.data?.permissions ?? [])
  const links = REF_LINKS.filter((l) => granted.has(l.needs))
  const adminLinks = ORG_LINKS.filter((l) => granted.has(l.needs))
  const hasOrganizer = adminLinks.length > 0
  // Nothing to do here but the organizer console is open: go there.
  if (links.length === 0 && hasOrganizer) return <Navigate to={ORG} replace />
  const signOut = () => {
    void api.logout().catch(() => undefined)
    session.clear()
    navigate(`${ORG}/login`)
  }
  return (
    <div className="min-h-screen bg-bg">
      <a href="#main" className="sr-only focus:not-sr-only focus:fixed focus:left-4 focus:top-3 focus:z-50 focus:rounded-control focus:bg-surface focus:px-4 focus:py-2 focus:font-medium">
        Skip to content
      </a>
      <header className="no-print sticky top-0 z-20 border-b border-line bg-surface/90 backdrop-blur-xl">
        <div className="mx-auto flex h-14 max-w-7xl items-center gap-3 px-4">
          <Link to={REF} className="flex items-baseline gap-2">
            <span className="text-base font-semibold tracking-tight">{site}</span>
            <span className="rounded-full border border-line px-2 py-0.5 text-xs font-medium text-muted">Referee</span>
          </Link>
          <div className="flex-1" />
          {hasOrganizer && (
            <Link to={ORG} className="hidden rounded-control px-2.5 py-1.5 text-sm text-muted hover:text-ink sm:block">
              Organizer console
            </Link>
          )}
          <Link to="/events" className="hidden items-center gap-1.5 rounded-control px-2.5 py-1.5 text-sm text-muted hover:text-ink sm:flex">
            Player site <ExternalLink size={14} aria-hidden="true" />
          </Link>
          <Bell />
          <ThemeToggle />
          <span className="hidden text-sm text-muted sm:inline">{who ? `${who.username} (${who.role})` : 'referee'}</span>
          <button type="button" onClick={signOut} className="flex items-center gap-1.5 rounded-control border border-line px-2.5 py-1.5 text-sm text-muted transition-colors hover:text-ink">
            <LogOut size={14} aria-hidden="true" /> Sign out
          </button>
        </div>
      </header>
      <Banners />
      <div className="mx-auto flex max-w-7xl flex-col gap-4 px-4 py-6 lg:flex-row lg:gap-8">
        <nav aria-label="Referee" className="no-print lg:sticky lg:top-20 lg:w-52 lg:shrink-0 lg:self-start">
          <ul className="flex gap-1 overflow-x-auto pb-1 lg:flex-col lg:overflow-visible lg:pb-0">
            {links.map((l) => (
              <li key={l.to}>
                <NavLink to={l.to} className={({ isActive }) => `${LINK} whitespace-nowrap ${isActive ? 'bg-line/60 text-ink' : 'text-muted hover:bg-line/40 hover:text-ink'}`}>
                  {l.label}
                </NavLink>
              </li>
            ))}
            {adminLinks.length > 0 && (
              <li className="mt-1 flex gap-1 border-line lg:mt-3 lg:flex-col lg:border-t lg:pt-3">
                <span className="sr-only px-3 pb-1 text-xs font-semibold uppercase tracking-wide text-muted lg:not-sr-only">Granted to you</span>
                {adminLinks.map((l) => (
                  <NavLink key={l.to} to={l.to} className={({ isActive }) => `${LINK} whitespace-nowrap ${isActive ? 'bg-line/60 text-ink' : 'text-muted hover:bg-line/40 hover:text-ink'}`}>
                    {l.label}
                    {l.needs === 'handle_tickets' && waiting > 0 && <span aria-label={`${waiting} waiting`} className="ml-2 rounded-full bg-accent px-1.5 text-xs font-semibold text-bg">{waiting}</span>}
                  </NavLink>
                ))}
              </li>
            )}
          </ul>
        </nav>
        <main id="main" tabIndex={-1} className="min-w-0 flex-1 focus:outline-none">
          <Suspense fallback={<p role="status" className="py-10 text-center text-muted">Loading...</p>}>
            <Outlet />
          </Suspense>
        </main>
      </div>
    </div>
  )
}
