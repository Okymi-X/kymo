/** Notices: pure helpers for toasts, the inbox and the live stream. No React, no requests. */

export type Severity = 'info' | 'success' | 'warning' | 'error'

export const SEVERITIES: Severity[] = ['info', 'success', 'warning', 'error']

export const SEVERITY_LABEL: Record<Severity, string> = {
  info: 'Info',
  success: 'Success',
  warning: 'Warning',
  error: 'Error',
}

/** The text colour of each severity, from the design tokens. */
export const SEVERITY_TONE: Record<Severity, string> = {
  info: 'text-info',
  success: 'text-win',
  warning: 'text-warning',
  error: 'text-danger',
}

/** The coloured edge of a toast or banner, by severity. */
export const SEVERITY_BAR: Record<Severity, string> = {
  info: 'bg-info',
  success: 'bg-win',
  warning: 'bg-warning',
  error: 'bg-danger',
}

/** Notices whose toast stays longer whatever their severity: an organizer's message, a round
 *  that started, a decision that waits. */
export const STICKY_KINDS = new Set(['announcement', 'round_started', 'round_ready', 'match_needs_decision'])

/** An organizer message stays longer when it is important or urgent, as the Messages page says;
 *  news and good news close sooner. Round and decision notices always stay longer. */
export function isSticky(n: Pick<Notice, 'kind' | 'severity'>): boolean {
  if (n.kind === 'announcement') return n.severity === 'warning' || n.severity === 'error'
  return STICKY_KINDS.has(n.kind)
}

/** The kinds as an organizer picks them on the Messages page. */
export const MESSAGE_KIND_LABEL: Record<Severity, string> = {
  info: 'Information',
  success: 'Good news',
  warning: 'Important',
  error: 'Urgent',
}

/** The round badge behind a toast or banner icon, by severity. */
export const SEVERITY_BADGE: Record<Severity, string> = {
  info: 'bg-info/15 text-info',
  success: 'bg-win/15 text-win',
  warning: 'bg-warning/15 text-warning',
  error: 'bg-danger/15 text-danger',
}

/** Where a notice comes from, shown above its title. */
export function sourceOf(n: Pick<Notice, 'kind' | 'data'>): string {
  if (n.kind === 'announcement') return 'From the organizers'
  if (n.kind.startsWith('round_') || n.kind === 'rounds_by_hand' || n.kind === 'match_needs_decision') return 'Tournament'
  if (n.kind.startsWith('match_') || n.kind === 'team_advanced') return 'Match'
  if (n.kind.startsWith('instance_') || n.kind.startsWith('host_') || n.kind.startsWith('lab_host') || n.kind === 'all_hosts_full') return 'Lab'
  if (n.kind.startsWith('vpn_')) return 'VPN'
  if (n.kind.startsWith('team_')) return 'Team'
  if (n.kind.startsWith('account_') || n.kind.startsWith('flag_sharing')) return 'Account'
  if (n.kind.startsWith('challenge_') || n.kind === 'points_changed' || n.kind === 'solve_revoked') return 'Challenges'
  if (n.kind.startsWith('event_') || n.kind === 'scoreboard_frozen' || n.kind === 'rules_changed') return 'Event'
  return 'Kymo'
}

/** Kinds the server also shows as a banner while their state lasts. */
const STATE_BANNER_KINDS = new Set(['account_banned', 'account_disqualified', 'event_paused'])

/** Whether the notice is also on the banner at the top of every page. */
export function isBannerNotice(n: Pick<Notice, 'kind' | 'data'>): boolean {
  return n.data?.banner === true || STATE_BANNER_KINDS.has(n.kind)
}

/** A notice as the server sends it, in the reader's language. Live-only notices have a negative id. */
export interface Notice {
  id: number
  kind: string
  severity: Severity
  title: string
  body: string
  /** Label of the action button; empty when there is no link. */
  action: string
  link: string | null
  event_id: number | null
  data: Record<string, unknown>
  persist: boolean
  created_at: number
  read_at: number | null
  expires_at: number | null
  /** On live messages: the notice this one replaced through dedupe. */
  replaces?: number
}

export interface Banner {
  kind: string
  severity: Severity
  title: string
  body: string
  action: string
  link: string | null
  event_id: number | null
  notice_id: number | null
}

/** What a toast shows. `key` is unique among toasts; notices use their id. */
export interface Toast {
  key: string
  severity: Severity
  title: string
  body?: string
  action?: { label: string; href: string }
  /** For a notice toast: the notice id, so the toast of a replaced notice can go. */
  noticeId?: number
  /** Stays longer than its severity would, and still closes on its own. */
  sticky?: boolean
  /** Where it comes from ("From the organizers", "Match"), above the title. */
  source?: string
  /** When the notice was made (unix seconds); a toast of a live message has none. */
  at?: number
}

/** How long a toast stays, in ms. Every toast closes on its own (hovering or focusing it holds
 *  it); what matters is kept in the inbox and, for a state, on the banner. */
export const TOAST_MS: Record<Severity, number> = {
  success: 5000,
  info: 6000,
  warning: 8000,
  error: 10000,
}

