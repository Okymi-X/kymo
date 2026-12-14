// Shapes of the platform API (events, accounts, teams, Jeopardy, instances, operations).
// Mirrored by hand from the server, like types.ts.

export type Role = 'visitor' | 'player' | 'referee' | 'monitor' | 'admin'
export type Permission =
  | 'view_public'
  | 'view_scoreboard_public'
  | 'play_event'
  | 'manage_team'
  | 'submit_flag'
  | 'start_instance'
  | 'referee'
  | 'manage_events'
  | 'manage_challenges'
  | 'manage_users'
  | 'manage_settings'
  | 'preview_as_player'
  | 'monitor'
  | 'moderate_bans'
  | 'disqualify'
  | 'view_audit'
  | 'handle_tickets'
  | 'view_solvers'
  | 'view_hidden_scoreboard'
  | 'manage_permissions'

/** One role's row in the permission matrix. A locked role cannot be edited; forced permissions
 *  cannot be switched off for it. */
export interface RolePermissions {
  role: Role
  locked: boolean
  granted: Permission[]
  defaults: Permission[]
  forced: Permission[]
}

export interface PermissionMatrix {
  permissions: Permission[]
  roles: RolePermissions[]
}

export interface MyPermissions {
  role: Role
  permissions: Permission[]
}

export type RegistrationPolicy = 'at_start' | 'at_time' | 'manual'
export type EventState = 'draft' | 'registration_open' | 'live' | 'paused' | 'ended' | 'archived'
export type Verdict = 'correct' | 'incorrect' | 'bad_format'

export interface User {
  id: number
  username: string
  email: string | null
  role: Role
  banned: boolean
  display_name: string
  bio: string
  created_at: number
}

export interface Me extends User {
  team_id: number | null
}

/** The answer of the organizer door: who got in and what that role may do. */
export interface OrganizerSession {
  token: string
  role: 'referee' | 'monitor' | 'admin'
  username: string | null
  user_id: number | null
  permissions: Permission[]
}

export interface SessionOut {
  token: string
  user: User
}

export interface EventInfo {
  id: number
  kind: 'tournament' | 'jeopardy'
  mode: 'solo' | 'team'
  name: string
  slug: string
  state: EventState
  effective_state: EventState
  registration_opens: number | null
  registration_closes: number | null
  starts_at: number | null
  ends_at: number | null
  ended_at: number | null
  scoreboard_public: boolean
  description: string
  team_min: number
  team_max: number
  allow_invites: boolean
  roster_locked: boolean
  /** When registration stops: with the start, at a closing time, or when an organizer closes it. */
  registration_policy: RegistrationPolicy
  /** The organizer's own switch: true ends registration under every policy. */
  registration_closed: boolean
  /** The server's answer, by the same rule the join button uses. */
  registration_open: boolean
  registration_note: string | null
  /** When the event actually went live. */
  started_at: number | null
  /** True when an organizer started it before its scheduled start. */
  started_early: boolean
  /** Where instances are reached: a published host port, or a private lab through the player's VPN. */
  network_mode: 'published' | 'vpn'
  /** The lab host running this event's instances; null is this server's own runtime. */
  lab_host_id: number | null
  /** Starts plus restarts a participant gets on a challenge here, until its own override applies. */
  max_starts: number
  created_at: number
  /** How participants are spread over the event's lab hosts: one host, the least full, or fill each in turn. */
  placement: Placement
  /** For `fill_first`: how full a host gets before the next one takes players. */
  fill_threshold_pct: number
  /** One instance per participant, or one per shareable challenge that participants join. */
  instance_mode: InstanceMode
  /** Whether players may move to another VPN of the event themselves. */
  host_switching: boolean
  /** Instances a player who has started nothing is expected to run, for placement. */
  expected_instances_per_player: number
  /** Stop a participant's instance once they finished its challenge. */
  stop_on_solve: boolean
  /** Only on the single event response. */
  registered?: boolean
  /** An organizer removed this player (or their team) from the event: off the board, no more play. */
  disqualified?: boolean
  /** Rounds are on and this participant is not continuing: the challenges are locked for them. */
  locked?: boolean
  /** The countdown of the running round, apart from the event's own; null when the event has no rounds. */
  rounds?: RoundsView | null
}

/** One round as players see it: its own clock. */
export interface RoundClock {
  number: number
  name: string
  minutes: number
  started_at: number | null
  /** When it starts or started: its set time, or the moment an organizer started it. */
  starts_at: number | null
  ends_at: number | null
  /** Flags found in all that it takes to continue after this round, when it asks for any. */
  min_flags: number | null
  /** Waiting for its start, running, or over. Only in the list of rounds. */
  state?: 'waiting' | 'running' | 'over'
  /** For a round that is over: how long it lasted, in seconds. */
  lasted_secs?: number | null
}

export interface RoundsView {
  total: number
  /** Every round, with its length, when it starts and what it takes to continue. */
  rounds: RoundClock[]
  current: RoundClock | null
  next: RoundClock | null
}

