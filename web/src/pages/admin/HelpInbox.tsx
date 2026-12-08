import { useSyncExternalStore } from 'react'
import { useLocation } from 'react-router'
import { StaffPanel } from '../../components/help/StaffPanel'
import { PageTitle } from '../../components/ui'
import { ticketFromSearch } from '../../lib/tickets'
import { usePageTitle } from '../../lib/usePageTitle'

const WIDE = '(min-width: 1024px)'

/** True on a screen wide enough for the list and the open report side by side. */
function useWide(): boolean {
  return useSyncExternalStore(
    (notify) => {
      const query = window.matchMedia(WIDE)
      query.addEventListener('change', notify)
      return () => query.removeEventListener('change', notify)
    },
    () => window.matchMedia(WIDE).matches,
    () => true,
  )
}

/** The help inbox as a page of the organizer console: the same inbox as the drawer, with room to read. */
export function HelpInbox() {
  usePageTitle('Help requests')
  const { search } = useLocation()
  const open = ticketFromSearch(search, 'open')
  const wide = useWide()
  return (
    <div className="flex flex-col gap-4">
      <div>
        <PageTitle>Help requests</PageTitle>
        <p className="text-sm text-muted">What players report. Take a report so nobody answers twice, then reply, leave a staff only note, or resolve it.</p>
      </div>
      <div className="flex h-[calc(100dvh-14rem)] min-h-[34rem] flex-col overflow-hidden rounded-card border border-line bg-surface">
        <StaffPanel expanded={wide} openId={open.id} />
      </div>
    </div>
  )
}
