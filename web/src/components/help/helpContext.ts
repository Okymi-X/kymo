import { createContext, useContext } from 'react'
import type { TicketCategory } from '../../api/tickets'

/** What something else on the page wants the drawer to show: a thread, or a new report already filled in. */
export interface HelpRequest {
  id?: number | null
  compose?: boolean
  category?: TicketCategory
  eventId?: number
  eventName?: string
  subject?: string
}

export interface HelpApi {
  open: boolean
  request: HelpRequest | null
  show: (request?: HelpRequest) => void
  hide: () => void
  consume: () => void
}

const none: HelpApi = { open: false, request: null, show: () => undefined, hide: () => undefined, consume: () => undefined }

export const HelpContext = createContext<HelpApi>(none)

export const useHelp = () => useContext(HelpContext)