export interface AdminRound {
  number: number
  name: string
  minutes: number
  /** The time it starts by itself, if one was set. */
  scheduled_at: number | null
  /** How many top places continue after it. */
  keep_top: number | null
  /** Flags a participant must have found in all to continue. */
  min_flags: number | null
  /** When an organizer started it by hand. */
  started_at: number | null
  ended_at: number | null
  /** When it began, by hand or at its set time; null before. */
  begun_at: number | null
  ends_at: number | null
}

export interface AdminRounds {
  enabled: boolean
  /** Whether a player who registers after a round with a cut is over starts locked. */
  lock_late: boolean
  rounds: AdminRound[]
  running: number | null
  /** Participants still in: not locked and not disqualified. */
  playing: number
  locked: { participant_id: number; name: string; locked_at: number; after_round: number | null }[]
}

export interface LockPreview {
  dry_run: boolean
  round: number
  keep: number
  min_flags: number
  /** Players in the top places who are locked for having too few flags. */
  below_minimum: string[]
  continuing: string[]
  locked: string[]
}

export interface Category {
  id: number
  event_id: number
  name: string
  position: number
}

export interface PlayerHint {
  id: number
  cost: number
  unlocked: boolean
  content: string | null
}

export interface PlayerAttachment {
  id: number
  name: string
  mime: string
  size: number
  sha256: string
  url: string
}

export interface PlayerChallenge {
  id: number
  category_id: number
  title: string
  description: string
  /** Who made it, when the organizer credited someone. */
  author?: string
  points: number
  solved: boolean
  solved_at: number | null
  solved_by: number
  /** `locked` waits for another challenge to be solved: only the title and points are sent. */
  status: 'open' | 'closed' | 'locked'
  locked: boolean
  /** What unlocks a locked challenge. The title is null when that challenge is not visible yet. */
  requires: { id: number; title: string | null } | null
  release_at: number | null
  retire_at: number | null
  flag_format: { prefix: string; suffix: string }
  max_attempts: number | null
  attempts_remaining: number | null
  requires_instance: boolean
  /** A Responder: players fix the machine and a Verifier gives the flag. */
  responder?: boolean
  /** Flags in all, and how many this participant found. More than one only for a multi flag challenge. */
  flags_total?: number
  flags_found?: number
  /** Where its instance runs: which VPN profile it needs. */
  lab_host_id: number | null
  /** `flag` (also instance backed), `dfir` (question by question) or `code` (a program run against tests). */
  kind: 'flag' | 'dfir' | 'code'
  /** A coding challenge's languages, sample tests and limits. Hidden tests are never sent. */
  code?: PlayerCode
  items: { id: number; question: string; points: number; solved: boolean; attempts_remaining: number | null; answer_format: string }[]
  hints: PlayerHint[]
  attachments: PlayerAttachment[]
}

export type CompareMode = 'exact' | 'lines' | 'tokens'
export interface CodeLanguage {
  id: string
  label: string
  /** The lab host manifest's artifact for this language. */
  artifact: string
}
export interface CodeCase {
  input: string
  expected: string
  /** Shown to players with their input, expected and actual output. */
  sample: boolean
}
export interface CodeConfig {
  languages: CodeLanguage[]
  cases: CodeCase[]
  time_limit_ms: number
  memory_mb: number
  compare: CompareMode
}
export interface PlayerCode {
  languages: { id: string; label: string }[]
  samples: { input: string; expected: string }[]
  tests: number
  time_limit_ms: number
  memory_mb: number
}
export type CaseVerdict = 'accepted' | 'wrong_answer' | 'time_limit' | 'memory_limit' | 'runtime_error' | 'output_limit' | 'skipped'
export interface CodeCaseResult {
  verdict: CaseVerdict
  ms: number
  sample: boolean
  /** Only for a sample test (or any test, for an organizer trying a solution). */
  input?: string
  expected?: string
  stdout?: string
  stderr?: string
}
export interface CodeResult {
  compile_error: string | null
  passed: number
  total: number
  cases: CodeCaseResult[]
  /** Only for a player's run. */
  verdict?: 'correct' | 'incorrect' | 'compile_error'
  correct?: boolean
  points?: number | null
  attempts_remaining?: number | null
}

export interface ChallengeList {
  categories: Category[]
  challenges: PlayerChallenge[]
  /** `between_rounds`: rounds are on and none is running, so every challenge is closed. */
  event?: { round_locked?: boolean; between_rounds?: boolean; show_solvers?: boolean }
}

export interface SubmitResult {
  verdict: Verdict
  correct: boolean
  points: number | null
  attempts_remaining: number | null
  /** Only for a challenge with several flags. */
  flags_found?: number
  flags_total?: number
  /** Set when the flag submitted was generated for somebody else. */
  sharing?: { status: 'warning' | 'reported' | 'disqualified' | 'banned'; strikes: number; warnings: number }
  /** The solve stopped the player's instance (the event stops instances on solve). */
  instance_stopped?: boolean
}

