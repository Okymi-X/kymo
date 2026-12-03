import { InfoTip } from '../../components/InfoTip'
import { useMutation, useQueryClient } from '@tanstack/react-query'
import { useState } from 'react'
import { platform } from '../../api/platform'
import type { EventInfo } from '../../api/platformTypes'
import { useTournament } from '../../api/hooks'
import type { ChallengeAssignment, ChallengeSettings } from '../../api/types'
import { ConfirmDialog } from '../../components/ConfirmDialog'
import { Panel } from '../../components/platform/bits'
import { Button, ErrorText, Field, Input, Select } from '../../components/ui'
import { formatDuration } from '../../lib/duration'
import type { Stage } from '../../api/types'

const MODES: { value: ChallengeAssignment; label: string; help: string }[] = [
  { value: 'none', label: 'No challenges', help: 'Scores are typed in by an organizer or a referee, as in any tournament.' },
  { value: 'manual', label: 'Organizer picks', help: 'You choose the challenges of every match from the match dialog.' },
  { value: 'per_match', label: 'Random per match', help: 'Kymo draws different challenges for each match, avoiding ones a team already played.' },
  { value: 'per_round', label: 'Random per round', help: 'Kymo draws once per round; every match of that round gets the same challenges.' },
]

/** Round lengths offered first; anything else is typed in minutes. */
const LENGTHS = [15, 30, 45, 60, 90, 120, 180]

const STAGE_NAME: Record<Stage, string> = {
  winners: '',
  losers: 'Lower bracket, ',
  grand_final: 'Grand final, ',
  grand_reset: 'Grand final reset, ',
  third_place: 'Third place, ',
  league: '',
}

/** Starting rounds by hand: one row per round of the bracket, with its state and a start button. */
function Rounds({ t }: { t: NonNullable<ReturnType<typeof useTournament>['data']> }) {
  const client = useQueryClient()
  const [confirm, setConfirm] = useState<{ stage: Stage; round: number } | null>(null)
  const start = useMutation({
    mutationFn: (r: { stage: Stage; round: number }) => platform.startRound(t.id, r.stage, r.round),
    onSuccess: (next) => {
      client.setQueryData(['tournament', t.slug], next)
      setConfirm(null)
    },
  })
  const matches = t.bracket?.matches ?? []
  const rounds: { stage: Stage; round: number; ready: number; played: number; total: number }[] = []
  for (const m of matches) {
    let r = rounds.find((x) => x.stage === m.stage && x.round === m.round)
    if (!r) {
      r = { stage: m.stage, round: m.round, ready: 0, played: 0, total: 0 }
      rounds.push(r)
    }
    r.total += 1
    const both = m.slots.every((slot) => slot.kind === 'team')
    if (m.score !== null || m.forfeit) r.played += 1
    else if (both) r.ready += 1
  }
  const limit = t.challenges.time_limit ?? 0
  const when = (at: number) => new Date(at * 1000).toLocaleTimeString([], { hour: '2-digit', minute: '2-digit' })
  if (rounds.length === 0) return <p className="text-sm text-muted">Start the tournament to see its rounds here.</p>
  return (
    <ul className="flex flex-col gap-2" aria-label="Rounds">
      {rounds.map((r) => {
        const started = t.round_starts?.find((x) => x.stage === r.stage && x.round === r.round)
        const label = `${STAGE_NAME[r.stage]}Round ${r.round}`
        return (
          <li key={`${r.stage}-${r.round}`} className="flex flex-wrap items-center justify-between gap-3 rounded-control border border-line px-3 py-2 text-sm">
            <span className="flex flex-col">
              <span className="font-medium">{label}</span>
              <span className="text-muted">
                {started
                  ? `Started at ${when(started.started_at)}, ends at ${when(started.started_at + limit)}. ${r.played} of ${r.total} played.`
                  : r.ready > 0
                    ? `${r.ready} ${r.ready === 1 ? 'match is' : 'matches are'} ready and waiting for you.`
                    : r.played === r.total
                      ? 'Played.'
                      : 'Waiting for the previous round.'}
              </span>
            </span>
            {!started && r.ready > 0 && (
              <Button variant="primary" onClick={() => setConfirm({ stage: r.stage, round: r.round })}>
                Start {label.toLowerCase()}
              </Button>
            )}
          </li>
        )
      })}
      {confirm && (
        <ConfirmDialog
          title={`Start ${STAGE_NAME[confirm.stage]}round ${confirm.round}?`}
          message={`Every ready match of this round opens now, and its players have ${formatDuration(limit)} from this moment. This cannot be undone.`}
          confirmLabel="Start the round"
          pending={start.isPending}
          error={start.error}
          onConfirm={() => start.mutate(confirm)}
          onClose={() => setConfirm(null)}
        />
      )}
      <ErrorText error={start.error} />
    </ul>
  )
}

