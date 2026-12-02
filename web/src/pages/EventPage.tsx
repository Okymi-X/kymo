import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { CalendarClock } from 'lucide-react'
import { Link, Navigate, useParams, useSearchParams } from 'react-router'
import { useIsAdmin, useSignedIn, useWho } from '../api/client'
import { platform } from '../api/platform'
import { useEvent, useMyTeam } from '../api/platformHooks'
import { eventStarted, isNoDeadline, registrationStatus } from '../lib/platform'
import type { EventInfo } from '../api/platformTypes'
import { ChallengeBoard } from '../components/platform/ChallengeBoard'
import { Empty, Loading, Panel, Pill, StatePill } from '../components/platform/bits'
import { MyProgress } from '../components/platform/MyProgress'
import { RulesButton } from '../components/platform/RulesButton'
import { MyInstances } from '../components/platform/MyInstances'
import { VpnPanel } from '../components/platform/VpnPanel'
import { VpnServers } from '../components/platform/VpnServers'
import { Scoreboard } from '../components/platform/Scoreboard'
import { EventCountdown } from '../components/platform/EventCountdown'
import { RoundsPanel } from '../components/platform/RoundsPanel'
import { Tabs, type TabItem } from '../components/Tabs'
import { BackLink } from '../components/BackLink'
import { Button, ErrorText, PageTitle } from '../components/ui'
import { usePageTitle } from '../lib/usePageTitle'
import { NotFound } from './NotFound'

type View = 'challenges' | 'scoreboard' | 'progress'

const fmt = (t: number) => new Date(t * 1000).toLocaleString([], { dateStyle: 'medium', timeStyle: 'short' })

function Schedule({ e }: { e: EventInfo }) {
  const rows: [string, number | null][] = [
    ['Registration opens', e.registration_opens],
    ['Registration closes', e.registration_closes],
    // An event opened ahead of its schedule says so, instead of "Starts" a date that has not come.
    [e.started_early ? 'Planned start (opened early)' : 'Starts', e.starts_at],
    ['Ends', e.ends_at],
  ]
  const shown = rows.filter((r): r is [string, number] => r[1] !== null)
  if (shown.length === 0) return null
  return (
    <dl className="flex flex-wrap gap-x-6 gap-y-1 text-sm text-muted">
      {shown.map(([label, t]) => (
        <div key={label} className="flex items-center gap-1.5">
          <CalendarClock size={14} aria-hidden="true" />
          <dt>{label}</dt>
          <dd className="text-ink">{isNoDeadline(t) ? 'No deadline' : fmt(t)}</dd>
        </div>
      ))}
    </dl>
  )
}

/** Register or withdraw. Also on a tournament's page before it starts, where registering puts the
 *  player on the list the organizer fills the bracket from. */
export function Registration({ event }: { event: EventInfo }) {
  const who = useWho()
  const admin = useIsAdmin()
  const signedIn = useSignedIn()
  const team = useMyTeam(event.mode === 'team').data
  const client = useQueryClient()
  const done = () => void client.invalidateQueries({ queryKey: ['event', event.slug] })
  const join = useMutation({ mutationFn: () => platform.register_for(event.slug), onSuccess: done })
  const leave = useMutation({ mutationFn: () => platform.unregister(event.slug), onSuccess: done })
  const next = `/e/${event.slug}`
  const status = registrationStatus(event, Math.floor(Date.now() / 1000))
  // Only a visitor needs to know whether they could create an account.
  const signUpInfo = useQuery({ queryKey: ['sign-ups-open'], queryFn: platform.signUpsOpen, enabled: !who }).data
  const signUps = signUpInfo?.open

  if (!who && signedIn) {
    return (
      <Panel className="flex flex-col gap-1">
        <p className="font-medium">You are signed in as an organizer.</p>
        <p className="text-sm text-muted">Organizer sessions manage events and cannot register as players. To take part, sign in with a player account.</p>
      </Panel>
    )
  }
  if (!who) {
    return (
      <Panel className="flex flex-wrap items-center justify-between gap-3">
        <div className="flex flex-col gap-1">
          <p className="font-medium">{status.open ? 'Sign in to register for this event.' : 'Registration is not open for this event.'}</p>
          <p className="text-sm text-muted">
            {!status.open
              ? status.reason
              : signUps === false
                ? `New accounts are made by the organizers. ${signUpInfo?.contact ? `To get one: ${signUpInfo.contact}` : 'If you do not have one yet, ask an organizer.'}`
                : 'No account yet? Create one first, then come back to register.'}
          </p>
        </div>
        <span className="flex gap-2">
          <Link to={`/signin?next=${encodeURIComponent(next)}`} className="inline-flex h-10 items-center rounded-control bg-accent px-3.5 font-medium text-bg hover:opacity-90">
            Sign in
          </Link>
          {status.open && signUps !== false && (
            <Link to={`/signin?mode=register&next=${encodeURIComponent(next)}`} className="inline-flex h-10 items-center rounded-control border border-line px-3.5 font-medium hover:bg-line/40">
              Create account
            </Link>
          )}
        </span>
      </Panel>
    )
  }
  if (event.registered && event.disqualified) {
    return (
      <Panel className="border-danger/50">
        <p className="font-medium text-danger">You were disqualified from this event.</p>
        <p className="text-sm text-muted">You are off the scoreboard and cannot play it any more. Ask an organizer if you think this is a mistake.</p>
      </Panel>
    )
  }
  if (event.registered) {
    // Withdrawing is for before the event starts; after that the panel is not shown.
    if (eventStarted(event.effective_state)) return null
    return (
      <Panel className="flex flex-wrap items-center justify-between gap-3">
        <div className="flex flex-col gap-1">
          <p>
            <span role="status" className="font-medium text-win">You are registered</span>
            {event.mode === 'team' && team ? ` as team ${team.name}.` : '.'}
          </p>
          {event.mode === 'team' && event.roster_locked && (
            <p className="text-sm text-muted">
              {event.effective_state === 'live' || event.effective_state === 'paused' ? 'The event has started, so the roster is locked: members cannot join or leave.' : 'The roster locks when the event starts. Add or remove members now if you need to.'}
            </p>
          )}
        </div>
        <Button onClick={() => leave.mutate()} disabled={leave.isPending}>
          Withdraw
        </Button>
        <ErrorText error={leave.error} />
      </Panel>
    )
  }
  if (!status.open) {
    return (
      <Panel>
        <p className="font-medium">{event.registration_policy === 'manual' ? 'Organizers register players for this event.' : 'Registration is not open for this event.'}</p>
        <p className="text-sm text-muted">
          {event.registration_policy === 'manual' ? 'Ask an organizer to add you. Once they do, the challenges appear here.' : status.reason}
        </p>
      </Panel>
    )
  }
  if (event.mode === 'team' && !team) {
    return (
      <Panel className="flex flex-wrap items-center justify-between gap-3">
        <p className="text-muted">This is a team event. Create or join a team first.</p>
        <Link to="/team" className="inline-flex h-10 items-center rounded-control bg-accent px-3.5 font-medium text-bg hover:opacity-90">
          Go to my team
        </Link>
      </Panel>
    )
  }
  return (
    <Panel className="flex flex-wrap items-center justify-between gap-3">
      <p className="text-muted">
        {event.mode === 'team' && team
          ? `Register your team ${team.name} for this event.`
          : event.kind === 'tournament'
            ? 'Register to be placed in the bracket when the tournament starts.'
            : 'Register to see the challenges and score points.'}
        {event.mode === 'team' && event.roster_locked && ' Team rosters lock when the event starts, so finish adding members first.'}
        {admin && ' (Admins can also preview from the admin page.)'}
      </p>
      <Button variant="primary" onClick={() => join.mutate()} disabled={join.isPending}>
        Register
      </Button>
      <ErrorText error={join.error} />
    </Panel>
  )
}