export interface HintUnlock {
  hint_id: number
  cost: number
  content: string
  newly_unlocked: boolean
}

export type InstanceStateName = 'none' | 'starting' | 'running' | 'stopped' | 'expired' | 'failed'

export interface InstanceEndpoint {
  /** `machine`, `verifier` or `service`. */
  role: string
  name: string
  host: string
  port: number | null
  /** `http` for a web page. */
  scheme?: string | null
}

export interface InstanceView {
  id?: number
  state: InstanceStateName
  /** `vpn` means the address is private and needs the player's VPN. */
  network?: 'vpn' | 'published'
  /** True once the service answers. The address is only sent then. */
  ready?: boolean
  /** A machine on the private network: every port is open on the address, so there is no port to show. */
  machine?: boolean
  /** Why the last run failed, when it did. */
  failure?: 'start_failed' | 'never_ready' | 'exited' | 'host_lost' | null
  /** The lab host of a live run failed its last health check: the address may not answer. */
  host_down?: boolean
  host?: string | null
  port?: number | null
  /** What the address is (ssh, http), when the lab host named it. */
  port_name?: string | null
  /** The other published services of a machine that offers several, by name. */
  services?: { name: string; port: number }[]
  /** Unix time before which a restart, or a new start after a stop, is refused. */
  restart_after?: number
  /** Where the machine and, for a Responder, its Verifier can be reached. */
  endpoints?: InstanceEndpoint[]
  started_at?: number
  expires_at?: number
  remaining_secs?: number
  starts_used: number
  starts_max: number
  /** The event's shared instance: every player uses it, so it has no stop or restart. */
  shared?: boolean
  /** With no instance yet: whether starting most likely gives the shared one. */
  may_share?: boolean
}

/** What a board counts in: one unit per flag, per DFIR answer, per coding or Responder challenge. */
export type UnitLabel = 'flags' | 'answers'

export interface BoardRow {
  rank: number
  participant_id: number
  kind: 'user' | 'team'
  name: string
  avatar_seed: string
  points: number
  /** Units done: flags found and DFIR questions answered, out of `Scoreboard.total`. */
  done: number
  last_solve_at: number | null
  /** With the matrix: the challenges with every unit done. */
  solved?: number[] | null
}

export interface Scoreboard {
  event_id: number
  mode: string
  public: boolean
  /** Units of the released, visible challenges. */
  total: number
  unit: UnitLabel
  /** This page of the ranking, best first. */
  rows: BoardRow[]
  /** Everyone on the board. */
  participants: number
  page: number
  per_page: number
  /** The signed in player's own row, wherever it falls. */
  mine?: BoardRow | null
  challenges?: { id: number; title: string; category_id: number }[] | null
  /** Set while the board is frozen: the moment it shows. */
  frozen_at?: number | null
}

/** One started challenge: units done out of its own, and the points earned on it so far. */
export interface ChallengeProgress {
  challenge_id: number
  title: string
  done: number
  total: number
  points: number
  hints_cost: number
  /** When the latest unit was done. */
  at: number
}

export interface Progress {
  participant_id: number
  kind: 'user' | 'team'
  name: string
  rank: number | null
  points: number
  done: number
  total: number
  unit: UnitLabel
  challenges: ChallengeProgress[]
}

export interface MemberProgress {
  user_id: number
  username: string
  display_name: string
  points: number
  challenges: ChallengeProgress[]
}

export interface TeamProgress {
  team: Progress
  members: MemberProgress[]
}

export interface Member {
  user_id: number
  username: string
  display_name: string
  role: 'owner' | 'member'
  joined_at: number
}

export interface Team {
  id: number
  name: string
  owner_user_id: number
  invite_code: string | null
  created_at: number
  members: Member[]
}

// ---------- administration ----------

export type Scoring =
  | { kind: 'static'; points: number }
  | { kind: 'dynamic'; initial: number; minimum: number; decay: number; curve: 'linear' | 'parabolic' | 'logarithmic' }

export type FlagSpec = { kind: 'static'; value: string } | { kind: 'regex'; pattern: string } | { kind: 'per_team'; expected: string }

export interface InstanceConfig {
  image: string
  port: number
  cpu_millis: number
  memory_mb: number
  pids: number
  ttl_secs: number
  env?: [string, string][]
  read_only?: boolean
  /** A virtual machine rather than a container. Only the form reads it, so it can show the right kind when the lab host cannot be asked; the lab host's manifest decides the runtime. */
  machine?: boolean
}

export interface AdminHint {
  id: number
  challenge_id: number
  content: string
  cost: number
  position: number
}

export interface AdminAttachment {
  id: number
  challenge_id: number
  name: string
  mime: string
  size: number
  sha256: string
  /** A text file each player gets with their own flag in place of the {{flag}} tokens. */
  template: boolean
}

export interface AdminFlag {
  id: number
  challenge_id: number
  position: number
  name: string
  /** Seen by organizers only. */
  label: string
  /** The whole flag when static, the prefix when dynamic. */
  value: string
  random_len: number
  closing: string
  weight: number
}