/** An organizer's important message, a round that started or a decision that waits stays a little
 *  longer than the rest, and still closes. */
export const STICKY_TOAST_MS = 15000

export const MAX_VISIBLE = 3

export function politeness(severity: Severity): 'polite' | 'assertive' {
  return severity === 'warning' || severity === 'error' ? 'assertive' : 'polite'
}

/** Only info toasts can be muted; warnings and errors always show. */
export function isMuted(severity: Severity, muteInfo: boolean): boolean {
  return muteInfo && severity === 'info'
}

export function toastOf(n: Notice): Toast {
  return {
    key: `n${n.id}`,
    severity: n.severity,
    title: n.title,
    body: n.body || undefined,
    action: n.link && n.action ? { label: n.action, href: n.link } : undefined,
    noticeId: n.id,
    sticky: isSticky(n) || undefined,
    source: sourceOf(n),
    at: n.id > 0 ? n.created_at : undefined,
  }
}

/** Whether a notice arriving now should toast. A stored notice toasts once per browser: only when
 *  it is unread and newer than the last one this browser toasted. Live-only notices (negative ids)
 *  are never replayed, so they always toast. Muted info never toasts. */
export function shouldToast(n: Notice, lastShown: number, muteInfo: boolean): boolean {
  if (isMuted(n.severity, muteInfo)) return false
  if (n.id < 0) return true
  return n.read_at === null && n.id > lastShown
}

/** On page load: the unread notices still worth a toast, oldest first. A refresh after they were
 *  shown returns nothing, so old toasts are never replayed. */
export function replayable(notices: Notice[], lastShown: number, muteInfo: boolean): Notice[] {
  return notices.filter((n) => n.id > 0 && shouldToast(n, lastShown, muteInfo)).sort((a, b) => a.id - b.id)
}

/** The new high water mark after notices were seen. Live-only ids never move it. */
export function nextLastShown(lastShown: number, seen: Notice[]): number {
  return seen.reduce((max, n) => (n.id > max ? n.id : max), lastShown)
}

export interface ToastState {
  visible: Toast[]
  queued: Toast[]
}

export const EMPTY_TOASTS: ToastState = { visible: [], queued: [] }

/** Adds a toast: a toast of the notice it replaces goes, a duplicate key is ignored, and beyond
 *  three the rest wait in a queue. */
export function pushToast(state: ToastState, toast: Toast, replaces?: number): ToastState {
  const keep = (t: Toast) => replaces === undefined || t.noticeId !== replaces
  const visible = state.visible.filter(keep)
  const queued = state.queued.filter(keep)
  if (visible.some((t) => t.key === toast.key) || queued.some((t) => t.key === toast.key)) {
    return fill({ visible, queued })
  }
  return fill({ visible, queued: [...queued, toast] })
}

export function closeToast(state: ToastState, key: string): ToastState {
  return fill({ visible: state.visible.filter((t) => t.key !== key), queued: state.queued.filter((t) => t.key !== key) })
}

function fill(state: ToastState): ToastState {
  if (state.visible.length >= MAX_VISIBLE || state.queued.length === 0) return state
  const room = MAX_VISIBLE - state.visible.length
  return { visible: [...state.visible, ...state.queued.slice(0, room)], queued: state.queued.slice(room) }
}

/** One message of a server sent event stream. */
export interface SseMessage {
  id?: string
  event: string
  data: string
}

/** Splits buffered stream text into whole messages and what is left for the next chunk.
 *  Follows the SSE format: fields per line, a blank line ends a message, lines starting with a
 *  colon are comments (keep-alives). */
export function parseSse(buffer: string): { messages: SseMessage[]; rest: string } {
  const text = buffer.replace(/\r\n?/g, '\n')
  const messages: SseMessage[] = []
  let start = 0
  for (;;) {
    const end = text.indexOf('\n\n', start)
    if (end === -1) break
    const block = text.slice(start, end)
    start = end + 2
    let event = 'message'
    let id: string | undefined
    const data: string[] = []
    for (const line of block.split('\n')) {
      if (line === '' || line.startsWith(':')) continue
      const colon = line.indexOf(':')
      const field = colon === -1 ? line : line.slice(0, colon)
      let value = colon === -1 ? '' : line.slice(colon + 1)
      if (value.startsWith(' ')) value = value.slice(1)
      if (field === 'event') event = value
      else if (field === 'data') data.push(value)
      else if (field === 'id') id = value
    }
    if (data.length > 0 || id !== undefined) messages.push({ id, event, data: data.join('\n') })
  }
  return { messages, rest: text.slice(start) }
}

export interface NoticeFilter {
  severity: Severity | 'all'
  eventId: number | 'all'
}

export function filterNotices(list: Notice[], filter: NoticeFilter): Notice[] {
  return list.filter(
    (n) => (filter.severity === 'all' || n.severity === filter.severity) && (filter.eventId === 'all' || n.event_id === filter.eventId),
  )
}

export interface NoticeGroup {
  key: string
  label: string
  items: Notice[]
}

