// The audit log stores short action codes. People read these instead.

export type AuditKind = 'security' | 'moderation' | 'config' | 'event' | 'other'

const KNOWN: Record<string, { label: string; kind: AuditKind }> = {
  organizer_login: { label: 'Organizer signed in', kind: 'security' },
  auto_ban: { label: 'Banned automatically', kind: 'moderation' },
  participant_disqualify: { label: 'Disqualified from an event', kind: 'moderation' },
  participant_reinstate: { label: 'Reinstated in an event', kind: 'moderation' },
  strikes_forgiven: { label: 'Strikes forgiven', kind: 'moderation' },
  flag_sharing_review: { label: 'Flag sharing reported', kind: 'moderation' },
  flag_shared: { label: 'Flag shared', kind: 'moderation' },
  event_lab: { label: 'Event lab host changed', kind: 'config' },
  challenge_lab: { label: 'Challenge lab host changed', kind: 'config' },
  lab_create: { label: 'Lab host added', kind: 'config' },
  'home.update': { label: 'Home page edited', kind: 'config' },
  duel_finalized: { label: 'Match finalized', kind: 'event' },
  category_create: { label: 'Category added', kind: 'config' },
  category_update: { label: 'Category edited', kind: 'config' },
  category_delete: { label: 'Category deleted', kind: 'config' },
  challenge_create: { label: 'Challenge added', kind: 'config' },
  challenge_update: { label: 'Challenge edited', kind: 'config' },
  challenge_delete: { label: 'Challenge deleted', kind: 'config' },
  challenge_publish: { label: 'Challenge published', kind: 'event' },
  rounds_config: { label: 'Rounds set up', kind: 'event' },
  round_start: { label: 'Round started', kind: 'event' },
  round_end: { label: 'Round ended', kind: 'event' },
  players_locked: { label: 'Players locked out of the challenges', kind: 'event' },
  players_unlocked: { label: 'Players unlocked', kind: 'event' },
  player_locked: { label: 'Player locked', kind: 'event' },
  player_unlocked: { label: 'Player unlocked', kind: 'event' },
  user_delete: { label: 'Account removed', kind: 'security' },
  challenge_unpublish: { label: 'Challenge moved back to draft', kind: 'event' },
  challenge_retire: { label: 'Challenge retired', kind: 'event' },
  challenge_schedule: { label: 'Challenge scheduled', kind: 'event' },
  hint_create: { label: 'Hint added', kind: 'config' },
  hint_update: { label: 'Hint edited', kind: 'config' },
  hint_delete: { label: 'Hint deleted', kind: 'config' },
  attachment_upload: { label: 'File attached', kind: 'config' },
  attachment_delete: { label: 'File removed', kind: 'config' },
  jeopardy_settings: { label: 'Scoring settings changed', kind: 'config' },
  scoreboard_visibility: { label: 'Scoreboard visibility changed', kind: 'config' },
  challenge_questions: { label: 'Questions edited', kind: 'config' },
  event_create: { label: 'Event created', kind: 'event' },
  event_update: { label: 'Event edited', kind: 'event' },
  event_delete: { label: 'Event deleted', kind: 'event' },
  rules_update: { label: 'Rules edited', kind: 'config' },
  'home.reset': { label: 'Home page reset', kind: 'config' },
  scoreboard_export: { label: 'Scoreboard exported', kind: 'security' },
  participant_added: { label: 'Participant added', kind: 'event' },
  participant_removed: { label: 'Participant removed', kind: 'event' },
}

/** "ban_create" becomes "Ban create" when nothing better is known. */
const humanize = (code: string) => {
  const text = code.replace(/[_.]+/g, ' ').trim()
  return text.charAt(0).toUpperCase() + text.slice(1)
}

export function describeAction(code: string): { label: string; kind: AuditKind } {
  return KNOWN[code] ?? { label: humanize(code), kind: /ban|block|forbid/.test(code) ? 'moderation' : 'other' }
}

export const KIND_TONE: Record<AuditKind, string> = {
  security: 'bg-accent',
  moderation: 'bg-danger',
  config: 'bg-muted',
  event: 'bg-win',
  other: 'bg-line',
}

/** What an entry was about, in a few words. */
export function describeTarget(kind: string, id: string): string {
  if (kind === 'session') return id === 'organizer password' ? 'with the organizer password' : `as ${id}`
  const noun = kind.replace(/_/g, ' ')
  return id ? `${noun.charAt(0).toUpperCase()}${noun.slice(1)} ${id}` : noun
}