export interface FlagInput {
  name: string
  label?: string
  value: string
  random_len?: number
  closing?: string
  weight?: number
}

export interface AdminChallenge {
  id: number
  event_id: number
  category_id: number
  title: string
  description: string
  author: string
  scoring: Scoring
  flag: FlagSpec
  flag_prefix: string
  flag_suffix: string
  case_sensitive: boolean
  max_attempts: number | null
  /** Starts plus restarts a player gets on this challenge's instance; null follows the event's default. */
  max_starts: number | null
  state: 'draft' | 'published' | 'retired'
  release_at: number | null
  retire_at: number | null
  position: number
  requires_instance: boolean
  instance_config: InstanceConfig | null
  /** `flag` (also instance backed), `dfir` (question items) or `code` (tests and languages in `code`). */
  kind: 'flag' | 'dfir' | 'code'
  /** The languages, tests (hidden ones included) and limits of a coding challenge. */
  code?: CodeConfig
  created_at: number
  /** `static` (the flag above) or `dynamic` (generated for every instance run). */
  flag_mode: 'static' | 'dynamic'
  multi_flag: boolean
  responder: boolean
  /** The flags of a dynamic or multi flag challenge; empty for a plain static flag. */
  flags: AdminFlag[]
  lab_host_id: number | null
  /** A tag the lab host must have to run it (vm, windows ...). */
  requires_tag: string | null
  /** A shared event may share its instance. */
  shareable: boolean
  /** Participants on one shared instance before a replica starts; null is no limit. */
  max_users_per_instance: number | null
  /** The challenge players must solve before this one opens for them; null means none. */
  requires_challenge_id: number | null
  solves: number
  hints: AdminHint[]
  attachments: AdminAttachment[]
}

export type SolverPage = { items: { position: number; name: string; at: number }[]; total: number; page: number; per_page: number }

export type ChallengeBody = Omit<AdminChallenge, 'id' | 'event_id' | 'created_at' | 'lab_host_id' | 'requires_tag' | 'shareable' | 'max_users_per_instance' | 'solves' | 'hints' | 'attachments' | 'state' | 'kind' | 'flag' | 'flag_mode' | 'multi_flag' | 'responder' | 'flags'> & {
  flag?: FlagSpec
  kind?: 'flag' | 'dfir' | 'code'
  flag_mode?: 'static' | 'dynamic'
  responder?: boolean
  flags?: FlagInput[]
}

export interface JeopardySettings {
  tie_breaks: ('earliest_last_solve' | 'most_solves' | 'first_blood')[]
  rate_max_attempts: number
  rate_window_secs: number
  rate_lockout_secs: number
  /** From this moment the public scoreboard stops moving until the event ends; null means no freeze. */
  freeze_at: number | null
  /** What happens to a player who submits a dynamic flag generated for somebody else. */
  sharing_action: 'off' | 'manual' | 'disqualify' | 'auto_ban'
  /** Such submissions that only warn before the action applies. */
  sharing_warnings: number
  /** Players, not only staff, can see who solved a challenge and when. */
  show_solvers: boolean
}

export interface EventBody {
  name: string
  kind: 'tournament' | 'jeopardy'
  mode: 'solo' | 'team'
  description?: string
  registration_opens?: number | null
  registration_closes?: number | null
  starts_at?: number | null
  ends_at?: number | null
  scoreboard_public?: boolean
  team_min?: number
  team_max?: number
  allow_invites?: boolean
  roster_locked?: boolean
  registration_policy?: RegistrationPolicy
}

/** An event as the referee console lists it: just enough to pick one. */
export interface RefereeEvent {
  id: number
  name: string
  slug: string
  kind: 'jeopardy' | 'tournament'
  mode: 'solo' | 'team'
  state: string
}

export interface Participant {
  id: number
  user_id: number | null
  team_id: number | null
  name: string
  members: number
  registered_at: number
  /** When an organizer disqualified this participant from the event, if they did. */
  disqualified_at: number | null
  disqualified_reason: string
  /** When an organizer locked this participant out of the challenges (rounds), if they did. */
  locked_at?: number | null
  locked_after_round?: number | null
}

/** Two accepted coding solutions that look copied from each other. */
export interface CodeMatch {
  id: number
  challenge: string
  name: string
  other_name: string
  /** How alike, in percent. */
  score: number
  at: number
}

export interface CodeMatchDetail {
  challenge: string
  score: number
  at: number
  a: { name: string; language: string; source: string }
  b: { name: string; language: string; source: string }
}

/** A player caught submitting a flag made for somebody else, and where they stand in one event. */
export interface IntegrityPlayer {
  user_id: number
  username: string
  display_name: string
  banned: boolean
  strikes: number
  last_at: number
  challenges: { id: number; title: string }[]
  disqualified_at: number | null
  disqualified_reason: string
}

export interface Page<T> {
  items: T[]
  total: number
  page: number
  per_page: number
}