function dayKey(seconds: number): string {
  const d = new Date(seconds * 1000)
  return `${d.getFullYear()}-${d.getMonth() + 1}-${d.getDate()}`
}

/** Today, Yesterday, or the date. */
export function dayLabel(seconds: number, nowMs: number): string {
  const key = dayKey(seconds)
  if (key === dayKey(nowMs / 1000)) return 'Today'
  if (key === dayKey(nowMs / 1000 - 86_400)) return 'Yesterday'
  return new Date(seconds * 1000).toLocaleDateString(undefined, { weekday: 'long', day: 'numeric', month: 'long', year: 'numeric' })
}

/** Unread first in their own group, then the read ones by day, newest first. */
export function groupNotices(list: Notice[], nowMs: number): NoticeGroup[] {
  const newest = [...list].sort((a, b) => b.created_at - a.created_at || b.id - a.id)
  const groups: NoticeGroup[] = []
  const unread = newest.filter((n) => n.read_at === null)
  if (unread.length > 0) groups.push({ key: 'unread', label: 'Unread', items: unread })
  for (const n of newest.filter((x) => x.read_at !== null)) {
    const key = dayKey(n.created_at)
    const last = groups[groups.length - 1]
    if (last && last.key === key) last.items.push(n)
    else groups.push({ key, label: dayLabel(n.created_at, nowMs), items: [n] })
  }
  return groups
}

// ---------- per browser preferences ----------

const LAST_SHOWN_KEY = 'kymo.notices.lastToast'
const MUTE_KEY = 'kymo.notices.muteInfo'

/** Storage that may be missing or throw (private windows, blocked site data). */
export interface KeyValue {
  getItem(key: string): string | null
  setItem(key: string, value: string): void
}

function store(): KeyValue | null {
  try {
    return typeof localStorage === 'undefined' ? null : localStorage
  } catch {
    return null
  }
}

/** The id of the newest notice this browser toasted for the account, 0 if none. */
export function readLastShown(userId: number, kv: KeyValue | null = store()): number {
  try {
    const raw = kv?.getItem(`${LAST_SHOWN_KEY}.${userId}`)
    const n = raw ? Number(raw) : 0
    return Number.isFinite(n) && n > 0 ? n : 0
  } catch {
    return 0
  }
}

export function writeLastShown(userId: number, id: number, kv: KeyValue | null = store()): void {
  try {
    if (id > readLastShown(userId, kv)) kv?.setItem(`${LAST_SHOWN_KEY}.${userId}`, String(id))
  } catch {
    /* storage unavailable: a refresh may toast once more */
  }
}

export function readMuteInfo(kv: KeyValue | null = store()): boolean {
  try {
    return kv?.getItem(MUTE_KEY) === '1'
  } catch {
    return false
  }
}

export function writeMuteInfo(mute: boolean, kv: KeyValue | null = store()): void {
  try {
    kv?.setItem(MUTE_KEY, mute ? '1' : '0')
  } catch {
    /* storage unavailable */
  }
}

const BANNED_KEY = 'kymo.notices.banned'

/** Banning an account ends its sessions, so the live ban notice is remembered here and the ban
 *  banner keeps showing after the browser is signed out. */
export function readBannedMark(kv: KeyValue | null = store()): boolean {
  try {
    return kv?.getItem(BANNED_KEY) === '1'
  } catch {
    return false
  }
}

export function writeBannedMark(banned: boolean, kv: KeyValue | null = store()): void {
  try {
    kv?.setItem(BANNED_KEY, banned ? '1' : '0')
  } catch {
    /* storage unavailable */
  }
}

/** The data a notice makes stale, as the first part of a query key. A new challenge, a role
 *  change or a started round shows at once instead of after a refresh: the notice already told
 *  the page that something changed, so the page asks again for what depends on it. */
export function refreshKeysFor(n: Pick<Notice, 'kind'>): string[] {
  const k = n.kind
  const board = ['challenges', 'scoreboard', 'progress', 'timeline', 'play', 'home']
  if (k === 'account_role_changed' || k === 'account_banned' || k === 'account_unbanned' || k === 'account_disqualified' || k === 'account_reinstated')
    return ['permissions', 'me', 'instances', 'my-instance', 'vpn', 'events', 'event', ...board]
  if (k.startsWith('ticket_')) return ['tickets']
  if (k.startsWith('challenge_') || k === 'points_changed' || k === 'solve_revoked') return [...board, 'event']
  if (k.startsWith('team_') && k !== 'team_advanced') return ['team', 'me', 'progress', 'scoreboard', 'events']
  if (k.startsWith('instance_') || k.startsWith('host_') || k.startsWith('lab_host') || k === 'all_hosts_full' || k.startsWith('vpn_'))
    return ['instances', 'my-instance', 'vpn', 'player-vpns']
  if (k.startsWith('event_') || k.startsWith('round') || k.startsWith('match_') || k === 'team_advanced' || k === 'rules_changed' || k === 'scoreboard_frozen')
    return ['event', 'events', 'tournament', 'tournaments', 'activity', 'rules', ...board]
  return []
}
