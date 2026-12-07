/** Lists that can grow large are fetched from the server in chunks and shown in smaller pages:
 *  the server sends FETCH_SIZE rows at a time, the screen shows VIEW_SIZE, so the next fetch happens
 *  only when the reader reaches the third page (rows 51 to 75). */
export const FETCH_SIZE = 50
export const VIEW_SIZE = 25

/** The server page (from 1) that holds a screen page (from 1). */
export function fetchPageFor(viewPage: number, fetchSize = FETCH_SIZE, viewSize = VIEW_SIZE): number {
  return Math.floor(((Math.max(1, viewPage) - 1) * viewSize) / fetchSize) + 1
}

/** Where a screen page starts inside the rows of the server page that holds it. */
export function offsetIn(viewPage: number, fetchSize = FETCH_SIZE, viewSize = VIEW_SIZE): number {
  return ((Math.max(1, viewPage) - 1) * viewSize) % fetchSize
}

/** The rows of a screen page, taken from the fetched server page `fetched` (from 1). Empty while the page
 *  held by the screen is not the one that was fetched, so a stale chunk never shows the wrong rows. */
export function viewRows<T>(rows: T[], fetched: number, viewPage: number, fetchSize = FETCH_SIZE, viewSize = VIEW_SIZE): T[] {
  if (fetchPageFor(viewPage, fetchSize, viewSize) !== fetched) return []
  const start = offsetIn(viewPage, fetchSize, viewSize)
  return rows.slice(start, start + viewSize)
}

/** "26 to 50 of 1830" for a screen page. */
export function viewRange(total: number, viewPage: number, viewSize = VIEW_SIZE): { from: number; to: number; pages: number } {
  const pages = Math.max(1, Math.ceil(total / viewSize))
  const page = Math.min(Math.max(1, viewPage), pages)
  return { from: total === 0 ? 0 : (page - 1) * viewSize + 1, to: Math.min(total, page * viewSize), pages }
}
