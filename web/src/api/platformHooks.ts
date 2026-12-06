import { useEffect, useSyncExternalStore } from 'react'
import { useQuery, useQueryClient } from '@tanstack/react-query'
import { session, useSignedIn, useWho } from './client'
import { createCoalescer, type Coalescer } from '../lib/coalesce'
import { platform } from './platform'
import type { Permission } from './platformTypes'

export const useEvents = () => useQuery({ queryKey: ['events'], queryFn: platform.events, refetchInterval: 30_000 })

export const useEvent = (slug: string, enabled = true) => {
  const signedIn = useSignedIn()
  return useQuery({ queryKey: ['event', slug, signedIn], queryFn: () => platform.event(slug), refetchInterval: 15_000, enabled })
}

export const useMe = () => {
  const who = useWho()
  return useQuery({ queryKey: ['me', who?.id], queryFn: platform.me, enabled: who !== null })
}

/** The player's team. Pass `false` where only team events need it, to skip the call (a solo
 *  player has none, and the lookup answers 404). */
export const useMyTeam = (needed = true) => {
  const who = useWho()
  return useQuery({
    queryKey: ['team', who?.id],
    queryFn: async () => {
      try {
        return await platform.myTeam()
      } catch (e) {
        // Having no team is a normal state, not an error.
        if (e instanceof Error && 'status' in e && (e as { status: number }).status === 404) return null
        throw e
      }
    },
    enabled: who !== null && needed,
  })
}

/** How long a page waits before reloading after the server says the board changed. A solve
 *  by someone else is not urgent, and a page that reloaded for each of them would, with a few
 *  hundred players open, ask the server for the same board hundreds of times a second. The
 *  challenge list is the costly one, so it waits longest; the scoreboard people watch comes
 *  sooner. Each page picks its own moment inside the range, so they do not all ask at once. */
const BOARD_DELAY_MS = { minMs: 10_000, maxMs: 15_000 }
const SCORE_DELAY_MS = { minMs: 5_000, maxMs: 8_000 }

const gates = new Map<string, Coalescer[]>()

/** The page just refreshed because of something its own player did (a flag, a start). That
 *  refresh already fetched the newest board, so a reload still waiting for the stream is dropped. */
export function ownRefreshDone(slug: string) {
  for (const gate of gates.get(slug) ?? []) gate.cancel()
}

/** Refetches the board and scoreboard after the server reports a change in this event, grouped
 *  so a burst of solves costs one reload. A player's own actions refresh at once elsewhere. */
export function useEventStream(slug: string, enabled: boolean) {
  const client = useQueryClient()
  useEffect(() => {
    if (!enabled) return
    const board = createCoalescer(() => void client.invalidateQueries({ queryKey: ['challenges', slug] }), BOARD_DELAY_MS)
    const scores = createCoalescer(() => {
      void client.invalidateQueries({ queryKey: ['scoreboard', slug] })
      void client.invalidateQueries({ queryKey: ['timeline', slug] })
      void client.invalidateQueries({ queryKey: ['progress', slug] })
    }, SCORE_DELAY_MS)
    gates.set(slug, [board, scores])
    const source = new EventSource(`/api/v1/events/${encodeURIComponent(slug)}/stream`)
    source.addEventListener('update', () => {
      board.request()
      scores.request()
    })
    return () => {
      source.close()
      board.cancel()
      scores.cancel()
      if (gates.get(slug)?.[0] === board) gates.delete(slug)
    }
  }, [slug, enabled, client])
}

/** What the signed in caller may do, from the server. Anonymous visitors get the visitor's list.
 *  The server still checks every request; this only decides what is worth showing. */
export const useMyPermissions = () => {
  const token = useSyncExternalStore(session.subscribe, session.token)
  return useQuery({ queryKey: ['permissions', 'mine', token], queryFn: platform.myPermissions, staleTime: 30_000, refetchInterval: 30_000, refetchOnWindowFocus: 'always' })
}

export function useCan(permission: Permission): boolean {
  const q = useMyPermissions()
  return q.data?.permissions.includes(permission) ?? false
}