/** How this tournament decides its matches, and who plays for each team. */
export function TournamentChallengeSettings({ event }: { event: EventInfo }) {
  const client = useQueryClient()
  const q = useTournament(event.slug)
  const t = q.data
  const [draft, setDraft] = useState<(ChallengeSettings & { minutes: string }) | null>(null)
  const [filling, setFilling] = useState(false)
  const [custom, setCustom] = useState(false)
  const save = useMutation({
    mutationFn: (s: ChallengeSettings) => platform.saveChallengeSettings(t!.id, s),
    onSuccess: (next) => {
      client.setQueryData(['tournament', event.slug], next)
      setDraft(null)
    },
  })
  const fill = useMutation({
    mutationFn: () => platform.fillRoster(t!.id),
    onSuccess: (next) => {
      client.setQueryData(['tournament', event.slug], next)
      setFilling(false)
    },
  })
  if (!t) return null
  const s = draft ?? { ...t.challenges, minutes: t.challenges.time_limit ? String(Math.round(t.challenges.time_limit / 60)) : '' }
  const set = (patch: Partial<ChallengeSettings & { minutes: string }>) => setDraft({ ...s, ...patch })
  const mode = MODES.find((m) => m.value === s.assignment)
  const linked = t.teams.filter((team) => team.user_id || team.player_team_id).length
  const count = event.mode === 'solo' ? s.solo : s.team
  return (
    <Panel className="flex flex-col gap-4">
      <h2 className="text-lg font-semibold tracking-tight">
        Challenges decide the matches{' '}
        <InfoTip>Each side answers the same challenges; its points become the match score. Author them in the Challenges tab (fixed points).</InfoTip>
      </h2>
      <div className="grid gap-4 sm:grid-cols-2">
        <Field label="How challenges reach matches" hint={mode?.help}>
          <Select value={s.assignment} onChange={(e) => set({ assignment: e.target.value as ChallengeAssignment })}>
            {MODES.map((m) => (
              <option key={m.value} value={m.value}>
                {m.label}
              </option>
            ))}
          </Select>
        </Field>
        <Field
          label="Round length"
          hint={
            s.round_start === 'manual'
              ? 'Every match of a round lasts this long from the moment you start the round.'
              : 'A match lasts this long from the moment one of its players opens it.'
          }
        >
          <div className="flex gap-2">
            <Select
              value={s.minutes === '' ? 'none' : LENGTHS.includes(Number(s.minutes)) && !custom ? s.minutes : 'other'}
              onChange={(e) => {
                const v = e.target.value
                setCustom(v === 'other')
                set({ minutes: v === 'none' ? '' : v === 'other' ? s.minutes || '20' : v })
              }}
            >
              {s.round_start !== 'manual' && <option value="none">No limit</option>}
              {LENGTHS.map((m) => (
                <option key={m} value={String(m)}>
                  {formatDuration(m * 60)}
                </option>
              ))}
              <option value="other">Other…</option>
            </Select>
            {(custom || (s.minutes !== '' && !LENGTHS.includes(Number(s.minutes)))) && (
              <Input type="number" min={1} aria-label="Minutes" value={s.minutes} onChange={(e) => set({ minutes: e.target.value })} className="w-24 font-mono" />
            )}
          </div>
        </Field>
        <Field
          label="Rounds start"
          hint={
            s.round_start === 'manual'
              ? 'Players see the round length and wait. Nothing opens until you or a referee press Start; the next round waits for you too.'
              : 'Each match opens as soon as both players are known, and its clock starts when one of them opens it.'
          }
        >
          <Select
            value={s.round_start ?? 'auto'}
            onChange={(e) => {
              const round_start = e.target.value as 'auto' | 'manual'
              set({ round_start, minutes: round_start === 'manual' && s.minutes === '' ? '30' : s.minutes })
            }}
          >
            <option value="auto">On their own</option>
            <option value="manual">When an organizer or referee starts them</option>
          </Select>
        </Field>
        <Field
          label="Winner"
          hint={
            s.win === 'race'
              ? 'The first side to solve every challenge of the match wins, and the match ends at once.'
              : 'The higher score when both sides are done or time is up. A tie goes to whoever reached it first.'
          }
        >
          <Select value={s.win ?? 'points'} onChange={(e) => set({ win: e.target.value as 'points' | 'race' })}>
            <option value="points">Most points</option>
            <option value="race">First to capture</option>
          </Select>
        </Field>
        <Field label="Challenges per match, solo" hint={event.mode === 'solo' ? 'Used by this event.' : 'Used if this event is solo.'}>
          <Input type="number" min={1} max={10} value={s.solo} onChange={(e) => set({ solo: Number(e.target.value) })} className="font-mono" />
        </Field>
        <Field label="Challenges per match, team" hint={event.mode === 'team' ? 'Used by this event.' : 'Used if this event is in teams.'}>
          <Input type="number" min={1} max={10} value={s.team} onChange={(e) => set({ team: Number(e.target.value) })} className="font-mono" />
        </Field>
      </div>
      <div className="flex flex-wrap items-center gap-2">
        <Button
          variant="primary"
          disabled={draft === null || save.isPending}
          onClick={() =>
            save.mutate({
              assignment: s.assignment,
              solo: s.solo,
              team: s.team,
              seed: s.seed,
              time_limit: s.minutes.trim() === '' ? null : Math.round(Number(s.minutes) * 60),
              round_start: s.round_start ?? 'auto',
              win: s.win ?? 'points',
            })
          }
        >
          Save
        </Button>
        {draft && (
          <Button variant="ghost" onClick={() => setDraft(null)}>
            Discard
          </Button>
        )}
        <span className="text-sm text-muted">
          Each match carries {count} {count === 1 ? 'challenge' : 'challenges'}.
        </span>
      </div>
      <ErrorText error={save.error} />
      {t.challenges.assignment !== 'none' && t.challenges.round_start === 'manual' && (
        <div className="flex flex-col gap-2 border-t border-line pt-4">
          <h3 className="text-sm font-semibold">
            Rounds{' '}
            <InfoTip>Start a round when everyone is ready; a referee token for this tournament can start it too.</InfoTip>
          </h3>
          <p className="text-sm text-muted">Each round lasts {t.challenges.time_limit ? formatDuration(t.challenges.time_limit) : 'without a limit'}.</p>
          <Rounds t={t} />
        </div>
      )}
      {s.assignment !== 'none' && (
        <div className="flex flex-col gap-2 border-t border-line pt-4">
          <h3 className="text-sm font-semibold">
            Who plays for each team{' '}
            <InfoTip>
              {event.mode === 'solo' ? 'Each team here is one player.' : 'Each team here is a registered team.'} Only linked entries can receive challenges.
            </InfoTip>
          </h3>
          <p className="text-sm text-muted">
            {linked} of {t.teams.length} roster entries are linked to registered {event.mode === 'solo' ? 'players' : 'teams'}.
          </p>
          {t.status === 'draft' ? (
            <Button className="self-start" onClick={() => setFilling(true)}>
              Fill the roster from registrations
            </Button>
          ) : (
            <p className="text-sm text-muted">The roster is fixed once the tournament has started.</p>
          )}
        </div>
      )}
      {filling && (
        <ConfirmDialog
          title="Replace the roster?"
          message="The roster becomes everyone registered for this event, in the order they registered. Teams you added by hand are removed."
          confirmLabel="Fill the roster"
          pending={fill.isPending}
          onConfirm={() => fill.mutate()}
          onClose={() => setFilling(false)}
        />
      )}
      <ErrorText error={fill.error} />
    </Panel>
  )
}