export interface SubmissionLine {
  id: number
  challenge_id: number
  challenge_title: string
  participant_kind: string
  participant_id: number
  user_id: number
  username: string | null
  ip: string
  /** Empty for a correct flag, see `hidden`. */
  value: string
  hidden: boolean
  verdict: Verdict
  at: number
}

/** One run of a Verifier, as the lab host recorded it. Organizers only. */
export interface VerifyLogEntry {
  at: number
  millis: number
  /** How many checks were green in this run, and how many ran. */
  passed: number
  total: number
  checks: { id: string; state: 'fixed' | 'failed' | 'broken'; detail: string }[]
}

/** One server page of the admin instance list. */
export interface AdminInstances {
  instances: AdminInstance[]
  /** Runs that match the search and filters. */
  total: number
  /** Of those, the ones still live: what "stop all active" would stop. */
  live_total: number
  page: number
  per_page: number
}

export interface AdminInstance {
  id: number
  challenge_id: number
  challenge_title: string | null
  participant: { kind: string; id: number; team: string | null }
  user_id: number
  username: string | null
  state: InstanceStateName
  /** The platform still counts this run as live: it can be stopped, even if it reads "expired". */
  live: boolean
  host_port: number | null
  started_at: number
  expires_at: number
  stopped_at: number | null
  /** What the Verifier recorded for this run, kept by the platform; null when it never ran. */
  verify: VerifySummary | null
}

/** How far a Responder run got: Verify presses, the latest result, and when every check first went green. */
export interface VerifySummary {
  runs: number
  last_at: number
  passed: number
  total: number
  green_at: number | null
}

// ---------- monitoring and operations ----------

export interface LogRow {
  id: number
  at: number
  method: string
  route: string
  path: string
  status: number
  ip: string
  user_id: number | null
  username: string | null
  ms: number
  query: string
  ua: string
}

export interface LogPage {
  total: number
  page: number
  per_page: number
  requests: LogRow[]
}

export interface Count {
  key: string
  count: number
}

export interface MonitorSummary {
  since: number
  total: number
  server_errors: number
  throttled: number
  forbidden: number
  top_ips: Count[]
  top_routes: Count[]
  slowest_routes: Count[]
}

export interface RateRule {
  id: number
  endpoint: string
  max_requests: number
  window_secs: number
  scope: 'ip' | 'user'
  strikes_to_ban: number | null
  ban_secs: number
  enabled: boolean
  created_at: number
}

export type RateRuleBody = Omit<RateRule, 'id' | 'created_at'>

export interface Ban {
  id: number
  kind: 'ip' | 'user'
  subject: string
  reason: string
  auto: boolean
  created_by: number | null
  created_at: number
  expires_at: number | null
  lifted_at: number | null
  lifted_by: number | null
  active: boolean
  /** The account's name for a user ban; null for an address or a deleted account. */
  username?: string | null
}

export interface AuditEntry {
  id: number
  at: number
  actor_user_id: number | null
  actor_name: string | null
  actor_role: string
  action: string
  target_kind: string
  target_id: string
  detail: string
  /** The address the action came from, when there was a request. */
  ip: string | null
}

export interface AuditPage {
  /** Every recorded action with how often it happened, for the filter. */
  actions: [string, number][]
  total: number
  page: number
  per_page: number
  entries: AuditEntry[]
}

export interface RunInfo {
  at: number
  detail: string
  error: string | null
}

export interface Health {
  status: 'ok' | 'degraded'
  time: number
  version: string
  uptime_secs: number
  database: { ok: boolean; ping_ms: number; size_bytes: number }
  traffic: { window_secs: number; requests: number; server_errors: number; throttled: number; avg_ms: number }
  instances: { enabled: boolean; runtime_ok: boolean | null; live: number; expired_pending: number; orphans: number }
  labs?: { id: number; name: string; enabled: boolean; reachable: boolean | null; last_checked_at: number | null; last_error: string | null; live_instances: number; live_events?: number }[]
  backups: { configured: boolean }
  vpn?: { enabled: boolean; gateway_ok?: boolean; labs?: number; clients?: number; error?: string | null }
  jobs: { reaper: RunInfo | null; backup: RunInfo | null; maintenance: RunInfo | null }
  events: {
    id: number
    slug: string
    name: string
    kind: string
    state: string
    effective_state: string
    participants: number
    live_instances: number
    submissions_last_10m: number
  }[]
  recent_errors: { at: number; method: string; route: string; status: number; ms: number }[]
}

export interface BackupFile {
  name: string
  size: number
}

export interface BackupListing {
  configured: boolean
  every_secs: number | null
  keep: number | null
  backups: BackupFile[]
}

export interface CleanupReport {
  instances_ended: number
  log_rows: number
  expired_sessions: number
}

// ---------- VPN ----------

// ---------- monitor: graphs and alerts ----------

