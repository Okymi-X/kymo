import { ApiError, baseHeaders, request } from './client'
import { FETCH_SIZE } from '../lib/paging'
import type { ChallengeSettings, Tournament } from './types'
import type {
  AddressUse,
  SiemEvent,
  SiemOverview,
  AdminChallenge,
  SolverPage,
  AdminRounds,
  LockPreview,
  AdminVpn,
  AlertDetails,
  AlertPage,
  Detector,
  DetectorConfig,
  Heat,
  HotLists,
  MonitorAlert,
  MonitorSeries,
  EventRules,
  HomeContent,
  PublicEvent,
  MyInstance,
  VpnConnection,
  AdminInstances,
  StopManyResult,
  VerifyLogEntry,
  AuditPage,
  Ban,
  BackupFile,
  BackupListing,
  Category,
  ChallengeBody,
  ChallengeList,
  CleanupReport,
  EventBody,
  EventInfo,
  Health,
  HintUnlock,
  InstanceListItem,
  InstanceView,
  JeopardySettings,
  LogPage,
  Me,
  MonitorSummary,
  Page,
  Participant,
  RefereeEvent,
  Progress,
  RateRule,
  RateRuleBody,
  Role,
  Scoreboard,
  CodeConfig,
  CodeMatch,
  CodeMatchDetail,
  IntegrityPlayer,
  CodeResult,
  LabCatalog,
  LabChoice,
  OrganizerSession,
  SessionOut,
  LabBody,
  LabCheck,
  LabHost,
  MonitorLab,
  EventLabHosts,
  EventLabHostsBody,
  HealthHistory,
  PlayerVpns,
  LabInstance,
  ScoreTimeline,
  SubmissionLine,
  SubmitResult,
  Team,
  TeamProgress,
  User,
  Verdict,
  VpnStatus,
  VpnSyncReport,
  MyPermissions,
  Permission,
  PermissionMatrix,
  AnswerResult,
  DfirItem,
  DfirItemBody,
  MatchView,
  Candidate,
} from './platformTypes'

const BASE = '/api/v1'
const enc = encodeURIComponent

/** Builds `?a=1&b=2` from the defined values only. */
/** Rows on one scoreboard page: the first page is the top 100. */
export const BOARD_PAGE = 100

export function query(params: Record<string, string | number | boolean | undefined | null>): string {
  const q = new URLSearchParams()
  for (const [k, v] of Object.entries(params)) if (v !== undefined && v !== null && v !== '') q.set(k, String(v))
  const text = q.toString()
  return text ? `?${text}` : ''
}

/** Fetches a file that needs the session (the server wants a bearer token) and saves it. */
export async function downloadFile(path: string, fallbackName: string, method: 'GET' | 'POST' = 'GET'): Promise<void> {
  const res = await fetch(BASE + path, { method, headers: baseHeaders() })
  if (!res.ok) {
    const data: unknown = await res.json().catch(() => null)
    throw new ApiError(res.status, (data as { error?: string } | null)?.error ?? 'Download failed')
  }
  const disposition = res.headers.get('content-disposition') ?? ''
  const name = /filename="([^"]+)"/.exec(disposition)?.[1] ?? fallbackName
  const url = URL.createObjectURL(await res.blob())
  const link = document.createElement('a')
  link.href = url
  link.download = name
  document.body.append(link)
  link.click()
  link.remove()
  URL.revokeObjectURL(url)
}

/** A virtual machine's console as an image the page can show: fetched with the session, because an
 *  image tag cannot send it. The caller revokes the address when done. */
export async function fetchImage(path: string): Promise<string> {
  const res = await fetch(BASE + path, { headers: baseHeaders() })
  if (!res.ok) {
    const data: unknown = await res.json().catch(() => null)
    throw new ApiError(res.status, (data as { error?: string } | null)?.error ?? 'Could not load the image')
  }
  return URL.createObjectURL(await res.blob())
}

/** A plain text answer, such as the organizer's preview of a template file. */
async function fetchText(path: string): Promise<string> {
  const res = await fetch(BASE + path, { headers: baseHeaders() })
  if (!res.ok) {
    const data: unknown = await res.json().catch(() => null)
    throw new ApiError(res.status, (data as { error?: string } | null)?.error ?? 'Could not load the preview')
  }
  return res.text()
}

