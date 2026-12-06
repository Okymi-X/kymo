/** What a player is told when the server behind Start cannot be reached. The server's own text
 *  names the cause for organizers ("the lab host X did not answer"); a player needs to know it
 *  is not their doing and that waiting is enough. */
export interface Unavailable {
  title: string
  body: string
  /** The server's own words, shown small for whoever has to find the cause. */
  detail: string | null
}

const LAB = /lab host|did not answer|gateway|vpn|no tunnel|timed out|timeout|network/i
const OFF = /not enabled/i

/** Null when the error is about the player (a 403, a 404): those keep their own message. */
export function describeUnavailable(error: unknown): Unavailable | null {
  const status = typeof error === 'object' && error !== null && 'status' in error ? Number((error as { status: unknown }).status) : null
  if (status !== null && status < 500) return null
  const message = error instanceof Error ? error.message : ''
  if (OFF.test(message)) {
    return {
      title: 'Instances are not available yet',
      body: 'The organizers have not switched instances on for this event. Start unlocks here as soon as they do.',
      detail: message || null,
    }
  }
  if (status === null || LAB.test(message) || status === 503) {
    return {
      title: 'Lab server not responding',
      body: 'This is not caused by anything you did. We keep checking, and Start unlocks the moment the server is back.',
      detail: message || null,
    }
  }
  return {
    title: 'The platform is having trouble',
    body: 'Something went wrong on our side. We keep checking, and Start unlocks as soon as it works again.',
    detail: message || null,
  }
}
