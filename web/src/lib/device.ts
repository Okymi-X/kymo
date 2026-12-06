/** A random id this browser keeps, sent with every API call as `x-kymo-device`. It lets the
 *  server tell apart people who share one public address (a venue, a campus), so one person's
 *  mistakes or busy tabs do not throttle the others. It identifies nothing about the person and
 *  is not a secret: the server only uses it to count requests. */
const KEY = 'kymo-device'

let cached: string | null = null

function fresh(): string {
  if (typeof crypto !== 'undefined' && typeof crypto.randomUUID === 'function') return crypto.randomUUID()
  const bytes = new Uint8Array(16)
  crypto.getRandomValues(bytes)
  return Array.from(bytes, (b) => b.toString(16).padStart(2, '0')).join('')
}

/** Matches what the server accepts; anything else stored is replaced. */
const VALID = /^[A-Za-z0-9_-]{16,64}$/

export function deviceId(): string {
  if (cached) return cached
  let id: string | null = null
  try {
    id = localStorage.getItem(KEY)
  } catch {
    id = null
  }
  if (!id || !VALID.test(id)) {
    id = fresh()
    try {
      localStorage.setItem(KEY, id)
    } catch {
      // Private mode or storage off: the id lasts for this page only.
    }
  }
  cached = id
  return id
}