export interface MonitorBucket {
  t: number
  total: number
  client: number
  server: number
  throttled: number
  avg_ms: number
  max_ms: number
  ips: number
  users: number
  login_ok: number
  login_failed: number
  signups: number
  submissions: number
  instance_starts: number
}

export interface AlertMarker {
  id: number
  kind: string
  user_id: number | null
  last_at: number
  status: string
}

export interface MonitorSeries {
  from: number
  to: number
  step: number
  buckets: MonitorBucket[]
  markers: AlertMarker[]
}

export interface HotEntry {
  key: string
  label: string
  user_id: number | null
  count: number
  trend: number[]
}

export interface HotLists {
  minutes: number
  addresses: HotEntry[]
  players: HotEntry[]
}

export interface Heat {
  from: number
  hours: number[]
}

export type AlertSeverity = 'low' | 'medium' | 'high'

export interface MonitorAlert {
  id: number
  kind: string
  label: string
  user_id: number | null
  username: string | null
  ip: string
  count: number
  first_at: number
  last_at: number
  evidence: string[]
  status: 'open' | 'dismissed' | 'banned'
  note: string
  ban_id: number | null
  handled_at: number | null
  severity: AlertSeverity
}

export interface AlertPage {
  total: number
  page: number
  per_page: number
  open_players: number
  open_all: number
  alerts: MonitorAlert[]
}

export interface AlertDetails {
  alert: MonitorAlert
  requests: LogRow[]
  request_total: number
  trend: [number, number][]
}

export interface DetectorConfig {
  enabled: boolean
  alert_at: number
  ban_at: number | null
  window_secs: number
  ban_secs: number | null
}

export interface Detector {
  kind: string
  label: string
  description: string
  config: DetectorConfig
  default: DetectorConfig
  customized: boolean
}

/** What the home page shows. In custom mode the organizer's own sanitized HTML and CSS replace the default page. */
export interface HomeContent {
  mode: 'default' | 'custom'
  headline: string
  subheadline: string
  signin_label: string
  signup_label: string
  welcome: string
  continue_label: string
  banner: string
  about_title: string
  about_text: string
  show_events: boolean
  show_scoreboards: boolean
  footer: string
  custom_html: string
  custom_css: string
}

/** An event whose scoreboard anyone may read. */
export interface PublicEvent {
  name: string
  slug: string
  kind: 'jeopardy' | 'tournament'
  mode?: 'solo' | 'team'
  effective_state: string
  starts_at: number | null
  ends_at: number | null
  scoreboard_public?: boolean
}

export interface EventRules {
  title: string
  body: string
  /** Added by the platform when the event sanctions flag sharing: both sides are sanctioned. */
}

/** Whether the player's tunnel is up right now. `has_profile` is false until they download one. */
export interface VpnConnection {
  has_profile: boolean
  connected: boolean
}

/** The one instance a player has going, in whichever event it is. */
export interface MyInstance {
  instance: {
    id: number
    challenge_id: number
    title: string
    state: 'starting' | 'running'
    event_slug: string
    remaining_secs: number
  } | null
}

export interface VpnStatus {
  enabled: boolean
  /** False when the gateway for this host cannot be reached or does not exist. */
  available?: boolean
  reason?: string
  host?: string
  port?: number
  has_profile?: boolean
  tunnel_ip?: string | null
  issued_at?: number | null
  expires_at?: number | null
}

export interface AdminVpn {
  enabled: boolean
  /** This server runs a gateway of its own. False when every instance lives on a lab host. */
  local?: boolean
  hosts?: {
    id: number
    name: string
    enabled: boolean
    vpn: { host: string; port: number } | null
    gateway: { running: boolean; networks: string[]; error: string | null }
    labs: number
    clients: number
  }[]
  host?: string
  port?: number
  gateway?: { running: boolean; networks: string[]; error: string | null }
  tunnel?: { net: string; capacity: number; used: number }
  lab_pool?: { net: string; capacity: number; used: number }
  clients?: number
  labs?: {
    id: number
    lab_host_id?: number
    event_id: number
    participant: { kind: string; id: number; name: string | null }
    network: string
    subnet: string
    live_instances: number
    last_used_at: number
  }[]
}

export interface VpnSyncReport {
  labs: number
  clients: number
  allows: number
  disconnected: number
}

/** One of the player's running or starting instances, with the challenge it belongs to. */
export interface InstanceListItem {
  id: number
  challenge_id: number
  title: string
  state: InstanceStateName
  network: 'vpn' | 'published'
  host: string | null
  port: number | null
  machine?: boolean
  services?: { name: string; port: number }[]
  remaining_secs: number
  shared?: boolean
}

export interface ScoreSeries {
  participant_id: number
  name: string
  avatar_seed: string
  rank: number
  points: number
  steps: { at: number; total: number }[]
}

export interface ScoreTimeline {
  event_id: number
  mode: string
  from: number
  to: number
  series: ScoreSeries[]
}

// ---------- lab hosts ----------

