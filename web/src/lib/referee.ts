import type { Permission } from '../api/platformTypes'

/** Everything a referee does lives under this prefix. Admins and monitors can open it too. */
export const REF = '/referee'

export interface RefLink {
  to: string
  label: string
  /** What the page is for, shown on the console's first page. */
  about: string
  /** The permission that opens it. The server checks again on every request. */
  needs: Permission
}

/** The referee console's menu, one line per thing a referee may do. A new referee tool is one more
 *  line here plus its page: the menu, the first page and the access check all follow from it. */
export const REF_LINKS: RefLink[] = [
  { to: `${REF}/matches`, label: 'Matches', about: 'Open a tournament to record match results and schedules.', needs: 'referee' },
  { to: `${REF}/players`, label: 'Players', about: 'See the players or teams of an event, disqualify one for any reason, or let them back in.', needs: 'disqualify' },
  { to: `${REF}/scoreboards`, label: 'Scoreboards', about: 'Open an event and see its scoreboard before it is published.', needs: 'view_hidden_scoreboard' },
]
