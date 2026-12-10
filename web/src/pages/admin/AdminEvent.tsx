import { InfoTip } from '../../components/InfoTip'
import { keepPreviousData, useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { Download, ExternalLink, Plus, X } from 'lucide-react'
import { useEffect, useRef, useState, type FormEvent } from 'react'
import { Link, useNavigate, useParams, useSearchParams } from 'react-router'
import { platform } from '../../api/platform'
import type { AdminChallenge, Candidate, EventInfo, JeopardySettings, Participant, RegistrationPolicy, SubmissionLine } from '../../api/platformTypes'
import { BackLink } from '../../components/BackLink'
import { ConfirmDialog } from '../../components/ConfirmDialog'
import { DisqualifyDialog } from '../../components/platform/DisqualifyDialog'
import { DataTable, Empty, Gate, Loading, Panel, Pill, StatePill, TD, Toggle } from '../../components/platform/bits'
import { Pager } from '../../components/Pager'
import { Tabs, type TabItem } from '../../components/Tabs'
import { Button, ErrorText, Field, Input, PageTitle, Select, StatusPill, Textarea } from '../../components/ui'
import { fromLocalInput, scoringLabel, stateLabel, toLocalInput, verdictText, labLabel } from '../../lib/platform'
import { fetchPageFor, viewRange, viewRows } from '../../lib/paging'
import { timeAgo } from '../../lib/time'
import { useDebounced } from '../../lib/useDebounced'
import { usePageTitle } from '../../lib/usePageTitle'
import { useTournament } from '../../api/hooks'
import { useMyPermissions } from '../../api/platformHooks'
import { RosterEditor } from '../../components/RosterEditor'
import { TournamentAdmin } from '../../components/TournamentAdmin'
import { formatLabel } from '../../lib/labels'
import { ChallengeEditor } from './ChallengeEditor'
import { challengeType } from '../../lib/delivery'
import { StateStepper } from '../../components/platform/StateStepper'
import { movesFrom, statusLine } from '../../lib/lifecycle'
import { canGoLive, readiness, type Check } from '../../lib/readiness'
import { InstanceDetails } from './InstanceDetails'
import { LabPoolPanel } from './LabPoolPanel'
import { IntegrityTab } from './Integrity'
import { RulesEditor } from '../../components/platform/RulesEditor'
import { TournamentChallengeSettings } from './TournamentChallenges'
import { RoundsTab } from './RoundsTab'

type View = 'overview' | 'settings' | 'tournament' | 'challenges' | 'rounds' | 'participants' | 'submissions' | 'integrity' | 'infrastructure' | 'instances'

const TIE_BREAKS: { id: JeopardySettings['tie_breaks'][number]; label: string }[] = [
  { id: 'earliest_last_solve', label: 'Reached the score first' },
  { id: 'most_solves', label: 'More solved challenges' },
  { id: 'first_blood', label: 'More first bloods' },
]

/** What is still missing before the event can go live, each with the tab that fixes it. */
function Readiness({ checks, loading, onOpen }: { checks: Check[]; loading: boolean; onOpen: (view: View) => void }) {
  const ready = canGoLive(checks)
  const tone = { ok: 'text-win', warn: 'text-accent', block: 'text-danger' } as const
  const mark = { ok: 'OK', warn: 'Check', block: 'Needed' } as const
  return (
    <Panel className="flex flex-col gap-3">
      <div className="flex flex-wrap items-center gap-3">
        <h2 className="text-lg font-semibold tracking-tight">Before it goes live</h2>
        {!loading && <Pill tone={ready ? 'text-win' : 'text-danger'}>{ready ? 'Ready' : 'Not ready'}</Pill>}
      </div>
      {loading ? (
        <Loading />
      ) : (
        <ul className="flex flex-col divide-y divide-line">
          {checks.map((c) => (
            <li key={c.id} className="flex flex-wrap items-center gap-3 py-2 text-sm">
              <span className={`w-14 shrink-0 text-xs font-semibold ${tone[c.level]}`}>{mark[c.level]}</span>
              <span className="min-w-0 flex-1">{c.text}</span>
              {c.level !== 'ok' && (
                <button type="button" onClick={() => onOpen(c.view)} className="text-sm font-medium text-accent hover:underline">
                  Fix
                </button>
              )}
            </li>
          ))}
        </ul>
      )}
    </Panel>
  )
}

/** What an organizer wants to know about a running event, and the places to act on it. */
function AtAGlance({ event, onOpen }: { event: EventInfo; onOpen: (view: View) => void }) {
  const where = event.placement !== 'single' ? 'Several lab hosts' : event.lab_host_id === null ? 'This server' : 'Lab host'
  const tile = (label: string, value: string) => (
    <div className="flex flex-col gap-0.5">
      <dt className="text-xs text-muted">{label}</dt>
      <dd className="text-sm font-medium">{value}</dd>
    </div>
  )
  return (
    <Panel className="flex flex-col gap-4">
      <dl className="grid gap-4 sm:grid-cols-3">
        {tile('Scoreboard', event.scoreboard_public ? 'Public' : 'Players only')}
        {tile('Instances', event.kind === 'jeopardy' ? `${where} · ${event.network_mode === 'vpn' ? 'VPN' : 'published ports'}` : 'Per match')}
        {tile('Scoring', event.mode === 'team' ? 'Teams' : 'Solo')}
      </dl>
      <div className="-ml-3.5 flex flex-wrap gap-1">
        {event.kind === 'jeopardy' && (
          <Button variant="ghost" onClick={() => onOpen('submissions')}>
            Submissions
          </Button>
        )}
        <Button variant="ghost" onClick={() => onOpen('participants')}>
          Participants
        </Button>
        <Button variant="ghost" onClick={() => onOpen('instances')}>
          Instances
        </Button>
      </div>
    </Panel>
  )
}

function Overview({ event, onOpen }: { event: EventInfo; onOpen: (view: View) => void }) {
  const client = useQueryClient()
  const navigate = useNavigate()
  const done = () => {
    void client.invalidateQueries({ queryKey: ['admin-event', event.id] })
    void client.invalidateQueries({ queryKey: ['admin-events'] })
  }
  const move = useMutation({
    mutationFn: (state: string) => platform.setEventState(event.id, state),
    onSuccess: () => {
      setConfirming(null)
      done()
    },
  })
  // Ending stops play for everyone, and archiving cannot be undone: both are asked first.
  const [confirming, setConfirming] = useState<'ended' | 'archived' | null>(null)
  const regSwitch = useMutation({ mutationFn: (closed: boolean) => platform.setRegistrationClosed(event.id, closed), onSuccess: done })
  // Closed by its policy (with the start, or at a time) rather than by the organizer: reopening
  // means keeping it open until the organizer closes it.
  const keepOpen = useMutation({ mutationFn: () => platform.updateEvent(event.id, { registration_policy: 'manual' }), onSuccess: done })
  const closedByPolicy = !event.registration_open && !event.registration_closed && event.registration_policy !== 'manual'
  const [removing, setRemoving] = useState(false)
  const remove = useMutation({
    mutationFn: () => platform.deleteEvent(event.id),
    onSuccess: () => {
      done()
      navigate('/organizer/events')
    },
  })
  const exportBundle = useMutation({ mutationFn: () => platform.exportEvent(event.id, event.slug) })
  const exportBoard = useMutation({ mutationFn: () => platform.exportScoreboard(event.id, event.slug) })
  const [now] = useState(() => Date.now())
  const cats = useQuery({ queryKey: ['admin-categories', event.id], queryFn: () => platform.categories(event.id), enabled: event.kind === 'jeopardy' })
  const list = useQuery({ queryKey: ['admin-challenges', event.id], queryFn: () => platform.adminChallenges(event.id), enabled: event.kind === 'jeopardy' })
  const checks = readiness({ event, categories: cats.data?.length ?? 0, challenges: list.data ?? [] })
  const loadingChecks = event.kind === 'jeopardy' && (cats.isPending || list.isPending)
  return (
    <div className="flex flex-col gap-6">
      <Panel className="flex flex-col gap-5">
        <div className="flex flex-wrap items-center justify-between gap-3">
          <div className="flex min-w-0 flex-wrap items-center gap-x-3 gap-y-1">
            <span className="text-sm font-medium">{statusLine(event, now)}</span>
            {event.effective_state !== event.state && <span className="text-xs text-muted">acting as {stateLabel[event.effective_state].toLowerCase()} by its schedule</span>}
            {event.started_early && <Pill tone="text-accent">Started early</Pill>}
          </div>
          <div className="flex flex-wrap items-center gap-2">
            {movesFrom(event.state).map((m) => (
              <Button key={m.to} variant={m.tone === 'primary' ? 'primary' : m.tone === 'danger' ? 'danger' : undefined} onClick={() => (m.to === 'ended' || m.to === 'archived' ? setConfirming(m.to) : move.mutate(m.to))} disabled={move.isPending}>
                {m.label}
              </Button>
            ))}
          </div>
        </div>
        <StateStepper state={event.state} />
        <div className="flex flex-wrap items-center justify-between gap-3 border-t border-line pt-4 text-sm">
          {event.state === 'draft' || event.state === 'archived' ? <span /> : (
          <span className="flex items-center gap-3">
            <span className="text-muted">Registration</span>
            <span className={event.registration_open ? 'font-medium text-win' : 'font-medium'}>{event.registration_open ? 'Open' : (event.registration_note ?? 'Closed')}</span>
            {closedByPolicy ? (
              <Button variant="ghost" onClick={() => keepOpen.mutate()} disabled={keepOpen.isPending}>
                Reopen until I close it
              </Button>
            ) : (
              <Button variant="ghost" onClick={() => regSwitch.mutate(!event.registration_closed)} disabled={regSwitch.isPending}>
                {event.registration_closed ? 'Reopen' : 'Close now'}
              </Button>
            )}
          </span>
          )}
          {(event.state === 'draft' || event.state === 'archived') && (
            <button type="button" className="text-sm text-danger hover:underline" onClick={() => setRemoving(true)}>
              Delete event
            </button>
          )}
        </div>
        <ErrorText error={move.error ?? remove.error ?? exportBundle.error ?? keepOpen.error ?? regSwitch.error} />
      </Panel>

      {(event.state === 'draft' || event.state === 'registration_open') && <Readiness checks={checks} loading={loadingChecks} onOpen={onOpen} />}
      {(event.state === 'live' || event.state === 'paused') && <AtAGlance event={event} onOpen={onOpen} />}
      {event.kind === 'jeopardy' && (
        <div className="flex flex-wrap items-center gap-1 text-sm text-muted">
          <span>Export</span>
          <Button variant="ghost" onClick={() => exportBundle.mutate()} disabled={exportBundle.isPending}>
            <Download size={14} aria-hidden="true" /> Event bundle
          </Button>
          <Button variant="ghost" onClick={() => exportBoard.mutate()} disabled={exportBoard.isPending}>
            <Download size={14} aria-hidden="true" /> Scoreboard CSV
          </Button>
        </div>
      )}

      {confirming && (
        <ConfirmDialog
          title={confirming === 'ended' ? `End ${event.name}?` : `Archive ${event.name}?`}
          message={
            confirming === 'ended'
              ? 'Play stops for every player now and the scoreboard becomes final. You can reopen it later.'
              : 'An archived event is frozen for good: it cannot be reopened, edited or messaged, only exported or deleted.'
          }
          confirmLabel={confirming === 'ended' ? 'End event' : 'Archive'}
          danger
          pending={move.isPending}
          error={move.error}
          onConfirm={() => move.mutate(confirming)}
          onClose={() => setConfirming(null)}
        />
      )}
      {removing && (
        <ConfirmDialog
          title={`Delete ${event.name}?`}
          message="This removes the event with its challenges, submissions and registrations. It cannot be undone."
          confirmLabel="Delete"
          danger
          pending={remove.isPending}
          onConfirm={() => remove.mutate()}
          onClose={() => setRemoving(false)}
        />
      )}
    </div>
  )
}


function Settings({ event }: { event: EventInfo }) {
  const client = useQueryClient()
  const done = () => {
    void client.invalidateQueries({ queryKey: ['admin-event', event.id] })
    void client.invalidateQueries({ queryKey: ['admin-events'] })
  }
  const [f, setF] = useState(() => ({
    name: event.name,
    description: event.description,
    mode: event.mode,
    opens: toLocalInput(event.registration_opens),
    closes: toLocalInput(event.registration_closes),
    policy: event.registration_policy,
    starts: toLocalInput(event.starts_at),
    ends: toLocalInput(event.ends_at),
    min: String(event.team_min),
    max: String(event.team_max),
    invites: event.allow_invites,
    locked: event.roster_locked,
  }))
  const save = useMutation({
    mutationFn: () =>
      platform.updateEvent(event.id, {
        name: f.name.trim(),
        description: f.description,
        mode: f.mode,
        registration_opens: fromLocalInput(f.opens),
        registration_closes: f.policy === 'at_time' ? fromLocalInput(f.closes) : null,
        registration_policy: f.policy,
        starts_at: fromLocalInput(f.starts),
        ends_at: fromLocalInput(f.ends),
        team_min: Math.trunc(Number(f.min)),
        team_max: Math.trunc(Number(f.max)),
        allow_invites: f.invites,
        roster_locked: f.locked,
      }),
    onSuccess: done,
  })
  // The toggle follows the click at once and returns to what the server says when the request ends.
  const [boardLocal, setBoardLocal] = useState<boolean | null>(null)
  const board = useMutation({
    mutationFn: (v: boolean) => platform.setScoreboardPublic(event.id, v),
    onSettled: async () => {
      await client.invalidateQueries({ queryKey: ['admin-event', event.id] })
      setBoardLocal(null)
    },
  })
  const submit = (e: FormEvent) => {
    e.preventDefault()
    save.mutate()
  }
  const teams = f.mode === 'team'
  return (
    <div className="flex flex-col gap-6">
      <Panel>
        <form onSubmit={submit} className="flex flex-col gap-4">
          <h2 className="text-lg font-semibold tracking-tight">Details</h2>
          <div className="grid gap-4 sm:grid-cols-2">
            <Field label="Name">
              <Input value={f.name} onChange={(e) => setF({ ...f, name: e.target.value })} maxLength={80} />
            </Field>
            <Field label="Players">
              <Select value={f.mode} onChange={(e) => setF({ ...f, mode: e.target.value as 'solo' | 'team' })}>
                <option value="team">Teams</option>
                <option value="solo">Solo</option>
              </Select>
            </Field>
          </div>
          <Field label="Description">
            <Textarea value={f.description} onChange={(e) => setF({ ...f, description: e.target.value })} maxLength={2000} />
          </Field>
          <div className="grid gap-4 sm:grid-cols-2 lg:grid-cols-4">
            <Field label="Registration opens" info="Times use your browser's time zone. The event goes live and ends by itself at its start and end times unless it is paused.">
              <Input type="datetime-local" value={f.opens} onChange={(e) => setF({ ...f, opens: e.target.value })} />
            </Field>
            <Field label="Registration closes" hint={f.policy === 'at_time' ? undefined : 'Set by the policy below.'}>
              <Select value={f.policy} onChange={(e) => setF({ ...f, policy: e.target.value as RegistrationPolicy })}>
                <option value="at_start">When the event starts</option>
                <option value="at_time">At a chosen time</option>
                <option value="manual">When I close it</option>
              </Select>
            </Field>
            <Field label="Starts">
              <Input type="datetime-local" value={f.starts} onChange={(e) => setF({ ...f, starts: e.target.value })} />
            </Field>
            <Field label="Ends">
              <Input type="datetime-local" value={f.ends} onChange={(e) => setF({ ...f, ends: e.target.value })} />
            </Field>
          </div>
          {f.policy === 'at_time' && (
            <Field label="Closing time" info="Registration stays open after the event starts, until this moment.">
              <Input type="datetime-local" value={f.closes} onChange={(e) => setF({ ...f, closes: e.target.value })} className="max-w-xs" />
            </Field>
          )}
          {teams && (
            <div className="flex flex-wrap items-end gap-4">
              <Field label="Smallest team">
                <Input type="number" min={1} value={f.min} onChange={(e) => setF({ ...f, min: e.target.value })} className="w-24 font-mono" />
              </Field>
              <Field label="Largest team">
                <Input type="number" min={1} value={f.max} onChange={(e) => setF({ ...f, max: e.target.value })} className="w-24 font-mono" />
              </Field>
              <Toggle label="Members may invite" checked={f.invites} onChange={(v) => setF({ ...f, invites: v })} />
              <Toggle label="Rosters lock when the event starts" checked={f.locked} onChange={(v) => setF({ ...f, locked: v })} />
            </div>
          )}
          <ErrorText error={save.error} />
          <div className="flex items-center gap-3">
            <Button type="submit" variant="primary" disabled={!f.name.trim() || save.isPending}>
              Save details
            </Button>
            {save.isSuccess && <span className="text-sm text-win">Saved</span>}
          </div>
        </form>
      </Panel>

      <Panel className="flex flex-col gap-3">
        <h2 className="text-lg font-semibold tracking-tight">Public scoreboard</h2>
        <p className="text-sm text-muted">When off, only registered players and staff can see the scoreboard.</p>
        <Toggle
          label="Anyone can see the scoreboard"
          checked={boardLocal ?? event.scoreboard_public}
          onChange={(v) => {
            setBoardLocal(v)
            board.mutate(v)
          }}
        />
        <ErrorText error={board.error} />
      </Panel>

      <RulesEditor eventId={event.id} slug={event.slug} />

      {event.kind === 'tournament' && <TournamentChallengeSettings event={event} />}


    </div>
  )
}

function Infrastructure({ event }: { event: EventInfo }) {
  return (
    <div className="flex flex-col gap-6">
      <WhereInstancesRun event={event} />

      <NetworkMode event={event} />

      <MaxStarts event={event} />

      {event.kind === 'jeopardy' && <JeopardySettingsForm eventId={event.id} />}
    </div>
  )
}

/** The default start budget for this event's challenges; works the same for a tournament or a Jeopardy event. */
function MaxStarts({ event }: { event: EventInfo }) {
  const client = useQueryClient()
  const [local, setLocal] = useState('')
  const set = useMutation({
    mutationFn: (value: number) => platform.setMaxStarts(event.id, value),
    onSuccess: async () => {
      await client.invalidateQueries({ queryKey: ['admin-event', event.id] })
      setLocal('')
    },
  })
  return (
    <Panel className="flex flex-col gap-3">
      <h2 className="text-lg font-semibold tracking-tight">Instance start limit</h2>
      <Field label="Starts plus restarts allowed, by default" info="A challenge can set its own value instead, under its Delivery settings. Applies the same way for a tournament or a Jeopardy event.">
        <span className="flex gap-2">
          <Input
            type="number"
            min={1}
            max={1000}
            value={local === '' ? event.max_starts : local}
            onChange={(e) => setLocal(e.target.value)}
            className="max-w-xs font-mono"
          />
          {local !== '' && Number(local) !== event.max_starts && (
            <Button type="button" variant="primary" disabled={set.isPending} onClick={() => set.mutate(Math.trunc(Number(local)))}>
              Save
            </Button>
          )}
        </span>
      </Field>
      <ErrorText error={set.error} />
    </Panel>
  )
}

type Where = 'server' | 'one' | 'several'

/** Where this event's instances run, as one choice: this server, one lab host, or several lab hosts
 *  with a way of spreading the players. Only the part that fits the choice is shown. */
function WhereInstancesRun({ event }: { event: EventInfo }) {
  const client = useQueryClient()
  const labs = useQuery({ queryKey: ['labs'], queryFn: platform.labs })
  const vpn = useQuery({ queryKey: ['admin-vpn'], queryFn: platform.adminVpn })
  const pool = useQuery({ queryKey: ['event-lab-hosts', event.id], queryFn: () => platform.eventLabHosts(event.id) })
  const saved: Where = event.placement !== 'single' ? 'several' : event.lab_host_id === null ? 'server' : 'one'
  // What the organizer picked but has not made true yet ("several" waits for Save below).
  const [picked, setPicked] = useState<Where | null>(null)
  const [host, setHost] = useState<string | null>(null)
  const where = picked ?? saved
  const list = labs.data?.labs ?? []
  const refresh = async () => {
    await client.invalidateQueries({ queryKey: ['admin-event', event.id] })
    await client.invalidateQueries({ queryKey: ['event-lab-hosts', event.id] })
    void client.invalidateQueries({ queryKey: ['labs'] })
    setPicked(null)
    setHost(null)
  }
  // Going back from several hosts to one place first makes the event single, with its other settings kept.
  const makeSingle = async () => {
    if (event.placement === 'single' || !pool.data) return
    await platform.setEventLabHosts(event.id, {
      placement: 'single',
      lab_hosts: [],
      fill_threshold_pct: pool.data.fill_threshold_pct,
      instance_mode: pool.data.instance_mode,
      host_switching: pool.data.host_switching,
      expected_instances_per_player: pool.data.expected_instances_per_player,
      stop_on_solve: pool.data.stop_on_solve,
    })
  }
  const place = useMutation({
    mutationFn: async (value: string) => {
      const target = value === '' ? null : list.find((l) => l.id === Number(value))
      // The mode goes with the host: a lab host that only runs instances through its VPN needs
      // the event on the VPN, and a place with no gateway cannot have it.
      const hasGateway = target ? target.vpn !== null : (vpn.data?.local ?? false)
      const mode = target?.vpn?.only ? 'vpn' : event.network_mode === 'vpn' && !hasGateway ? 'published' : undefined
      await makeSingle()
      return platform.setEventLab(event.id, target ? target.id : null, mode)
    },
    onSettled: refresh,
  })
  const choose = (next: Where) => {
    setPicked(next)
    if (next === 'server') place.mutate('')
    else if (next === 'one' && event.placement !== 'single' && event.lab_host_id !== null) place.mutate(String(event.lab_host_id))
  }
  const current = host ?? (event.lab_host_id === null ? '' : String(event.lab_host_id))
  return (
    <div className="flex flex-col gap-6">
      <Panel className="flex flex-col gap-3">
        <h2 className="text-lg font-semibold tracking-tight">
          Where instances run{' '}
          <InfoTip>This server, one lab host, or several lab hosts when one machine cannot hold every instance. With the private VPN, players reach the lab host's gateway and nothing is published.</InfoTip>
        </h2>
        {list.length === 0 && (
          <p className="text-sm text-muted">
            There is no lab host yet: <Link to="/organizer/labs" className="font-medium text-accent hover:underline">add one</Link>.
          </p>
        )}
        <Select aria-label="Run on" value={where} disabled={place.isPending} className="w-72" onChange={(e) => choose(e.target.value as Where)}>
          <option value="server">This server</option>
          <option value="one" disabled={list.length === 0}>
            One lab host
          </option>
          <option value="several" disabled={list.length === 0}>
            Several lab hosts
          </option>
        </Select>
        {where === 'one' && (
          <Select
            aria-label="Lab host"
            value={current}
            disabled={place.isPending}
            className="w-72"
            onChange={(e) => {
              setHost(e.target.value)
              place.mutate(e.target.value)
            }}
          >
            {current === '' && <option value="">Choose a lab host</option>}
            {list.map((l) => (
              <option key={l.id} value={l.id} disabled={!l.enabled && event.lab_host_id !== l.id}>
                {labLabel(l)}
              </option>
            ))}
          </Select>
        )}
        {where === 'several' && saved !== 'several' && <p className="text-xs text-warning">Choose the lab hosts below and save: the single place set before stops being used.</p>}
        <ErrorText error={place.error} />
      </Panel>

      <LabPoolPanel event={event} several={where === 'several'} />
    </div>
  )
}

function NetworkMode({ event }: { event: EventInfo }) {
  const vpn = useQuery({ queryKey: ['admin-vpn'], queryFn: platform.adminVpn })
  const labs = useQuery({ queryKey: ['labs'], queryFn: platform.labs })
  const client = useQueryClient()
  const [local, setLocal] = useState<'published' | 'vpn' | null>(null)
  const set = useMutation({
    mutationFn: (mode: 'published' | 'vpn') => platform.setNetworkMode(event.id, mode),
    onSettled: async () => {
      await client.invalidateQueries({ queryKey: ['admin-event', event.id] })
      setLocal(null)
    },
  })
  const lab = event.lab_host_id === null ? null : (labs.data?.labs ?? []).find((l) => l.id === event.lab_host_id) ?? null
  // The gateway players would connect to: the lab host's own, or this server's.
  const gateway = lab ? lab.vpn : vpn.data?.enabled && vpn.data.local ? { host: vpn.data.host ?? '', port: vpn.data.port ?? 1194, only: false } : null
  // A lab host's gateway is what that host reported; this server's own VPN setting says nothing about it.
  const enabled = lab ? true : (vpn.data?.enabled ?? false)
  const hasGateway = enabled && gateway !== null && gateway.host !== '' && gateway.host !== '-'
  // Reachability is a separate state from having no gateway: say which one it is.
  const down = lab !== null && lab.enabled && (lab.last_error !== null || lab.last_ok_at === null)
  const loopback = hasGateway && /^(127\.|localhost$|::1$)/.test(gateway?.host ?? '')
  const publishedAllowed = !gateway?.only
  return (
    <Panel className="flex flex-col gap-3">
      <h2 className="text-lg font-semibold tracking-tight">
        Instance network{' '}
        <InfoTip>
          <strong>Published ports</strong>: each instance gets a port on the machine that runs it, open to anyone who can reach that machine. <strong>Private VPN</strong>: each player or team gets an isolated network and their own OpenVPN profile; nothing is published and instances cannot see each other. Stop all running instances before switching. Players download their VPN profile from the event page.
        </InfoTip>
      </h2>
      {loopback && event.network_mode === 'vpn' && (
        <p role="alert" className="rounded-control border border-danger/40 bg-danger/10 p-3 text-sm text-danger">
          Players cannot connect: the VPN address is {gateway?.host}, which only works on the machine itself. Set the VPN host ({lab ? <code className="font-mono">KYMO_LAB_VPN_HOST</code> : <code className="font-mono">KYMO_VPN_HOST</code>}) to its public address or name and restart, then have players download a new profile.
        </p>
      )}
      {event.network_mode === 'vpn' && !hasGateway && (
        <p role="alert" className="rounded-control border border-danger/40 bg-danger/10 p-3 text-sm text-danger">
          {lab ? `The lab host ${lab.name} has no VPN gateway.` : 'This server has no VPN gateway of its own.'} Players cannot reach instances until you pick a host with one.
        </p>
      )}
      {event.network_mode === 'vpn' && hasGateway && down && lab && (
        <p role="alert" className="rounded-control border border-danger/40 bg-danger/10 p-3 text-sm text-danger">
          The VPN gateway is set up at {gateway?.host}:{gateway?.port}, but the lab host {lab.name} is not answering right now{lab.last_error ? ` (${lab.last_error})` : ''}. Check that it is running; players can connect again once it is.
        </p>
      )}
      <div className="flex flex-wrap items-center gap-3">
        <Select
          aria-label="Instance network"
          value={local ?? event.network_mode}
          onChange={(e) => {
            setLocal(e.target.value as 'published' | 'vpn')
            set.mutate(e.target.value as 'published' | 'vpn')
          }}
          disabled={set.isPending}
          className="w-72"
        >
          <option value="published" disabled={!publishedAllowed && event.network_mode !== 'published'}>
            Published ports{publishedAllowed ? '' : ' (this lab host refuses them)'}
          </option>
          <option value="vpn" disabled={!hasGateway && event.network_mode !== 'vpn'}>
            Private VPN{hasGateway ? '' : lab ? ' (this lab host has no gateway)' : !enabled ? ' (not enabled on this server)' : ' (no gateway on this server)'}
          </option>
        </Select>
        {event.network_mode === 'vpn' && gateway && <span className="text-sm text-muted">Players connect to <code className="font-mono text-ink">{gateway.host}:{gateway.port}</code> (UDP)</span>}
      </div>
      <ErrorText error={set.error} />
    </Panel>
  )
}

function JeopardySettingsForm({ eventId }: { eventId: number }) {
  const q = useQuery({ queryKey: ['jeopardy-settings', eventId], queryFn: () => platform.jeopardySettings(eventId) })
  const [s, setS] = useState<JeopardySettings | null>(null)
  useEffect(() => {
    if (q.data) setS(q.data)
  }, [q.data])
  const client = useQueryClient()
  const save = useMutation({
    mutationFn: (body: JeopardySettings) => platform.saveJeopardySettings(eventId, body),
    onSuccess: () => void client.invalidateQueries({ queryKey: ['jeopardy-settings', eventId] }),
  })
  if (!s) return <Loading />
  const toggle = (id: JeopardySettings['tie_breaks'][number], on: boolean) =>
    setS({ ...s, tie_breaks: on ? [...s.tie_breaks, id] : s.tie_breaks.filter((t) => t !== id) })
  return (
    <Panel>
      <form
        className="flex flex-col gap-4"
        onSubmit={(e) => {
          e.preventDefault()
          save.mutate(s)
        }}
      >
        <h2 className="text-lg font-semibold tracking-tight">Scoring and submissions</h2>
        <fieldset className="flex flex-col gap-2">
          <legend className="mb-1 text-xs font-medium text-ink/70">Tie-breakers, in the order you tick them</legend>
          {TIE_BREAKS.map((t) => (
            <Toggle key={t.id} label={`${t.label}${s.tie_breaks.includes(t.id) ? ` (${s.tie_breaks.indexOf(t.id) + 1})` : ''}`} checked={s.tie_breaks.includes(t.id)} onChange={(v) => toggle(t.id, v)} />
          ))}
        </fieldset>
        <div className="grid gap-4 sm:grid-cols-3">
          <Field label="Flag attempts allowed">
            <Input type="number" min={1} value={s.rate_max_attempts} onChange={(e) => setS({ ...s, rate_max_attempts: Math.trunc(Number(e.target.value)) })} className="font-mono" />
          </Field>
          <Field label="Per (seconds)">
            <Input type="number" min={1} value={s.rate_window_secs} onChange={(e) => setS({ ...s, rate_window_secs: Math.trunc(Number(e.target.value)) })} className="font-mono" />
          </Field>
          <Field label="Lock out for (seconds)">
            <Input type="number" min={0} value={s.rate_lockout_secs} onChange={(e) => setS({ ...s, rate_lockout_secs: Math.trunc(Number(e.target.value)) })} className="font-mono" />
          </Field>
        </div>
        <Field label="Freeze the public scoreboard at" info="From then on the public board stays as it was until the event ends. Staff still see it live. Empty: no freeze.">
          <span className="flex gap-2">
            <Input type="datetime-local" value={toLocalInput(s.freeze_at)} onChange={(e) => setS({ ...s, freeze_at: fromLocalInput(e.target.value) })} className="max-w-xs" />
            {s.freeze_at !== null && (
              <Button variant="ghost" onClick={() => setS({ ...s, freeze_at: null })}>
                Clear
              </Button>
            )}
          </span>
        </Field>
        <div className="grid gap-4 sm:grid-cols-2">
          <Field label="When a player submits another player's flag" info="Applies to dynamic flags, which differ for every player or team.">
            <Select value={s.sharing_action} onChange={(e) => setS({ ...s, sharing_action: e.target.value as JeopardySettings['sharing_action'] })}>
              <option value="off">Do nothing</option>
              <option value="manual">Warn, then report to the organizers</option>
              <option value="disqualify">Warn, then disqualify from the event</option>
              <option value="auto_ban">Warn, then ban the account</option>
            </Select>
          </Field>
          <Field label="Warnings before the action">
            <Input type="number" min={0} max={10} value={s.sharing_warnings} disabled={s.sharing_action === 'off'} onChange={(e) => setS({ ...s, sharing_warnings: Math.trunc(Number(e.target.value)) })} className="font-mono" />
          </Field>
        </div>
        <Field label="Players can see who solved a challenge" info="Shows a Solved by tab with names and times. Staff always see it.">
          <input type="checkbox" aria-label="Players can see who solved a challenge" checked={s.show_solvers} onChange={(e) => setS({ ...s, show_solvers: e.target.checked })} className="size-4 accent-[var(--color-accent)]" />
        </Field>
        <ErrorText error={save.error} />
        <div className="flex items-center gap-3">
          <Button type="submit" variant="primary" disabled={save.isPending}>
            Save settings
          </Button>
          {save.isSuccess && <span className="text-sm text-win">Saved</span>}
        </div>
      </form>
    </Panel>
  )
}

type BulkAction = 'publish' | 'retire' | 'unpublish' | 'delete'

const bulkLabel: Record<BulkAction, { verb: string; effect: string; why: string }> = {
  publish: { verb: 'Publish', effect: 'Players see them at once.', why: 'already published' },
  retire: { verb: 'Retire', effect: 'Players no longer see them; solves are kept.', why: 'not published' },
  unpublish: { verb: 'Back to draft', effect: 'Players no longer see them and every running instance stops; solves are kept.', why: 'already a draft' },
  delete: { verb: 'Delete', effect: 'This cannot be undone.', why: 'published (retire first) or already solved' },
}

/** Which of the chosen challenges an action applies to, the same rules the single editor shows. */
function bulkPlan(action: BulkAction, chosen: AdminChallenge[], tournament: boolean) {
  const fits = (c: AdminChallenge) =>
    action === 'publish' ? c.state !== 'published' : action === 'retire' ? c.state === 'published' : action === 'unpublish' ? c.state !== 'draft' : c.state !== 'published' && (tournament || c.solves === 0)
  const run = chosen.filter(fits)
  return { run, skipped: chosen.length - run.length }
}

function Challenges({ event }: { event: EventInfo }) {
  const client = useQueryClient()
  const cats = useQuery({ queryKey: ['admin-categories', event.id], queryFn: () => platform.categories(event.id) })
  const list = useQuery({ queryKey: ['admin-challenges', event.id], queryFn: () => platform.adminChallenges(event.id) })
  const [name, setName] = useState('')
  const addCat = useMutation({
    mutationFn: () => platform.createCategory(event.id, name.trim()),
    onSuccess: () => {
      setName('')
      void client.invalidateQueries({ queryKey: ['admin-categories', event.id] })
    },
  })
  const delCat = useMutation({
    mutationFn: (id: number) => platform.deleteCategory(id),
    onSuccess: () => void client.invalidateQueries({ queryKey: ['admin-categories', event.id] }),
  })
  const [editing, setEditing] = useState<number | 'new' | null>(null)
  const categories = cats.data ?? []
  const challenges = list.data ?? []
  const current: AdminChallenge | null = typeof editing === 'number' ? (challenges.find((c) => c.id === editing) ?? null) : null
  const tournament = event.kind === 'tournament'
  const [picked, setPicked] = useState<Set<number>>(new Set())
  const [bulk, setBulk] = useState<BulkAction | null>(null)
  const [bulkResult, setBulkResult] = useState<{ done: number; failed: string[] } | null>(null)
  const chosen = challenges.filter((c) => picked.has(c.id))
  const plan = bulk ? bulkPlan(bulk, chosen, tournament) : { run: [], skipped: 0 }
  const toggle = (id: number, on: boolean) =>
    setPicked((prev) => {
      const next = new Set(prev)
      if (on) next.add(id)
      else next.delete(id)
      return next
    })
  const runBulk = useMutation({
    mutationFn: async (action: BulkAction) => {
      const todo = bulkPlan(action, chosen, tournament).run
      const failed: string[] = []
      const ok: number[] = []
      // One at a time: each change tells the players and writes the audit log in order.
      for (const c of todo) {
        try {
          if (action === 'publish') await platform.publishChallenge(c.id)
          else if (action === 'retire') await platform.retireChallenge(c.id)
          else if (action === 'unpublish') await platform.unpublishChallenge(c.id)
          else await platform.deleteChallenge(c.id)
          ok.push(c.id)
        } catch (err) {
          failed.push(`${c.title}: ${err instanceof Error ? err.message : 'failed'}`)
        }
      }
      return { ok, failed }
    },
    onSuccess: ({ ok, failed }) => {
      setPicked((prev) => new Set([...prev].filter((id) => !ok.includes(id))))
      setBulkResult({ done: ok.length, failed })
      void client.invalidateQueries({ queryKey: ['admin-challenges', event.id] })
    },
    onSettled: () => setBulk(null),
  })
  return (
    <div className="flex flex-col gap-6">
      <Panel className="flex flex-col gap-3">
        <h2 className="text-sm font-semibold">Categories</h2>
        <div className="flex flex-wrap gap-2">
          {categories.map((c) => (
            <span key={c.id} className="inline-flex items-center gap-1 rounded-full border border-line py-1 pl-3 pr-1.5 text-sm">
              {c.name}
              <button type="button" aria-label={`Delete category ${c.name}`} onClick={() => delCat.mutate(c.id)} className="rounded-full p-1 text-muted hover:text-danger">
                <X size={13} aria-hidden="true" />
              </button>
            </span>
          ))}
        </div>
        <form
          className="flex gap-2"
          onSubmit={(e) => {
            e.preventDefault()
            if (name.trim()) addCat.mutate()
          }}
        >
          <Input value={name} onChange={(e) => setName(e.target.value)} placeholder="New category" aria-label="New category" maxLength={60} />
          <Button type="submit" disabled={!name.trim() || addCat.isPending}>
            <Plus size={15} aria-hidden="true" /> Add
          </Button>
        </form>
        <ErrorText error={addCat.error ?? delCat.error} />
      </Panel>

      <div className="flex items-center justify-between">
        <h2 className="text-lg font-semibold tracking-tight">Challenges ({challenges.length})</h2>
        <Button variant="primary" onClick={() => setEditing('new')} disabled={categories.length === 0}>
          <Plus size={15} aria-hidden="true" /> New challenge
        </Button>
      </div>
      {categories.length === 0 && <p className="text-sm text-muted">Add a category first.</p>}
      {picked.size > 0 && (
        <div role="region" aria-label="Selected challenges" className="flex flex-wrap items-center gap-2 rounded-card border border-line bg-surface px-4 py-2 text-sm">
          <span className="font-medium">{picked.size} selected</span>
          <Button onClick={() => setBulk('publish')} disabled={bulkPlan('publish', chosen, tournament).run.length === 0}>
            Publish
          </Button>
          <Button onClick={() => setBulk('retire')} disabled={bulkPlan('retire', chosen, tournament).run.length === 0}>
            Retire
          </Button>
          <Button variant="danger" onClick={() => setBulk('unpublish')} disabled={bulkPlan('unpublish', chosen, tournament).run.length === 0}>
            Back to draft
          </Button>
          <Button variant="danger" onClick={() => setBulk('delete')} disabled={bulkPlan('delete', chosen, tournament).run.length === 0}>
            Delete
          </Button>
          <Button variant="ghost" onClick={() => setPicked(new Set())}>
            Clear
          </Button>
        </div>
      )}
      {bulkResult && (
        <div role="status" className="rounded-card border border-line bg-surface px-4 py-2 text-sm">
          <p>
            {bulkResult.done} done{bulkResult.failed.length > 0 ? `, ${bulkResult.failed.length} failed:` : '.'}
          </p>
          {bulkResult.failed.length > 0 && (
            <ul className="mt-1 list-disc pl-5 text-danger">
              {bulkResult.failed.map((f) => (
                <li key={f}>{f}</li>
              ))}
            </ul>
          )}
          <button type="button" onClick={() => setBulkResult(null)} className="mt-1 text-xs text-muted hover:underline">
            Dismiss
          </button>
        </div>
      )}
      {list.isPending ? (
        <Loading />
      ) : challenges.length === 0 ? (
        <Empty>No challenges yet.</Empty>
      ) : (
        <DataTable
          caption="Challenges"
          head={event.kind === 'tournament' ? ['Challenge', 'Category', 'Type', 'Points', 'State'] : ['Challenge', 'Category', 'Type', 'Points', 'Solves', 'State']}
          headFirst={
            <input
              type="checkbox"
              aria-label="Select all challenges"
              checked={challenges.length > 0 && challenges.every((c) => picked.has(c.id))}
              onChange={(e) => setPicked(e.target.checked ? new Set(challenges.map((c) => c.id)) : new Set())}
              className="size-4 accent-[var(--color-accent)]"
            />
          }
        >
          {challenges.map((c) => (
            <tr key={c.id} className="hover:bg-line/30">
              <td className={TD}>
                <div className="flex items-start gap-2">
                  <input type="checkbox" aria-label={`Select ${c.title}`} checked={picked.has(c.id)} onChange={(e) => toggle(c.id, e.target.checked)} className="mt-0.5 size-4 accent-[var(--color-accent)]" />
                  <div>
                    <button type="button" onClick={() => setEditing(c.id)} className="text-left font-medium text-accent hover:underline">
                      {c.title}
                    </button>
                    {c.requires_challenge_id !== null && <p className="text-xs text-muted">after {challenges.find((p) => p.id === c.requires_challenge_id)?.title ?? 'another challenge'}</p>}
                  </div>
                </div>
              </td>
              <td className={TD}>{categories.find((k) => k.id === c.category_id)?.name ?? ''}</td>
              <td className={`${TD} text-xs text-muted`}>{challengeType(c)}</td>
              <td className={`${TD} font-mono text-xs`}>{scoringLabel(c.scoring)}</td>
              {event.kind !== 'tournament' && <td className={`${TD} font-mono tabular-nums`}>{c.solves}</td>}
              <td className={TD}>
                <Pill tone={c.state === 'published' ? 'text-win' : 'text-muted'}>{c.state}</Pill>
              </td>
            </tr>
          ))}
        </DataTable>
      )}
      {bulk && (
        <ConfirmDialog
          title={`${bulkLabel[bulk].verb} ${plan.run.length} ${plan.run.length === 1 ? 'challenge' : 'challenges'}?`}
          message={`${bulkLabel[bulk].effect}${plan.skipped > 0 ? ` ${plan.skipped} selected ${plan.skipped === 1 ? 'is' : 'are'} skipped: ${bulkLabel[bulk].why}.` : ''}`}
          confirmLabel={bulkLabel[bulk].verb}
          danger={bulk === 'delete'}
          pending={runBulk.isPending}
          onConfirm={() => runBulk.mutate(bulk)}
          onClose={() => setBulk(null)}
        />
      )}
      {editing !== null && (editing === 'new' || current) && (
        <ChallengeEditor key={String(editing)} eventId={event.id} eventKind={event.kind} categories={categories} challenges={challenges} eventLabHostId={event.lab_host_id} challenge={current} onClose={() => setEditing(null)} />
      )}
    </div>
  )
}

function TournamentTab({ event }: { event: EventInfo }) {
  const q = useTournament(event.slug)
  const t = q.data
  const navigate = useNavigate()
  const before = useRef(t?.status)
  // Starting the tournament is the last setup step: go and look at the bracket.
  useEffect(() => {
    if (before.current === 'draft' && t && t.status !== 'draft') navigate(`/t/${t.slug}`)
    before.current = t?.status
  }, [t, navigate])
  if (!t) return <Loading />
  return (
    <div className="flex flex-col gap-6">
      <Panel className="flex flex-col gap-3">
        <div className="flex flex-wrap items-center gap-3">
          <h2 className="text-lg font-semibold tracking-tight">{t.name}</h2>
          <Pill>{formatLabel[t.format]}</Pill>
          <StatusPill status={t.status} paused={t.paused} />
          <span className="text-sm text-muted">{t.teams.length} teams</span>
        </div>
        <TournamentAdmin t={t} />
        <a href={`/t/${t.slug}`} className="text-sm font-medium text-accent hover:underline">
          Open the tournament page to enter results
        </a>
      </Panel>
      {t.status === 'draft' ? <RosterEditor key={`${t.id}-draft`} tournament={t} /> : <p className="text-sm text-muted">The roster is fixed once the tournament has started. Reset the bracket above to change it.</p>}
    </div>
  )
}

function Participants({ event }: { event: EventInfo }) {
  const client = useQueryClient()
  const key = ['participants', event.id]
  // The server sends 50 at a time and the screen shows 25, so the second fetch happens on the third page.
  const [filter, setFilter] = useState('')
  const [page, setPage] = useState(1)
  const sought = useDebounced(filter.trim())
  const serverPage = fetchPageFor(page)
  const q = useQuery({
    queryKey: [...key, sought, serverPage],
    queryFn: () => platform.participants(event.id, { q: sought, page: serverPage }),
    placeholderData: keepPreviousData,
  })
  const [search, setSearch] = useState('')
  const [removing, setRemoving] = useState<Participant | null>(null)
  const [disqualifying, setDisqualifying] = useState<Participant | null>(null)
  const mine = useMyPermissions()
  const mayDisqualify = (mine.data?.permissions ?? []).includes('disqualify')
  const over = event.state === 'ended' || event.state === 'archived'
  const found = useQuery({
    queryKey: ['candidates', event.id, search],
    queryFn: () => platform.candidates(event.id, search),
    enabled: !over && search.trim().length >= 1,
  })
  const refresh = () => {
    void client.invalidateQueries({ queryKey: key })
    void client.invalidateQueries({ queryKey: ['candidates', event.id] })
    void client.invalidateQueries({ queryKey: ['admin-event', event.id] })
  }
  const add = useMutation({
    mutationFn: (c: Candidate) => platform.addParticipant(event.id, event.mode === 'solo' ? { user_id: c.id } : { team_id: c.id }),
    onSuccess: refresh,
  })
  const remove = useMutation({
    mutationFn: (p: Participant) => platform.removeParticipant(event.id, p.id),
    onSuccess: () => {
      setRemoving(null)
      refresh()
    },
  })
  const reinstate = useMutation({
    mutationFn: (p: Participant) => platform.reinstateParticipant(event.id, p.id),
    onSuccess: () => {
      void client.invalidateQueries({ queryKey: key })
      void client.invalidateQueries({ queryKey: ['integrity', event.id] })
      void client.invalidateQueries({ queryKey: ['scoreboard', event.slug] })
    },
  })
  const roundsOn = useQuery({ queryKey: ['rounds', event.id], queryFn: () => platform.eventRounds(event.id), enabled: event.kind === 'jeopardy' })
  const lockable = event.kind === 'jeopardy' && roundsOn.data?.enabled === true
  const toggleLock = useMutation({
    mutationFn: (p: Participant) => (p.locked_at ? platform.unlockParticipant(event.id, p.id) : platform.lockParticipant(event.id, p.id)),
    onSuccess: () => {
      void client.invalidateQueries({ queryKey: key })
      void client.invalidateQueries({ queryKey: ['rounds', event.id] })
    },
  })
  if (q.isPending) return <Loading />
  const total = q.data?.total ?? 0
  const rows = viewRows(q.data?.items ?? [], q.data?.page ?? 1, page)
  const { from: rangeFrom, to: rangeTo, pages } = viewRange(total, page)
  const noun = event.mode === 'team' ? 'team' : 'player'
  return (
    <div className="flex flex-col gap-4">
      {over ? (
        <p className="text-sm text-muted">This event is over, so its participants are history and no longer change.</p>
      ) : (
        <Panel className="flex flex-col gap-3">
          <h2 className="text-sm font-semibold">
            Add a {noun}{' '}
            <InfoTip>
              Works whether registration is open or closed. {event.mode === 'team' ? 'The team keeps its own members; only its registration for this event is added, and it must meet the size rules.' : 'Only the registration is added.'}
            </InfoTip>
          </h2>
          <Input value={search} onChange={(e) => setSearch(e.target.value)} placeholder={event.mode === 'team' ? 'Search teams by name' : 'Search players by username'} aria-label={`Search ${noun}s`} />
          {search.trim() !== '' && found.data && found.data.length === 0 && <p className="text-sm text-muted">Nobody matches, or they are already registered.</p>}
          <ul className="flex flex-col gap-1.5">
            {(found.data ?? []).map((c) => (
              <li key={c.id} className="flex items-center gap-3 rounded-control border border-line px-3 py-2 text-sm">
                <span className="min-w-0 flex-1 truncate font-medium">{c.name}</span>
                <span className="text-xs text-muted">{c.detail}</span>
                <Button onClick={() => add.mutate(c)} disabled={add.isPending}>
                  Add
                </Button>
              </li>
            ))}
          </ul>
          <ErrorText error={add.error} />
        </Panel>
      )}
      <Field label={`Find in the registered ${noun}s`}>
        <Input
          type="search"
          value={filter}
          onChange={(e) => {
            setFilter(e.target.value)
            setPage(1)
          }}
          placeholder="Part of a name"
          className="w-64 max-w-full"
        />
      </Field>
      {total === 0 ? (
        <Empty>{sought !== '' ? 'Nobody registered matches.' : 'Nobody has registered yet.'}</Empty>
      ) : rows.length === 0 ? (
        <Loading />
      ) : (
        <DataTable caption="Participants" head={[event.mode === 'team' ? 'Team' : 'Player', 'Members', 'Registered', '']}>
          {rows.map((p) => (
            <tr key={p.id}>
              <td className={`${TD} font-medium`}>
                {p.name}
                {p.disqualified_at !== null && (
                  <span className="ml-2" title={p.disqualified_reason}>
                    <Pill tone="text-danger">Disqualified</Pill>
                  </span>
                )}
                {p.locked_at ? (
                  <span className="ml-2">
                    <Pill tone="text-warning">Locked</Pill>
                  </span>
                ) : null}
              </td>
              <td className={`${TD} font-mono tabular-nums`}>{p.members}</td>
              <td className={`${TD} text-muted`}>{timeAgo(p.registered_at)}</td>
              <td className={TD}>
                <div className="flex flex-wrap gap-2">
                  {lockable && p.disqualified_at === null && (
                    <Button onClick={() => toggleLock.mutate(p)} disabled={toggleLock.isPending} aria-label={`${p.locked_at ? 'Unlock' : 'Lock'} ${p.name}`}>
                      {p.locked_at ? 'Unlock' : 'Lock'}
                    </Button>
                  )}
                  {mayDisqualify &&
                    (p.disqualified_at === null ? (
                      <Button variant="danger" onClick={() => setDisqualifying(p)} aria-label={`Disqualify ${p.name}`}>
                        Disqualify
                      </Button>
                    ) : (
                      <Button onClick={() => reinstate.mutate(p)} disabled={reinstate.isPending} aria-label={`Reinstate ${p.name}`}>
                        Reinstate
                      </Button>
                    ))}
                  {!over && (
                    <Button variant="danger" onClick={() => setRemoving(p)} aria-label={`Remove ${p.name}`}>
                      Remove
                    </Button>
                  )}
                </div>
              </td>
            </tr>
          ))}
        </DataTable>
      )}
      <Pager page={Math.min(page, pages)} pages={pages} from={rangeFrom} to={rangeTo} total={total} onChange={setPage} noun={`${noun}s`} />
      <ErrorText error={reinstate.error} />
      {disqualifying && (
        <DisqualifyDialog
          eventId={event.id}
          team={event.mode === 'team'}
          participant={disqualifying}
          onDone={() => {
            setDisqualifying(null)
            void client.invalidateQueries({ queryKey: key })
            void client.invalidateQueries({ queryKey: ['integrity', event.id] })
            void client.invalidateQueries({ queryKey: ['scoreboard', event.slug] })
          }}
          onClose={() => setDisqualifying(null)}
        />
      )}
      {removing && (
        <ConfirmDialog
          title={`Remove ${removing.name}?`}
          message={`${removing.name} leaves the standings and gets no new challenges, matches or instances, and any running instance is stopped. Their submissions, solves and past results stay on record, and the removal is written to the audit log.`}
          confirmLabel="Remove"
          danger
          pending={remove.isPending}
          onConfirm={() => remove.mutate(removing)}
          onClose={() => setRemoving(null)}
        />
      )}
      <ErrorText error={remove.error} />
    </div>
  )
}

/** A submitted value. A correct flag is the answer itself, so it stays hidden until asked for. */
function SubmittedValue({ eventId, line }: { eventId: number; line: SubmissionLine }) {
  const reveal = useMutation({ mutationFn: () => platform.revealSubmission(eventId, line.id) })
  if (!line.hidden) return <>{line.value}</>
  if (reveal.data) {
    return (
      <span className="flex flex-col items-start gap-1">
        <span>{reveal.data.value}</span>
        <button type="button" onClick={() => reveal.reset()} className="font-sans text-xs font-medium text-accent hover:underline">
          Hide
        </button>
      </span>
    )
  }
  return (
    <span className="flex flex-col items-start gap-1">
      <span className="text-muted" aria-label="Correct flag, hidden">
        ••••••••
      </span>
      <button type="button" onClick={() => reveal.mutate()} disabled={reveal.isPending} className="font-sans text-xs font-medium text-accent hover:underline" title="Shows the correct flag and records that you looked">
        Reveal
      </button>
      <ErrorText error={reveal.error} />
    </span>
  )
}

function Submissions({ event }: { event: EventInfo }) {
  const [page, setPage] = useState(1)
  const [verdict, setVerdict] = useState('')
  const [ip, setIp] = useState('')
  const q = useQuery({
    queryKey: ['submissions', event.id, page, verdict, ip],
    queryFn: () => platform.submissions(event.id, { page, verdict: verdict || undefined, ip: ip.trim() || undefined }),
  })
  const pages = q.data ? Math.max(1, Math.ceil(q.data.total / q.data.per_page)) : 1
  const from = q.data && q.data.total > 0 ? (page - 1) * q.data.per_page + 1 : 0
  const to = q.data ? Math.min(q.data.total, page * q.data.per_page) : 0
  const tone = (v: SubmissionLine['verdict']) => (v === 'correct' ? 'text-win' : v === 'incorrect' ? 'text-danger' : 'text-muted')
  return (
    <div className="flex flex-col gap-4">
      <div className="flex flex-wrap items-end gap-3">
        <Field label="Result">
          <Select
            value={verdict}
            onChange={(e) => {
              setVerdict(e.target.value)
              setPage(1)
            }}
          >
            <option value="">All</option>
            <option value="correct">Correct</option>
            <option value="incorrect">Incorrect</option>
            <option value="bad_format">Wrong format</option>
          </Select>
        </Field>
        <Field label="Address">
          <Input
            value={ip}
            onChange={(e) => {
              setIp(e.target.value)
              setPage(1)
            }}
            placeholder="10.0.0.5"
            className="font-mono"
          />
        </Field>
      </div>
      {q.isPending ? (
        <Loading />
      ) : q.data && q.data.items.length > 0 ? (
        <>
          <DataTable caption="Flag submissions" head={['When', 'Challenge', 'Player', 'Address', 'Submitted', 'Result']}>
            {q.data.items.map((s) => (
              <tr key={s.id}>
                <td className={`${TD} whitespace-nowrap text-muted`} title={new Date(s.at * 1000).toLocaleString()}>
                  {timeAgo(s.at)}
                </td>
                <td className={TD}>{s.challenge_title}</td>
                <td className={TD}>{s.username ?? `#${s.user_id}`}</td>
                <td className={`${TD} font-mono text-xs`}>{s.ip}</td>
                <td className={`${TD} max-w-56 break-all font-mono text-xs`}>
                  <SubmittedValue eventId={event.id} line={s} />
                </td>
                <td className={`${TD} ${tone(s.verdict)}`}>{verdictText[s.verdict]}</td>
              </tr>
            ))}
          </DataTable>
          <Pager page={page} pages={pages} from={from} to={to} total={q.data.total} onChange={setPage} noun="submissions" />
        </>
      ) : (
        <Empty>No submissions match.</Empty>
      )}
      <ErrorText error={q.error} />
    </div>
  )
}

/** The states an instance can read as, for the filter. */
const STATES = ['starting', 'running', 'expired', 'stopped', 'failed']

function Instances({ event }: { event: EventInfo }) {
  const client = useQueryClient()
  const [search, setSearch] = useState('')
  const [liveOnly, setLiveOnly] = useState(false)
  const [fromText, setFromText] = useState('')
  const [toText, setToText] = useState('')
  const [stateFilter, setStateFilter] = useState('')
  const [page, setPage] = useState(1)
  const [details, setDetails] = useState<number | null>(null)
  const [picked, setPicked] = useState<Set<number>>(new Set())
  const [confirm, setConfirm] = useState<'picked' | 'all' | null>(null)
  const [outcome, setOutcome] = useState<string | null>(null)
  // The text, the period and "live only" are answered by the server, so a long event is not cut at the newest rows.
  const from = fromLocalInput(fromText)
  const to = fromLocalInput(toText)
  // The text is sent once the typing stops. The server sends 50 runs at a time and the screen shows 25, so a new fetch
  // happens when the reader reaches the third page.
  const sought = useDebounced(search.trim())
  const serverPage = fetchPageFor(page)
  const q = useQuery({
    queryKey: ['admin-instances', event.id, sought, liveOnly, from, to, stateFilter, serverPage],
    queryFn: () => platform.adminInstances(event.id, { live: liveOnly, from, to, q: sought, state: stateFilter, page: serverPage }),
    refetchInterval: 15_000,
    placeholderData: keepPreviousData,
  })
  const stop = useMutation({
    mutationFn: (id: number) => platform.stopAdminInstance(id),
    onSuccess: () => void client.invalidateQueries({ queryKey: ['admin-instances', event.id] }),
  })
  const stopMany = useMutation({
    mutationFn: (body: { ids?: number[]; all_live?: boolean }) => platform.stopAdminInstances(event.id, { ...body, from, to, q: search.trim() || undefined }),
    onSuccess: (r) => {
      const parts = [`Stopped ${r.stopped}.`]
      if (r.left_to_host > 0) parts.push(`${r.left_to_host} could not be reached on the lab host: they are ended here and the host removes them when it answers (or press Reconcile on the lab host).`)
      if (r.skipped > 0) parts.push(`${r.skipped} skipped (already over or not in this event).`)
      if (r.failed.length > 0) parts.push(`${r.failed.length} failed: ${r.failed.map((f) => `#${f.id}`).join(', ')}.`)
      setOutcome(parts.join(' '))
      setPicked(new Set())
      setConfirm(null)
      void client.invalidateQueries({ queryKey: ['admin-instances', event.id] })
    },
  })
  if (q.isPending) return <Loading />
  if (q.error) return <ErrorText error={q.error} />
  const total = q.data?.total ?? 0
  const filtered = search.trim() !== '' || liveOnly || from !== null || to !== null || stateFilter !== ''
  const { from: rangeFrom, to: rangeTo, pages } = viewRange(total, page)
  const rows = viewRows(q.data?.instances ?? [], q.data?.page ?? 1, page)
  const liveTotal = q.data?.live_total ?? 0
  const livePage = rows.filter((r) => r.live)
  const allOnPagePicked = livePage.length > 0 && livePage.every((r) => picked.has(r.id))
  const toggle = (id: number) =>
    setPicked((prev) => {
      const next = new Set(prev)
      if (next.has(id)) next.delete(id)
      else next.add(id)
      return next
    })
  const togglePage = () =>
    setPicked((prev) => {
      const next = new Set(prev)
      for (const r of livePage) {
        if (allOnPagePicked) next.delete(r.id)
        else next.add(r.id)
      }
      return next
    })
  const change = (apply: () => void) => {
    apply()
    setPage(1)
    setPicked(new Set())
    setOutcome(null)
  }
  const when = (unix: number) => new Date(unix * 1000).toLocaleString()
  return (
    <div className="flex flex-col gap-3">
      <div className="flex flex-wrap items-end gap-3">
        <Field label="Search">
          <Input type="search" value={search} onChange={(e) => change(() => setSearch(e.target.value))} placeholder="Challenge, player, team or #run" className="w-64 max-w-full" />
        </Field>
        <Field label="Running from">
          <Input type="datetime-local" value={fromText} onChange={(e) => change(() => setFromText(e.target.value))} />
        </Field>
        <Field label="Running until">
          <Input type="datetime-local" value={toText} onChange={(e) => change(() => setToText(e.target.value))} />
        </Field>
        <Field label="State">
          <Select value={stateFilter} onChange={(e) => change(() => setStateFilter(e.target.value))}>
            <option value="">All states</option>
            {STATES.map((s) => (
              <option key={s} value={s}>
                {s}
              </option>
            ))}
          </Select>
        </Field>
        <label className="flex h-10 items-center gap-2 text-sm">
          <input type="checkbox" checked={liveOnly} onChange={(e) => change(() => setLiveOnly(e.target.checked))} />
          Active only
          <InfoTip>Only runs the platform still counts as active (starting or running). A run past its time that the lab host could not be asked to stop is still active here until it is ended.</InfoTip>
        </label>
        {filtered && (
          <Button variant="ghost" onClick={() => change(() => { setSearch(''); setFromText(''); setToText(''); setLiveOnly(false); setStateFilter('') })}>
            Clear filters
          </Button>
        )}
      </div>
      <p className="text-sm text-muted">
        {total} {total === 1 ? 'run' : 'runs'}, {liveTotal} active. A period finds runs that were going at some point between the two times.
      </p>
      <div className="flex flex-wrap items-center gap-2">
        <Button variant="danger" disabled={picked.size === 0 || stopMany.isPending} onClick={() => setConfirm('picked')}>
          Stop selected ({picked.size})
        </Button>
        <Button variant="danger" disabled={liveTotal === 0 || stopMany.isPending} onClick={() => setConfirm('all')}>
          Stop all active ({liveTotal})
        </Button>
        {picked.size > 0 && (
          <Button variant="ghost" onClick={() => setPicked(new Set())}>
            Clear selection
          </Button>
        )}
      </div>
      {outcome && (
        <p role="status" className="rounded-control border border-line px-3 py-2 text-sm">
          {outcome}
        </p>
      )}
      {total === 0 && <Empty>{filtered ? 'No instances match these filters.' : 'No instances have been started.'}</Empty>}
      {total > 0 && rows.length === 0 && <Loading />}
      {rows.length > 0 && (
        <DataTable caption="Instances" head={['', 'Run', 'Challenge', 'Owner', 'State', 'Verify', 'Port', 'Started', 'Expires', '']}>
          {rows.map((r) => (
            <tr key={r.id}>
              <td className={TD}>
                {r.live ? (
                  <input type="checkbox" checked={picked.has(r.id)} onChange={() => toggle(r.id)} aria-label={`Select run ${r.id}`} />
                ) : null}
              </td>
              <td className={`${TD} font-mono`}>#{r.id}</td>
              <td className={TD}>{r.challenge_title ?? `#${r.challenge_id}`}</td>
              <td className={TD} title={`user id ${r.user_id}`}>
                <span className="font-medium">{r.participant.team ? `Team ${r.participant.team}` : (r.username ?? `user #${r.user_id}`)}</span>
                {r.participant.team && r.username && <span className="block text-xs text-muted">started by {r.username}</span>}
              </td>
              <td className={TD}>
                {r.state}
                {r.live && r.state === 'expired' && <span className="block text-xs text-muted" title="Past its time but not ended yet: the lab host may not have been reached">still active</span>}
              </td>
              <td className={TD}>
                {r.verify && (
                  <span title={r.verify.green_at ? `All checks green at ${new Date(r.verify.green_at * 1000).toLocaleString()}` : 'Not all checks were green yet'}>
                    <span className={`font-medium ${r.verify.passed === r.verify.total ? 'text-win' : ''}`}>
                      {r.verify.passed}/{r.verify.total}
                    </span>
                    <span className="block text-xs text-muted">{r.verify.runs} {r.verify.runs === 1 ? 'press' : 'presses'}</span>
                  </span>
                )}
              </td>
              <td className={`${TD} font-mono`}>{r.host_port ?? ''}</td>
              <td className={`${TD} text-muted`} title={when(r.started_at)}>{timeAgo(r.started_at)}</td>
              <td className={`${TD} text-muted`} title={when(r.expires_at)}>{new Date(r.expires_at * 1000).toLocaleTimeString()}</td>
              <td className={`${TD} flex flex-wrap gap-2`}>
                <Button onClick={() => setDetails(r.id)}>Details</Button>
                {r.live && (
                  <Button variant="danger" onClick={() => stop.mutate(r.id)} disabled={stop.isPending}>
                    Stop
                  </Button>
                )}
              </td>
            </tr>
          ))}
        </DataTable>
      )}
      {livePage.length > 0 && (
        <div>
          <Button variant="ghost" onClick={togglePage}>
            {allOnPagePicked ? 'Unselect this page' : `Select the ${livePage.length} active on this page`}
          </Button>
        </div>
      )}
      <Pager page={Math.min(page, pages)} pages={pages} from={rangeFrom} to={rangeTo} total={total} onChange={setPage} noun="instances" />
      <ErrorText error={stop.error} />
      {details !== null && <InstanceDetails run={details} onClose={() => setDetails(null)} />}
      {confirm !== null && (
        <ConfirmDialog
          title={confirm === 'all' ? 'Stop all active instances?' : 'Stop the selected instances?'}
          message={
            confirm === 'all'
              ? `${liveTotal} active ${liveTotal === 1 ? 'instance' : 'instances'}${filtered ? ' matching the current filters' : ' of this event'} will be stopped. Players lose their machines and can start new ones if they have starts left.`
              : `${picked.size} ${picked.size === 1 ? 'instance' : 'instances'} will be stopped. Players lose their machines and can start new ones if they have starts left.`
          }
          confirmLabel="Stop"
          danger
          pending={stopMany.isPending}
          error={stopMany.error}
          onConfirm={() => stopMany.mutate(confirm === 'all' ? { all_live: true } : { ids: [...picked] })}
          onClose={() => setConfirm(null)}
        />
      )}
    </div>
  )
}

function Body() {
  const { id = '' } = useParams()
  const eventId = Number(id)
  const [params, setParams] = useSearchParams()
  const q = useQuery({
    queryKey: ['admin-event', eventId],
    queryFn: async () => (await platform.adminEvents()).find((e) => e.id === eventId) ?? null,
    refetchInterval: 20_000,
  })
  usePageTitle(q.data?.name)
  if (q.isPending) return <Loading />
  const event = q.data
  if (!event) return <Empty>That event does not exist.</Empty>
  const jeopardy = event.kind === 'jeopardy'
  const tabs: TabItem<View>[] = [
    { id: 'overview', label: 'Overview' },
    { id: 'settings', label: 'Settings' },
    ...(jeopardy ? [] : [{ id: 'tournament' as const, label: 'Tournament' }]),
    { id: 'challenges', label: 'Challenges' },
    ...(jeopardy ? [{ id: 'rounds' as const, label: 'Rounds' }] : []),
    { id: 'participants', label: 'Participants' },
    ...(jeopardy ? [{ id: 'submissions' as const, label: 'Submissions' }, { id: 'integrity' as const, label: 'Integrity' }] : []),
    { id: 'infrastructure', label: 'Infrastructure' },
    { id: 'instances', label: 'Instances' },
  ]
  const requested = params.get('view') as View | null
  const view: View = tabs.some((t) => t.id === requested) ? (requested as View) : 'overview'
  return (
    <div className="flex flex-col gap-6">
      <div className="flex flex-wrap items-center gap-3">
        <PageTitle>{event.name}</PageTitle>
        <StatePill state={event.effective_state} />
        <Pill>{jeopardy ? 'Jeopardy' : 'Tournament'}</Pill>
        <Pill>{event.mode === 'team' ? 'Teams' : 'Solo'}</Pill>
        <a href={jeopardy ? `/e/${event.slug}` : `/t/${event.slug}`} className="ml-auto inline-flex items-center gap-1.5 rounded-control border border-line px-3 py-1.5 text-sm text-muted transition-colors hover:border-field-line hover:text-ink">
          Public page <ExternalLink size={14} aria-hidden="true" />
        </a>
      </div>
      <Tabs<View> items={tabs} value={view} label="Event admin" onChange={(v) => setParams({ view: v }, { replace: true })}>
        {view === 'overview' && <Overview event={event} onOpen={(v) => setParams({ view: v }, { replace: true })} />}
        {view === 'settings' && <Settings event={event} />}
        {view === 'tournament' && <TournamentTab event={event} />}
        {view === 'challenges' && <Challenges event={event} />}
        {view === 'rounds' && <RoundsTab event={event} />}
        {view === 'participants' && <Participants event={event} />}
        {view === 'submissions' && <Submissions event={event} />}
        {view === 'integrity' && <IntegrityTab event={event} />}
        {view === 'infrastructure' && <Infrastructure event={event} />}
        {view === 'instances' && <Instances event={event} />}
      </Tabs>
    </div>
  )
}

export function AdminEvent() {
  return (
    <div className="flex flex-col gap-6">
      <BackLink to="/organizer/events">Manage events</BackLink>
      <Gate need="admin">
        <Body />
      </Gate>
    </div>
  )
}