export interface LabHost {
  id: number
  name: string
  api_url: string
  fingerprint: string | null
  public_host: string
  enabled: boolean
  created_at: number
  last_checked_at: number | null
  last_ok_at: number | null
  last_error: string | null
  /** The host's own VPN gateway as it last reported itself; null when it has none. */
  vpn: { host: string; port: number; only: boolean } | null
  /** Events set to run their instances here. */
  events: number
  live_instances: number
  /** What it can run (docker, vm, windows ...), matched against a challenge's tag. */
  tags: string[]
  settings: LabGuardSettings
  /** The machine as it last reported itself. */
  health: LabHostHealth
}

/** A lab host as the monitor sees it: what it is doing, without the address and certificate. */
export type MonitorLab = Omit<LabHost, 'api_url' | 'fingerprint'>

/** How a host is protected, as an organizer sets it. */
export interface LabGuardSettings {
  /** Off drains the host: no new players, running instances stay. */
  placement_enabled: boolean
  /** At or above it the host takes no new instance; null is off. */
  guard_pct: number | null
  /** Memory kept for the machine itself; null is the larger of 4 GiB and 10 percent. */
  headroom_mb: number | null
  capacity_basis: 'actual' | 'manifest'
  alert_critical_pct: number
  /** How long a new instance counts at its manifest memory; null is 20 s for containers, 120 s for machines. */
  settle_secs: number | null
}

export interface LabHostHealth {
  mem_total_mb: number | null
  mem_used_mb: number | null
  memory_starting_mb: number | null
  disk_total_mb: number | null
  disk_free_mb: number | null
  cpu_pct: number | null
  running: number | null
  starting: number | null
  max_instances: number | null
  fullness: number | null
  guard_active: boolean
  /** No memory reported: fullness comes from the instance count. */
  estimated: boolean
}

export type Placement = 'single' | 'load_balance' | 'fill_first'
export type InstanceMode = 'dedicated' | 'shared'

/** One host of an event, with how full it is. */
export interface EventHost {
  id: number
  name: string
  tags: string[]
  enabled: boolean
  placement_enabled: boolean
  healthy: boolean
  guard_pct: number | null
  guard_active: boolean
  fullness: number
  /** With placed players who run nothing yet counted at their expected load. */
  percent: number
  estimated: boolean
  participants: number
  eligible: boolean
}

export interface EventLabHosts {
  event_id: number
  placement: Placement
  fill_threshold_pct: number
  instance_mode: InstanceMode
  host_switching: boolean
  expected_instances_per_player: number
  stop_on_solve: boolean
  /** Tournaments never share. */
  shared_allowed: boolean
  hosts: EventHost[]
  assignments: { scorer: string; /** The player's username, or the team's name. */ name: string; lab_host_id: number; used: boolean }[]
}

export interface EventLabHostsBody {
  placement: Placement
  lab_hosts: number[]
  fill_threshold_pct: number
  instance_mode: InstanceMode
  host_switching: boolean
  expected_instances_per_player: number
  stop_on_solve: boolean
}

/** What a player sees of the event's VPNs. */
export type PlayerVpns =
  | { pooled: false }
  | {
      pooled: true
      current: number | null
      can_switch: boolean
      switch_note: string | null
      /** A team switches as a whole, by its captain. */
      team: boolean
      hosts: { id: number; name: string; tags: string[]; percent: number; available: boolean; /** Published challenges this VPN cannot run; empty when it runs them all. */ blocked: string[]; mine: boolean }[]
    }

export interface HealthPoint {
  at: number
  reachable: boolean
  mem_used_mb: number | null
  mem_total_mb: number | null
  cpu_pct: number | null
  disk_free_mb: number | null
  disk_total_mb: number | null
  running: number | null
  starting: number | null
  fullness: number | null
  guard_active: boolean
}

export interface HealthHistory {
  lab_host_id: number
  name: string
  from: number
  to: number
  step: number
  guard_pct: number | null
  alert_critical_pct: number
  points: HealthPoint[]
  markers: { at: number; kind: 'guard_on' | 'guard_off' | 'down' | 'up' }[]
  health: LabHostHealth
}

export interface LabHealth {
  name: string
  vpn?: { host: string; port: number; pool: string } | null
  vpn_only?: boolean
  version: string
  api: string
  runtime: string
  mode: 'manifest' | 'open'
  running: number
  max_instances: number
  artifacts: number
  uptime_secs: number
  now: number
  /** What the lab host can run: docker, vm. */
  runtimes?: string[]
  /** How virtual machines run: kvm, or tcg (slow emulation). */
  accel?: 'kvm' | 'tcg' | null
}

export interface LabArtifact {
  artifact: string
  runtime: string
  port: number
  max_ttl_secs: number
  env_allow: string[]
  ports?: { name: string; port: number }[]
  /** False while a virtual machine image is still being unpacked. */
  ready?: boolean
  note?: string | null
  /** What the manifest gives an instance. The lab host runs the smaller of this and what is asked. */
  cpu_millis?: number | null
  memory_mb?: number | null
  pids?: number | null
  /** The flag names the manifest delivers. */
  flags?: string[]
  /** True when the manifest starts a Verifier beside each instance. */
  verifier?: boolean
  display?: 'machine' | 'service' | null
  /** True when the image is a programming language for coding challenges. */
  judge?: boolean
  judge_label?: string | null
}

