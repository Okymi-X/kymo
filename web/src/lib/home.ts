import type { HomeContent } from '../api/platformTypes'

/** The home page as the server ships it. Used while the real one loads or when it cannot be fetched,
 *  so a visitor always gets the sign in and sign up buttons. Keep in step with `Home::default` on the server. */
export const DEFAULT_HOME: HomeContent = {
  mode: 'default',
  headline: 'Compete, learn and climb the scoreboard',
  subheadline: 'Sign in to join events, start your challenge machines and follow your progress.',
  signin_label: 'Sign in',
  signup_label: 'Create account',
  welcome: 'Welcome',
  continue_label: 'Go to events',
  banner: '',
  about_title: 'About',
  about_text: '',
  show_events: true,
  show_scoreboards: true,
  footer: '',
  custom_html: '',
  custom_css: '',
}

/** Where a public scoreboard link goes for someone who is signed in (their own pages) or not (the public page). */
export function scoreboardPath(kind: 'jeopardy' | 'tournament', slug: string, signedIn: boolean): string {
  if (!signedIn) return `/s/${encodeURIComponent(slug)}`
  return kind === 'tournament' ? `/t/${encodeURIComponent(slug)}` : `/e/${encodeURIComponent(slug)}?view=scoreboard`
}