export function EventPage() {
  const { slug = '' } = useParams()
  const q = useEvent(slug)
  const who = useWho()
  const [params, setParams] = useSearchParams()
  usePageTitle(q.data?.name)
  // In an event spread over several lab hosts, the player's own host decides their VPN profile.
  const pooledAndIn = q.data !== undefined && q.data.placement !== 'single' && q.data.registered === true
  const lab = useQuery({ queryKey: ['player-vpns', slug], queryFn: () => platform.playerVpns(slug), enabled: pooledAndIn, refetchInterval: 30_000 })
  if (q.isPending) return <Loading />
  if (q.error || !q.data) return <NotFound />
  const event = q.data
  if (event.kind === 'tournament') return <Navigate to={`/t/${event.slug}`} replace />
  const pooled = event.placement !== 'single'
  const labHost = pooled ? (lab.data?.pooled ? lab.data.current : null) : event.lab_host_id

  const tabs: TabItem<View>[] = [
    { id: 'challenges', label: 'Challenges' },
    { id: 'scoreboard', label: 'Scoreboard' },
    ...(event.registered ? [{ id: 'progress' as const, label: 'My progress' }] : []),
  ]
  const requested = params.get('view') as View | null
  const view: View = tabs.some((t) => t.id === requested) ? (requested as View) : 'challenges'
  const live = event.effective_state

  return (
    <div className="flex flex-col gap-6">
      <BackLink to="/events">Events</BackLink>
      <div className="flex flex-col gap-3">
        <div className="flex flex-wrap items-center gap-3">
          <PageTitle>{event.name}</PageTitle>
          <StatePill state={live} registrationClosed={!event.registration_open} />
          <Pill>{event.mode === 'team' ? 'Teams' : 'Solo'}</Pill>
          <RulesButton slug={event.slug} />
        </div>
        <EventCountdown event={event} />
        {event.description && <p className="max-w-2xl whitespace-pre-wrap text-muted">{event.description}</p>}
        <Schedule e={event} />
      </div>
      <RoundsPanel event={event} />
      {live !== 'archived' && <Registration event={event} />}
      {event.network_mode === 'vpn' && event.registered && <VpnPanel labHost={labHost} event={event.slug} lab={pooled ? lab : undefined} />}
      {/* Without the private network there is no panel to hold the choice of VPN: it stands alone. */}
      {event.network_mode !== 'vpn' && pooled && event.registered && (
        <Panel className="flex flex-col gap-3">
          <h2 className="text-lg font-semibold tracking-tight">Your VPN</h2>
          <VpnServers slug={event.slug} lab={lab} />
        </Panel>
      )}
      {event.registered && <MyInstances slug={event.slug} />}
      <Tabs<View> items={tabs} value={view} label="Event" onChange={(v) => setParams({ view: v }, { replace: true })}>
        {view === 'challenges' &&
          (event.registered ? (
            live === 'draft' || live === 'registration_open' ? (
              <Empty>The challenges open when the event starts.</Empty>
            ) : (
              <ChallengeBoard slug={event.slug} vpn={event.network_mode === 'vpn'} labHost={labHost} />
            )
          ) : !who ? (
            <Empty>Sign in and register to see the challenges.</Empty>
          ) : registrationStatus(event, Math.floor(Date.now() / 1000)).open ? (
            <Empty>Register for this event to see the challenges.</Empty>
          ) : (
            <Empty>The challenges are only shown to registered players, and registration is closed.</Empty>
          ))}
        {view === 'scoreboard' && <Scoreboard slug={event.slug} />}
        {view === 'progress' && <MyProgress event={event} />}
      </Tabs>
    </div>
  )
}