const ev = (slug: string) => `/events/${enc(slug)}`
const ch = (slug: string, id: number) => `${ev(slug)}/challenges/${id}`

export const platform = {
  // accounts
  signUpsOpen: () => request<{ open: boolean; contact: string }>('GET', '/registration'),
  register: (username: string, password: string, email?: string) =>
    request<SessionOut>('POST', '/auth/register', { username, password, ...(email ? { email } : {}) }),
  organizerLogin: (username: string, password: string) => request<OrganizerSession>('POST', '/admin/auth/login', { username, password }),
  playerLogin: (username: string, password: string) => request<SessionOut>('POST', '/auth/player-login', { username, password }),
  me: () => request<Me>('GET', '/me'),
  updateMe: (body: { display_name?: string; bio?: string; current_password?: string; new_password?: string }) =>
    request<User>('PUT', '/me', body),

  // events
  events: () => request<EventInfo[]>('GET', '/events'),
  event: (slug: string) => request<EventInfo>('GET', ev(slug)),
  register_for: (slug: string) => request<{ registered: boolean }>('POST', `${ev(slug)}/register`),
  unregister: (slug: string) => request<void>('DELETE', `${ev(slug)}/register`),

  // playing
  challenges: (slug: string) => request<ChallengeList>('GET', `${ev(slug)}/challenges`),
  submitItem: (slug: string, id: number, item: number, flag: string) => request<SubmitResult>('POST', `${ch(slug, id)}/items/${item}/submit`, { flag }),
  integrity: (event: number) => request<{ players: IntegrityPlayer[] }>('GET', `/admin/events/${event}/integrity`),
  disqualify: (event: number, userId: number, reason: string) => request<void>('POST', `/admin/events/${event}/disqualify`, { user_id: userId, reason }),
  reinstate: (event: number, userId: number) => request<void>('DELETE', `/admin/events/${event}/disqualify/${userId}`),
  refereeEvents: () => request<RefereeEvent[]>('GET', '/admin/referee/events'),
  refereeParticipants: (event: number) => request<Participant[]>('GET', `/admin/referee/events/${event}/participants`),
  eventRounds: (event: number) => request<AdminRounds>('GET', `/admin/events/${event}/rounds`),
  saveEventRounds: (event: number, enabled: boolean, lockLate: boolean, rounds: { name: string; minutes: number; scheduled_at: number | null; keep_top: number | null; min_flags: number | null }[]) => request<AdminRounds>('PUT', `/admin/events/${event}/rounds`, { enabled, lock_late: lockLate, rounds }),
  startEventRound: (event: number, number: number) => request<AdminRounds>('POST', `/admin/events/${event}/rounds/${number}/start`),
  endEventRound: (event: number, number: number) => request<AdminRounds>('POST', `/admin/events/${event}/rounds/${number}/end`),
  lockBelow: (event: number, round: number, dryRun: boolean) => request<LockPreview>('POST', `/admin/events/${event}/rounds/${round}/lock-below`, { dry_run: dryRun }),
  unlockAll: (event: number) => request<AdminRounds>('POST', `/admin/events/${event}/rounds/unlock-all`),
  lockParticipant: (event: number, participant: number) => request<void>('POST', `/admin/events/${event}/participants/${participant}/lock`),
  unlockParticipant: (event: number, participant: number) => request<void>('DELETE', `/admin/events/${event}/participants/${participant}/lock`),
  disqualifyParticipant: (event: number, participant: number, reason: string) => request<void>('POST', `/admin/events/${event}/participants/${participant}/disqualify`, { reason }),
  reinstateParticipant: (event: number, participant: number) => request<void>('DELETE', `/admin/events/${event}/participants/${participant}/disqualify`),
  forgiveStrikes: (event: number, userId: number) => request<void>('DELETE', `/admin/events/${event}/strikes/${userId}`),
  codeMatches: (event: number) => request<{ matches: CodeMatch[] }>('GET', `/admin/events/${event}/code-matches`),
  codeMatch: (id: number) => request<CodeMatchDetail>('GET', `/admin/code-matches/${id}`),
  dismissCodeMatch: (id: number) => request<void>('POST', `/admin/code-matches/${id}/dismiss`),
  runCode: (slug: string, id: number, language: string, source: string) => request<CodeResult>('POST', `${ch(slug, id)}/code`, { language, source }),
  putCode: (id: number, config: CodeConfig) => request<CodeConfig>('PUT', `/admin/challenges/${id}/code`, config),
  testCode: (id: number, language: string, source: string) => request<CodeResult>('POST', `/admin/challenges/${id}/code/test`, { language, source }),
  submit: (slug: string, id: number, flag: string) => request<SubmitResult>('POST', `${ch(slug, id)}/submit`, { flag }),
  unlockHint: (slug: string, id: number, hint: number) => request<HintUnlock>('POST', `${ch(slug, id)}/hints/${hint}/unlock`),
  download: (slug: string, id: number, attachment: number, name: string) =>
    downloadFile(`${ch(slug, id)}/attachments/${attachment}`, name),
  instance: (slug: string, id: number) => request<InstanceView>('GET', `${ch(slug, id)}/instance`),
  startInstance: (slug: string, id: number) => request<InstanceView>('POST', `${ch(slug, id)}/instance`),
  restartInstance: (slug: string, id: number) => request<InstanceView>('POST', `${ch(slug, id)}/instance/restart`),
  stopInstance: (slug: string, id: number) => request<InstanceView>('DELETE', `${ch(slug, id)}/instance`),
  instances: (slug: string) => request<{ instances: InstanceListItem[] }>('GET', `${ev(slug)}/instances`),
  scoreTimeline: (slug: string, top: number) => request<ScoreTimeline>('GET', `${ev(slug)}/scoreboard/timeline?top=${top}`),
  scoreboard: (slug: string, page = 1) => request<Scoreboard>('GET', `${ev(slug)}/scoreboard${query({ matrix: true, page, per_page: BOARD_PAGE })}`),
  progress: (slug: string) => request<Progress>('GET', `${ev(slug)}/progress`),

  // VPN
  vpnStatus: (labHost: number | null = null) => request<VpnStatus>('GET', labHost === null ? '/vpn' : `/vpn?lab_host=${labHost}`),
  home: () => request<HomeContent>('GET', '/home'),
  saveHome: (home: HomeContent) => request<HomeContent>('PUT', '/admin/home', home),
  resetHome: () => request<HomeContent>('DELETE', '/admin/home'),
  publicScoreboards: () => request<PublicEvent[]>('GET', '/public/scoreboards'),
  publicEvent: (slug: string) => request<PublicEvent>('GET', `/public/events/${encodeURIComponent(slug)}`),
  eventRules: (slug: string) => request<EventRules>('GET', `${ev(slug)}/rules`),
  saveEventRules: (id: number, rules: EventRules) => request<EventRules>('PUT', `/admin/events/${id}/rules`, rules),
  vpnConnection: () => request<VpnConnection>('GET', '/vpn/connection'),
  myInstance: () => request<MyInstance>('GET', '/me/instance'),
  vpnProfile: (labHost: number | null = null, event?: string) =>
    downloadFile(`/vpn/profile?${new URLSearchParams({ ...(labHost === null ? {} : { lab_host: String(labHost) }), ...(event === undefined ? {} : { event }) }).toString()}`, 'kymo.ovpn', 'POST'),
  labs: () => request<{ labs: LabHost[] }>('GET', '/admin/labs'),
  monitorLabs: () => request<{ labs: MonitorLab[] }>('GET', '/admin/monitor/labs'),
  labChoices: () => request<{ labs: LabChoice[] }>('GET', '/admin/lab-choices'),
  labCatalog: (id: number) => request<LabCatalog>('GET', `/admin/lab-choices/${id}/artifacts`),
  createLab: (body: LabBody) => request<{ lab: LabHost; check: LabCheck }>('POST', '/admin/labs', body),
  updateLab: (id: number, body: LabBody) => request<{ lab: LabHost }>('PUT', `/admin/labs/${id}`, body),
  deleteLab: (id: number) => request<void>('DELETE', `/admin/labs/${id}`),
  testLab: (id: number) => request<LabCheck>('POST', `/admin/labs/${id}/test`),
  labInstances: (id: number) => request<{ instances: LabInstance[] }>('GET', `/admin/labs/${id}/instances`),
  labScreen: (id: number, name: string) => fetchImage(`/admin/labs/${id}/instances/${encodeURIComponent(name)}/screen`),
  reconcileLab: (id: number) => request<{ removed: string[] }>('POST', `/admin/labs/${id}/reconcile`),
  /** The mode is sent with the host because the two must agree: the VPN needs a gateway there. */
  eventLabHosts: (event: number) => request<EventLabHosts>('GET', `/admin/events/${event}/lab-hosts`),
  setEventLabHosts: (event: number, body: EventLabHostsBody) => request<EventLabHosts>('PUT', `/admin/events/${event}/lab-hosts`, body),
  assignParticipant: (event: number, scorer: string, labHost: number) =>
    request<EventLabHosts>('PUT', `/admin/events/${event}/assignments/${encodeURIComponent(scorer)}`, { lab_host_id: labHost }),
  setChallengePlacement: (challenge: number, body: { requires_tag: string | null; shareable: boolean; max_users_per_instance: number | null }) =>
    request<{ challenge_id: number; requires_tag: string | null; shareable: boolean; max_users_per_instance: number | null; pin_notice: string | null; dedicated_because: string | null }>(
      'PUT',
      `/admin/challenges/${challenge}/placement`,
      body,
    ),
  labHealthHistory: (lab: number, from?: number, to?: number) =>
    request<HealthHistory>('GET', `/admin/labs/${lab}/health-history${from === undefined ? '' : `?from=${from}&to=${to ?? Math.floor(Date.now() / 1000)}`}`),
  playerVpns: (slug: string) => request<PlayerVpns>('GET', `/events/${slug}/lab-hosts`),
  switchVpn: (slug: string, labHost: number) => request<PlayerVpns>('POST', `/events/${slug}/lab-host`, { lab_host_id: labHost }),
  setEventLab: (event: number, lab: number | null, mode?: 'published' | 'vpn') =>
    request<{ event_id: number; lab_host_id: number | null; network_mode: string }>('PUT', `/admin/events/${event}/lab`, { lab_host_id: lab, ...(mode ? { network_mode: mode } : {}) }),
  /** Where one challenge's instances run, overriding the event's lab host; null follows the event. */
  setChallengeLab: (challenge: number, lab: number | null) =>
    request<{ challenge_id: number; lab_host_id: number | null }>('PUT', `/admin/challenges/${challenge}/lab`, { lab_host_id: lab }),
  adminVpn: () => request<AdminVpn>('GET', '/admin/vpn'),
  syncVpn: () => request<VpnSyncReport>('POST', '/admin/vpn/sync'),
  revokeVpnClient: (userId: number) => request<void>('DELETE', `/admin/vpn/clients/${userId}`),
  setNetworkMode: (event: number, mode: 'published' | 'vpn') =>
    request<{ event_id: number; network_mode: string }>('PUT', `/admin/events/${event}/network`, { mode }),
  setMaxStarts: (event: number, maxStarts: number) =>
    request<EventInfo>('PUT', `/admin/events/${event}/max-starts`, { max_starts: maxStarts }),

  // teams
  myTeam: () => request<Team>('GET', '/teams/mine'),
  createTeam: (name: string) => request<Team>('POST', '/teams', { name }),
  joinTeam: (invite_code: string) => request<Team>('POST', '/teams/join', { invite_code }),
  leaveTeam: (id: number) => request<void>('POST', `/teams/${id}/leave`),
  rotateCode: (id: number) => request<{ invite_code: string }>('POST', `/teams/${id}/invite-code/rotate`),
  kick: (team: number, user: number) => request<void>('DELETE', `/teams/${team}/members/${user}`),
  teamProgress: (id: number, slug: string) => request<TeamProgress>('GET', `/teams/${id}/progress${query({ event: slug })}`),

  // administration
  adminEvents: () => request<EventInfo[]>('GET', '/admin/events'),
  createEvent: (body: EventBody) => request<EventInfo>('POST', '/admin/events', body),
  updateEvent: (id: number, body: Partial<EventBody>) => request<EventInfo>('PUT', `/admin/events/${id}`, body),
  setEventState: (id: number, state: string) => request<EventInfo>('POST', `/admin/events/${id}/state`, { state }),
  deleteEvent: (id: number) => request<void>('DELETE', `/admin/events/${id}`),
  /** One server page (50) of an event's participants, optionally narrowed by name. */
  participants: (id: number, params: { q?: string; page?: number } = {}) =>
    request<Page<Participant>>('GET', `/admin/events/${id}/participants${query({ q: params.q?.trim() || undefined, page: params.page, per_page: FETCH_SIZE })}`),
  setScoreboardPublic: (id: number, value: boolean) => request<unknown>('POST', `/admin/events/${id}/scoreboard`, { public: value }),
  categories: (id: number) => request<Category[]>('GET', `/admin/events/${id}/categories`),
  createCategory: (id: number, name: string) => request<Category>('POST', `/admin/events/${id}/categories`, { name }),
  deleteCategory: (id: number) => request<void>('DELETE', `/admin/categories/${id}`),
  adminChallenges: (id: number) => request<AdminChallenge[]>('GET', `/admin/events/${id}/challenges`),
  createChallenge: (event: number, body: ChallengeBody) => request<AdminChallenge>('POST', `/admin/events/${event}/challenges`, body),
  updateChallenge: (id: number, body: ChallengeBody) => request<AdminChallenge>('PUT', `/admin/challenges/${id}`, body),
  deleteChallenge: (id: number) => request<void>('DELETE', `/admin/challenges/${id}`),
  publishChallenge: (id: number) => request<AdminChallenge>('POST', `/admin/challenges/${id}/publish`),
  unpublishChallenge: (id: number) => request<AdminChallenge>('POST', `/admin/challenges/${id}/unpublish`),
  retireChallenge: (id: number) => request<AdminChallenge>('POST', `/admin/challenges/${id}/retire`),
  testFlag: (id: number, flag: string) => request<{ verdict: Verdict }>('POST', `/admin/challenges/${id}/test`, { flag }),
  addHint: (challenge: number, content: string, cost: number) =>
    request<unknown>('POST', `/admin/challenges/${challenge}/hints`, { content, cost }),
  deleteHint: (id: number) => request<void>('DELETE', `/admin/hints/${id}`),
  uploadAttachment: async (challenge: number, file: File, template = false) => {
    const data = new Uint8Array(await file.arrayBuffer())
    let binary = ''
    for (const byte of data) binary += String.fromCharCode(byte)
    return request<unknown>('POST', `/admin/challenges/${challenge}/attachments${template ? '?template=true' : ''}`, {
      name: file.name,
      mime: file.type || 'application/octet-stream',
      data_base64: btoa(binary),
    })
  },
  previewAttachment: (id: number) => fetchText(`/admin/attachments/${id}/preview`),
  deleteAttachment: (id: number) => request<void>('DELETE', `/admin/attachments/${id}`),
  jeopardySettings: (id: number) => request<JeopardySettings>('GET', `/admin/events/${id}/jeopardy`),
  saveJeopardySettings: (id: number, body: JeopardySettings) => request<JeopardySettings>('PUT', `/admin/events/${id}/jeopardy`, body),
  submissions: (id: number, params: { page?: number; verdict?: string; user_id?: number; challenge_id?: number; ip?: string }) =>
    request<Page<SubmissionLine>>('GET', `/admin/events/${id}/submissions${query({ per_page: 25, ...params })}`),
  /** One server page (50 runs) of an event's instances; the screen shows 25 of them at a time. */
  adminInstances: (id: number, params: { live?: boolean; from?: number | null; to?: number | null; q?: string; state?: string; page?: number } = {}) =>
    request<AdminInstances>(
      'GET',
      `/admin/events/${id}/instances${query({ live: params.live || undefined, from: params.from, to: params.to, q: params.q?.trim() || undefined, state: params.state || undefined, page: params.page, per_page: FETCH_SIZE })}`,
    ),
  stopAdminInstances: (eventId: number, body: { ids?: number[]; all_live?: boolean; from?: number | null; to?: number | null; q?: string }) =>
    request<StopManyResult>('POST', `/admin/events/${eventId}/instances/stop`, body),
  stopAdminInstance: (id: number) => request<unknown>('DELETE', `/admin/instances/${id}`),
  adminInstanceFlags: (id: number) => request<{ flags: { name: string; label: string; value: string }[] }>('GET', `/admin/instances/${id}/flags`),
  adminVerifyLog: (id: number) => request<{ log: VerifyLogEntry[] }>('GET', `/admin/instances/${id}/verify-log`),
  exportScoreboard: (id: number, slug: string) => downloadFile(`/admin/events/${id}/scoreboard.csv`, `${slug}-scoreboard.csv`),
  exportEvent: (id: number, slug: string) => downloadFile(`/admin/events/${id}/export`, `${slug}.kymo-event.json`),
  importEvent: (bundle: string, keepTimes: boolean, keepState: boolean) =>
    request<EventInfo>('POST', `/admin/events/import${query({ keep_times: keepTimes || undefined, keep_state: keepState || undefined })}`, JSON.parse(bundle)),

  users: (params: { q?: string; page?: number }) => request<Page<User>>('GET', `/admin/users${query({ per_page: 25, ...params })}`),
  deleteUser: (id: number) => request<void>('DELETE', `/admin/users/${id}`),
  updateUser: (id: number, body: { role?: Role; banned?: boolean; display_name?: string; bio?: string; email?: string; new_password?: string }) => request<User>('PUT', `/admin/users/${id}`, body),
  registrationOpen: () => request<{ open: boolean }>('GET', '/admin/registration'),
  revealSubmission: (eventId: number, id: number) => request<{ value: string }>('GET', `/admin/events/${eventId}/submissions/${id}/value`),
  createUser: (body: { username: string; email?: string; role?: Role; password?: string }) =>
    request<{ user: User; temporary_password: string | null }>('POST', '/admin/users', body),
  dfirItems: (challenge: number) => request<DfirItem[]>('GET', `/admin/challenges/${challenge}/items`),
  saveDfirItems: (challenge: number, items: DfirItemBody[]) => request<DfirItem[]>('PUT', `/admin/challenges/${challenge}/items`, { items }),
  saveChallengeSettings: (tournament: number, body: ChallengeSettings) => request<Tournament>('PUT', `/admin/tournaments/${tournament}/challenge-settings`, body),
  fillRoster: (tournament: number) => request<Tournament>('POST', `/admin/tournaments/${tournament}/roster/from-registrations`),
  staffMatch: (tournament: number, match: number) => request<MatchView>('GET', `/admin/tournaments/${tournament}/matches/${match}/duel`),
  assignMatch: (tournament: number, match: number, challengeIds: number[]) =>
    request<MatchView>('PUT', `/admin/tournaments/${tournament}/matches/${match}/challenges`, { challenge_ids: challengeIds }),
  startRound: (tournament: number, stage: string, round: number) =>
    request<Tournament>('POST', `/admin/tournaments/${tournament}/rounds/start`, { stage, round }),
  finalizeMatch: (tournament: number, match: number, winner?: 'a' | 'b') =>
    request<MatchView>('POST', `/admin/tournaments/${tournament}/matches/${match}/finalize`, winner ? { winner } : {}),
  restartMatch: (tournament: number, match: number) => request<void>('POST', `/admin/tournaments/${tournament}/matches/${match}/restart`),
  myMatches: (slug: string) => request<{ matches: number[] }>('GET', `/tournaments/${encodeURIComponent(slug)}/play/mine`),
  playMatch: (slug: string, match: number) => request<MatchView>('GET', `/tournaments/${encodeURIComponent(slug)}/matches/${match}/play`),
  answerMatch: (slug: string, match: number, challenge: number, value: string, itemId?: number) =>
    request<AnswerResult>('POST', `/tournaments/${encodeURIComponent(slug)}/matches/${match}/challenges/${challenge}/submit`, { value, item_id: itemId }),
  candidates: (event: number, q: string) => request<Candidate[]>('GET', `/admin/events/${event}/candidates${query({ q })}`),
  addParticipant: (event: number, body: { user_id?: number; team_id?: number }) => request<Participant[]>('POST', `/admin/events/${event}/participants`, body),
  removeParticipant: (event: number, participant: number) => request<Participant[]>('DELETE', `/admin/events/${event}/participants/${participant}`),
  setRegistrationClosed: (id: number, closed: boolean) => request<EventInfo>('PUT', `/admin/events/${id}/registration`, { closed }),
  permissionMatrix: () => request<PermissionMatrix>('GET', '/admin/permissions'),
  savePermissions: (roles: Partial<Record<Role, Permission[]>>) => request<PermissionMatrix>('PUT', '/admin/permissions', { roles }),
  resetPermissions: () => request<PermissionMatrix>('POST', '/admin/permissions/reset'),
  playerSolvers: (slug: string, challengeId: number, page: number) => request<SolverPage>('GET', `${ev(slug)}/challenges/${challengeId}/solvers?page=${page}`),
  solvers: (challengeId: number, page: number) => request<SolverPage>('GET', `/admin/challenges/${challengeId}/solvers?page=${page}`),
  myPermissions: () => request<MyPermissions>('GET', '/permissions/mine'),
  contact: () => request<{ contact: string }>('GET', '/admin/contact'),
  setContact: (contact: string) => request<{ contact: string }>('PUT', '/admin/contact', { contact }),
  setRegistrationOpen: (open: boolean) => request<{ open: boolean }>('PUT', '/admin/registration', { open }),

  // monitor
  requests: (params: { page?: number; ip?: string; user_id?: number; route?: string; status?: number; min_status?: number; since?: number; until?: number }) =>
    request<LogPage>('GET', `/admin/monitor/requests${query({ per_page: 50, ...params })}`),
  monitorSeries: (minutes: number) => request<MonitorSeries>('GET', `/admin/monitor/series${query({ minutes })}`),
  monitorHot: (minutes = 5) => request<HotLists>('GET', `/admin/monitor/hot${query({ minutes })}`),
  monitorHeat: () => request<Heat>('GET', '/admin/monitor/heatmap'),
  alerts: (params: { status?: 'open' | 'handled' | 'all'; who?: 'players' | 'all'; page?: number; per_page?: number }) =>
    request<AlertPage>('GET', `/admin/monitor/alerts${query(params)}`),
  alertDetails: (id: number) => request<AlertDetails>('GET', `/admin/monitor/alerts/${id}`),
  dismissAlert: (id: number, note: string) => request<MonitorAlert>('POST', `/admin/monitor/alerts/${id}/dismiss`, { note }),
  banFromAlert: (id: number, body: { kind: 'user' | 'ip'; duration_secs?: number; reason?: string }) =>
    request<MonitorAlert>('POST', `/admin/monitor/alerts/${id}/ban`, body),
  detectors: () => request<{ detectors: Detector[] }>('GET', '/admin/monitor/detectors'),
  saveDetector: (kind: string, config: DetectorConfig) => request<{ detectors: Detector[] }>('PUT', `/admin/monitor/detectors/${kind}`, config),
  resetDetector: (kind: string) => request<{ detectors: Detector[] }>('DELETE', `/admin/monitor/detectors/${kind}`),
  monitorSummary: (minutes: number) => request<MonitorSummary>('GET', `/admin/monitor/summary${query({ minutes })}`),
  rules: () => request<{ rules: RateRule[] }>('GET', '/admin/monitor/rules'),
  createRule: (body: RateRuleBody) => request<RateRule>('POST', '/admin/monitor/rules', body),
  updateRule: (id: number, body: RateRuleBody) => request<RateRule>('PUT', `/admin/monitor/rules/${id}`, body),
  deleteRule: (id: number) => request<void>('DELETE', `/admin/monitor/rules/${id}`),
  bans: () => request<{ bans: Ban[] }>('GET', '/admin/monitor/bans'),
  createBan: (body: { kind: 'ip' | 'user'; subject?: string; username?: string; reason: string; duration_secs?: number }) =>
    request<Ban>('POST', '/admin/monitor/bans', body),
  liftBan: (id: number) => request<Ban>('DELETE', `/admin/monitor/bans/${id}`),
  addressUse: (ip: string) => request<AddressUse>('GET', `/admin/monitor/addresses/${encodeURIComponent(ip)}`),
  audit: (params: { page?: number; action?: string; q?: string; per_page?: number }) => request<AuditPage>('GET', `/admin/monitor/audit${query({ per_page: 25, ...params })}`),

  // operations
  health: () => request<Health>('GET', '/admin/ops/health'),
  backups: () => request<BackupListing>('GET', '/admin/ops/backups'),
  createBackup: () => request<BackupFile>('POST', '/admin/ops/backups'),
  downloadBackup: () => downloadFile('/admin/ops/backup/download', 'kymo-backup.db'),
  cleanup: () => request<CleanupReport>('POST', '/admin/ops/cleanup'),
  siem: () => request<SiemOverview>('GET', '/admin/siem'),
  siemPreview: () => request<{ events: SiemEvent[] }>('GET', '/admin/siem/preview'),
  siemIssueToken: () => request<{ token: string }>('POST', '/admin/siem/token'),
  siemRevokeToken: () => request<{ ok: boolean }>('DELETE', '/admin/siem/token'),
  siemTestFile: () => request<{ ok: boolean; path: string }>('POST', '/admin/siem/test'),
}
