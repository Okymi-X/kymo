/** The steps a player takes before an event with private networks starts, and which are done. The panel shows them
 *  from the moment the player registers, so the download and the first connection happen in the calm before the
 *  start, not in the first minute, when every player asks the server at once. */
export interface ReadyStep {
  id: 'install' | 'profile' | 'connect'
  text: string
  /** Null when the page cannot know (an installed client). */
  done: boolean | null
}

export function getReady(input: { has_profile: boolean; connected: boolean }): ReadyStep[] {
  return [
    { id: 'install', text: 'Install an OpenVPN client (version 2.5 or newer).', done: null },
    { id: 'profile', text: 'Download your profile once and import it.', done: input.has_profile },
    { id: 'connect', text: 'Connect. This page checks the tunnel by itself.', done: input.has_profile && input.connected },
  ]
}

/** "2 of 2 ready" over the steps the page can check, or null when there is nothing to count. */
export function readySummary(steps: ReadyStep[]): { done: number; of: number; ready: boolean } {
  const checkable = steps.filter((s) => s.done !== null)
  const done = checkable.filter((s) => s.done).length
  return { done, of: checkable.length, ready: done === checkable.length }
}
