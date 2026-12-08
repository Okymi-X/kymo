import { keepPreviousData, useQuery } from '@tanstack/react-query'
import { useSyncExternalStore } from 'react'
import { session } from './client'
import { tickets, type InboxFilter } from './tickets'

/** Every query about help requests starts with this, so one invalidation refreshes them all. */
export const TICKETS_KEY = 'tickets'

function useToken() {
  return useSyncExternalStore(session.subscribe, session.token)
}

/** How many answers the player has not read. A notice refreshes it at once; the interval is the fallback. */
export function useUnreadTickets(enabled: boolean) {
  const token = useToken()
  return useQuery({ queryKey: [TICKETS_KEY, 'unread', token], queryFn: tickets.unread, enabled, staleTime: 30_000, refetchInterval: 120_000, refetchOnWindowFocus: 'always' })
}

export function useMyTickets(history: boolean, page: number, enabled: boolean) {
  return useQuery({ queryKey: [TICKETS_KEY, 'mine', history, page], queryFn: () => tickets.mine(history, page), enabled, placeholderData: keepPreviousData })
}

export function useMyTicket(id: number | null) {
  return useQuery({ queryKey: [TICKETS_KEY, 'one', id], queryFn: () => tickets.one(id as number), enabled: id !== null })
}

export function useSummary(enabled: boolean) {
  const token = useToken()
  return useQuery({ queryKey: [TICKETS_KEY, 'summary', token], queryFn: tickets.summary, enabled, staleTime: 15_000, refetchInterval: 45_000, refetchOnWindowFocus: 'always' })
}

export function useGroups(enabled: boolean) {
  return useQuery({ queryKey: [TICKETS_KEY, 'groups'], queryFn: tickets.groups, enabled, staleTime: 15_000, refetchInterval: 60_000 })
}

/** One server page of 50; the screen shows 25 and asks for the next chunk at the third page. */
export function useInbox(filter: InboxFilter, fetchPage: number, enabled: boolean) {
  return useQuery({
    queryKey: [TICKETS_KEY, 'inbox', filter, fetchPage],
    queryFn: () => tickets.inbox(filter, fetchPage),
    enabled,
    placeholderData: keepPreviousData,
    staleTime: 10_000,
    refetchInterval: 30_000,
  })
}

export function useStaffTicket(id: number | null) {
  return useQuery({ queryKey: [TICKETS_KEY, 'staff-one', id], queryFn: () => tickets.staffOne(id as number), enabled: id !== null, refetchInterval: 20_000 })
}
