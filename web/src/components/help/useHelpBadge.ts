import { useWho } from '../../api/client'
import { useMyPermissions } from '../../api/platformHooks'
import { useSummary, useUnreadTickets } from '../../api/ticketHooks'

export interface HelpBadge {
  /** Who the drawer is for: organizers with the permission see the inbox, other accounts write to the organizers. */
  mode: 'staff' | 'player' | null
  /** Reports waiting for an answer (organizers) or answers not read yet (players). Never counted by the bell. */
  count: number
  /** What the control is called, with the count said for a screen reader. */
  label: string
}

export function useHelpBadge(): HelpBadge {
  const who = useWho()
  const permissions = useMyPermissions().data
  const staff = permissions?.permissions.includes('handle_tickets') ?? false
  const player = !staff && who !== null && who.role !== 'referee'
  const unread = useUnreadTickets(player).data?.unread ?? 0
  const waiting = useSummary(staff).data?.waiting ?? 0
  const mode = staff ? 'staff' : player ? 'player' : null
  const count = staff ? waiting : player ? unread : 0
  const name = staff ? 'Help inbox' : 'Help'
  return { mode, count, label: count > 0 ? `${name}, ${count} ${staff ? 'waiting' : 'new'}` : name }
}