/** A lab host as the challenge editor sees it: no address, no token. */
export interface LabChoice {
  id: number
  name: string
  enabled: boolean
}

/** What a lab host will run: its artifacts with their runtime, or why it cannot be read. */
export interface LabCatalog {
  ok: boolean
  error?: string
  mode?: 'manifest' | 'open'
  runtime?: string
  runtimes?: string[]
  accel?: 'kvm' | 'tcg' | null
  artifacts?: LabArtifact[]
}

export interface LabCheck {
  ok: boolean
  ms: number
  error?: string
  health?: LabHealth
  artifacts?: LabArtifact[]
  notes?: string[]
}

export interface LabInstance {
  id: string
  name: string
  instance_id: string
  status: string
  host_port: number
  created_at: number
  expires_at: number
  meta: Record<string, string>
  runtime?: string
  ports?: { name: string; guest: number; host: number }[]
  /** False when the platform has no live run for it: an orphan. */
  known: boolean
}

export interface LabBody {
  name?: string
  api_url?: string
  token?: string
  fingerprint?: string
  public_host?: string
  enabled?: boolean
  tags?: string[]
  settings?: LabGuardSettings
}

/** One question of a DFIR challenge. */
export interface DfirItem {
  id: number
  question: string
  answer: FlagSpec
  case_sensitive: boolean
  points: number
  max_attempts: number | null
  /** What the answer should look like, shown to players in the answer box. Empty for none. */
  answer_format: string
}

export type DfirItemBody = Omit<DfirItem, 'id'>

export interface DuelItem {
  id: number
  question: string
  points: number
  solved: boolean
  attempts_left: number | null
  /** What the answer should look like, for the answer box. Empty for none. */
  answer_format: string
}

export interface DuelChallenge {
  id: number
  title: string
  category: string
  description: string
  /** The accepted shape of a flag; none for DFIR questions. */
  flag_format: { prefix: string; suffix: string } | null
  attachments: { id: number; name: string; size: number }[]
  kind: 'flag' | 'instance' | 'dfir'
  points: number
  /** Flags in all and flags your side has found, for a challenge with several flags. */
  flags: [number, number] | null
  /** Points each side has earned on this challenge. */
  earned: [number, number]
  solved: boolean
  attempts_left: number | null
  items: DuelItem[]
  /** Your side has not solved the challenge this one requires: what it asks is hidden. */
  locked: boolean
  /** The title of the challenge that unlocks it for your side. */
  requires: string | null
}

export interface DuelAnswer {
  id: number
  challenge_id: number
  item_id: number | null
  side_team_id: number
  user_id: number
  verdict: 'correct' | 'incorrect'
  points: number
  value: string
  ip: string
  at: number
}

/** A match decided by challenges, as a player or an organizer sees it. */
export interface MatchView {
  match_id: number
  /** `waiting_round`: its round has not been started by an organizer yet. */
  status: 'waiting' | 'waiting_round' | 'open' | 'needs_decision' | 'final'
  closes_at: number | null
  /** Seconds a match lasts once it opens, or null for no limit. */
  duration?: number | null
  round_start?: 'auto' | 'manual'
  win?: 'points' | 'race'
  round?: { stage: string; number: number; started_at: number | null } | null
  you: 0 | 1 | null
  sides: [{ id: number; name: string; score: number }, { id: number; name: string; score: number }]
  challenges: DuelChallenge[]
  answers?: DuelAnswer[]
}

export interface AnswerResult {
  correct: boolean
  points: number
  attempts_left: number | null
  finished: boolean
}

/** Someone an organizer can add to an event: an account in a solo event, a team otherwise. */
export interface Candidate {
  id: number
  name: string
  detail: string
}

/** An Elastic Common Schema event as the SIEM receives it; only what the console shows. */
export interface SiemEvent {
  '@timestamp': string
  message: string
  event: { id: string; action: string; dataset: string; kind: string; severity?: number }
}

export interface SiemOverview {
  token_created_at: number | null
  file: { path: string; requests: 'off' | 'errors' | 'all'; max_mb: number } | null
  status: { last_run_at: number | null; last_ok_at: number | null; last_error: string | null; last_error_at: number | null; written_total: number }
  backlog: Record<string, number> | null
}

/** What stopping many instances at once did. */
export interface StopManyResult {
  stopped: number
  /** Ended on the platform, but the lab host could not be asked: it removes them when it is back. */
  left_to_host: number
  skipped: number
  failed: { id: number; error: string }[]
}

/** Who used one address in the last day (GET /admin/monitor/addresses/{ip}). */
export interface AddressUse {
  ip: string
  since: number
  accounts: number
  devices: number
  requests: number
  /** More than one account or browser: an address ban would block all of them. */
  shared: boolean
}
