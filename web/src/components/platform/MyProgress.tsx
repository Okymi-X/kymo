import { useQuery } from '@tanstack/react-query'
import { platform } from '../../api/platform'
import { useMyTeam } from '../../api/platformHooks'
import type { ChallengeProgress, EventInfo } from '../../api/platformTypes'
import { timeAgo } from '../../lib/time'
import { fraction, unitHeading } from '../../lib/units'
import { ErrorText } from '../ui'
import { Empty, Loading, Panel, Stat } from './bits'

function TeamBreakdown({ slug, teamId }: { slug: string; teamId: number }) {
  const q = useQuery({ queryKey: ['team-progress', slug, teamId], queryFn: () => platform.teamProgress(teamId, slug) })
  if (!q.data) return <ErrorText error={q.error} />
  return (
    <Panel>
      <h2 className="mb-3 text-sm font-semibold">Your teammates</h2>
      <ul className="flex flex-col divide-y divide-line">
        {q.data.members.map((m) => (
          <li key={m.user_id} className="flex flex-col gap-1 py-3 first:pt-0 last:pb-0">
            <div className="flex items-baseline justify-between">
              <span className="font-medium">{m.display_name || m.username}</span>
              <span className="font-mono text-sm tabular-nums">{m.points} pts</span>
            </div>
            {m.challenges.length === 0 ? (
              <span className="text-sm text-muted">Nothing found yet</span>
            ) : (
              <ul className="flex flex-wrap gap-1.5 text-xs">
                {m.challenges.map((c) => (
                  <li key={c.challenge_id} className="rounded-full border border-line px-2 py-0.5" title={timeAgo(c.at)}>
                    {c.title} <span className="font-mono tabular-nums text-muted">{fraction(c.done, c.total)}</span>{' '}
                    <span className="font-mono tabular-nums text-muted">{c.points}</span>
                  </li>
                ))}
              </ul>
            )}
          </li>
        ))}
      </ul>
    </Panel>
  )
}

function ChallengeLine({ c }: { c: ChallengeProgress }) {
  return (
    <li className="flex items-baseline justify-between gap-3 py-2.5 first:pt-0 last:pb-0">
      <span className="min-w-0 flex-1 truncate font-medium">{c.title}</span>
      <span className="font-mono text-xs tabular-nums text-muted" aria-label={`${c.done} of ${c.total} done`}>
        {fraction(c.done, c.total)}
      </span>
      <span className="hidden text-muted sm:inline">
        {timeAgo(c.at)}
        {c.hints_cost > 0 && `, hints ${c.hints_cost}`}
      </span>
      <span className="w-16 text-right font-mono tabular-nums">{c.points}</span>
    </li>
  )
}

export function MyProgress({ event }: { event: EventInfo }) {
  const q = useQuery({ queryKey: ['progress', event.slug], queryFn: () => platform.progress(event.slug) })
  const team = useMyTeam(event.mode === 'team').data
  // The board, to list what is left: progress only covers challenges with something found.
  const board = useQuery({ queryKey: ['challenges', event.slug], queryFn: () => platform.challenges(event.slug) })
  if (q.isPending) return <Loading />
  if (q.error) return <ErrorText error={q.error} />
  const p = q.data
  const started = new Map(p.challenges.map((c) => [c.challenge_id, c]))
  const left = (board.data?.challenges ?? []).filter((c) => {
    if (c.solved || c.locked) return false
    const mine = started.get(c.id)
    return !mine || mine.done < mine.total
  })
  return (
    <div className="flex flex-col gap-6">
      {event.mode === 'team' && <p className="text-sm text-muted">Progress for team {p.name}</p>}
      <div className="grid gap-3 sm:grid-cols-3">
        <Stat label="Rank" value={p.rank ?? 'none'} />
        <Stat label="Points" value={p.points} />
        <Stat label={unitHeading(p.unit)} value={fraction(p.done, p.total)} />
      </div>
      {p.challenges.length === 0 ? (
        <Empty>Nothing found yet. Open the Challenges tab and find your first flag.</Empty>
      ) : (
        <Panel>
          <h2 className="mb-3 text-sm font-semibold">Challenges</h2>
          <ul className="flex flex-col divide-y divide-line text-sm">
            {p.challenges.map((c) => (
              <ChallengeLine key={c.challenge_id} c={c} />
            ))}
          </ul>
        </Panel>
      )}
      {left.length > 0 && (
        <Panel>
          <h2 className="mb-3 text-sm font-semibold">Still to solve</h2>
          <ul className="flex flex-col divide-y divide-line text-sm">
            {left.map((c) => {
              const mine = started.get(c.id)
              return (
                <li key={c.id} className="flex items-baseline justify-between gap-3 py-2.5 first:pt-0 last:pb-0">
                  <span className="min-w-0 flex-1 truncate">{c.title}</span>
                  {mine && (
                    <span className="font-mono text-xs tabular-nums text-muted" aria-label={`${mine.done} of ${mine.total} done`}>
                      {fraction(mine.done, mine.total)}
                    </span>
                  )}
                  <span className="w-16 text-right font-mono tabular-nums text-muted">{c.points}</span>
                </li>
              )
            })}
          </ul>
        </Panel>
      )}
      {event.mode === 'team' && team && <TeamBreakdown slug={event.slug} teamId={team.id} />}
    </div>
  )
}
