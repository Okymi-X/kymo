import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { Plus, X } from 'lucide-react'
import { useState } from 'react'
import { platform } from '../../api/platform'
import type { AdminRound, AdminRounds, EventInfo, LockPreview } from '../../api/platformTypes'
import { ConfirmDialog } from '../../components/ConfirmDialog'
import { DataTable, Empty, Loading, Panel, Pill, TD, Toggle, useNow } from '../../components/platform/bits'
import { InfoTip } from '../../components/InfoTip'
import { Button, ErrorText, Input } from '../../components/ui'
import { fromLocalInput, toLocalInput } from '../../lib/platform'
import { clock, roundProblem, type RoundRow } from '../../lib/rounds'
import { timeAgo } from '../../lib/time'

const when = (unix: number) => new Date(unix * 1000).toLocaleString([], { weekday: 'short', hour: '2-digit', minute: '2-digit', day: 'numeric', month: 'short' })

function Setup({ event, data }: { event: EventInfo; data: AdminRounds }) {
  const client = useQueryClient()
  const [enabled, setEnabled] = useState(data.enabled)
  const [lockLate, setLockLate] = useState(data.lock_late)
  const [rows, setRows] = useState<RoundRow[]>(
    data.rounds.length > 0
      ? data.rounds.map((r) => ({ name: r.name, minutes: String(r.minutes), at: toLocalInput(r.scheduled_at), keep: r.keep_top === null ? '' : String(r.keep_top), min: r.min_flags === null ? '' : String(r.min_flags) }))
      : [{ name: '', minutes: '55', at: '', keep: '', min: '' }],
  )
  const problem = enabled ? roundProblem(rows) : null
  const started = data.rounds.filter((r) => r.begun_at !== null).length
  const save = useMutation({
    mutationFn: () =>
      platform.saveEventRounds(
        event.id,
        enabled,
        lockLate,
        enabled ? rows.map((r) => ({ name: r.name.trim(), minutes: Number(r.minutes), scheduled_at: fromLocalInput(r.at), keep_top: r.keep.trim() === '' ? null : Number(r.keep), min_flags: r.min.trim() === '' ? null : Number(r.min) })) : [],
      ),
    onSuccess: (fresh) => {
      client.setQueryData(['rounds', event.id], fresh)
      void client.invalidateQueries({ queryKey: ['event', event.slug] })
    },
  })
  const set = (i: number, patch: Partial<RoundRow>) => setRows((prev) => prev.map((r, n) => (n === i ? { ...r, ...patch } : r)))
  return (
    <Panel className="flex flex-col gap-4">
      <h2 className="text-lg font-semibold tracking-tight">
        Rounds (manches){' '}
        <InfoTip>
          Players see a countdown for the running round. A round starts at its set time or with its button. You still release each round's challenges in the Challenges tab. Players who do not continue are locked, not removed: they stay on the scoreboard but the challenges close for them.
        </InfoTip>
      </h2>
      <Toggle label="Use rounds in this event" checked={enabled} onChange={setEnabled} />
      {enabled && (
        <div className="flex flex-col gap-3">
          <div className="flex items-center gap-1">
            <Toggle label="Lock players who register after a round with a cut is over" checked={lockLate} onChange={setLockLate} />
            <InfoTip>
              A cut is a round with top places or a minimum of flags. Someone who registers once it is over did not play it, so they start locked. Turn this off to let late registrations play on. You can still lock or unlock anyone by hand.
            </InfoTip>
          </div>
          {rows.map((r, i) => (
            <div key={i} className="flex flex-wrap items-end gap-3 rounded-card border border-line p-3">
              <span className="w-16 pb-2 text-sm font-medium">Round {i + 1}</span>
              <label className="flex flex-col gap-1 text-xs text-muted">
                Name
                <Input value={r.name} onChange={(e) => set(i, { name: e.target.value })} placeholder="optional" aria-label={`Round ${i + 1} name`} className="w-40" maxLength={60} />
              </label>
              <label className="flex flex-col gap-1 text-xs text-muted">
                Minutes
                <Input value={r.minutes} onChange={(e) => set(i, { minutes: e.target.value })} inputMode="numeric" aria-label={`Round ${i + 1} minutes`} className="w-20" />
              </label>
              <label className="flex flex-col gap-1 text-xs text-muted">
                Starts by itself at
                <Input type="datetime-local" value={r.at} onChange={(e) => set(i, { at: e.target.value })} aria-label={`Round ${i + 1} start`} />
              </label>
              <label className="flex flex-col gap-1 text-xs text-muted">
                Places that continue
                <Input value={r.keep} onChange={(e) => set(i, { keep: e.target.value })} inputMode="numeric" placeholder="top N" aria-label={`Round ${i + 1} places that continue`} className="w-28" />
              </label>
              <label className="flex flex-col gap-1 text-xs text-muted">
                Minimum flags
                <Input value={r.min} onChange={(e) => set(i, { min: e.target.value })} inputMode="numeric" placeholder="optional" aria-label={`Round ${i + 1} minimum flags`} className="w-28" />
              </label>
              {i === rows.length - 1 && rows.length > 1 && i + 1 > started && (
                <Button variant="ghost" onClick={() => setRows((prev) => prev.slice(0, -1))} aria-label={`Remove round ${i + 1}`}>
                  <X size={15} aria-hidden="true" />
                </Button>
              )}
            </div>
          ))}
          <p className="flex items-center gap-1 text-xs text-muted">
            Leave the time empty to start a round with its button.
            <InfoTip>
              The places that continue follow the scoreboard, and players tied with the last place continue too. The minimum of flags counts every flag found so far, across rounds: a player in the top places with fewer flags does not continue. Players see the minimum and the length of every round.
            </InfoTip>
          </p>
          <div>
            <Button variant="ghost" onClick={() => setRows((prev) => [...prev, { name: '', minutes: prev[prev.length - 1]?.minutes ?? '55', at: '', keep: '', min: '' }])} disabled={rows.length >= 12}>
              <Plus size={15} aria-hidden="true" /> Add a round
            </Button>
          </div>
          {problem && <p className="text-sm text-danger">{problem}</p>}
        </div>
      )}
      <div className="flex items-center gap-3">
        <Button variant="primary" onClick={() => save.mutate()} disabled={save.isPending || problem !== null}>
          Save
        </Button>
        <ErrorText error={save.error} />
      </div>
    </Panel>
  )
}

function Run({ event, data }: { event: EventInfo; data: AdminRounds }) {
  const client = useQueryClient()
  const now = useNow()
  const seconds = Math.floor(now / 1000)
  const [preview, setPreview] = useState<LockPreview | null>(null)
  const [confirm, setConfirm] = useState(false)
  const [ask, setAsk] = useState<{ kind: 'start' | 'end'; round: AdminRound } | null>(null)
  const refresh = () => {
    void client.invalidateQueries({ queryKey: ['rounds', event.id] })
    void client.invalidateQueries({ queryKey: ['participants', event.id] })
    void client.invalidateQueries({ queryKey: ['scoreboard', event.slug] })
    void client.invalidateQueries({ queryKey: ['event', event.slug] })
  }
  const set = (fresh: AdminRounds) => {
    client.setQueryData(['rounds', event.id], fresh)
    void client.invalidateQueries({ queryKey: ['event', event.slug] })
  }
  const done = (fresh: AdminRounds) => {
    setAsk(null)
    set(fresh)
  }
  const start = useMutation({ mutationFn: (n: number) => platform.startEventRound(event.id, n), onSuccess: done })
  const end = useMutation({ mutationFn: (n: number) => platform.endEventRound(event.id, n), onSuccess: done })
  // Rounds run in order: only the first round that has not begun can be started.
  const nextRound = data.rounds.find((r) => r.begun_at === null)?.number
  const look = useMutation({ mutationFn: (n: number) => platform.lockBelow(event.id, n, true), onSuccess: setPreview })
  const lock = useMutation({
    mutationFn: (n: number) => platform.lockBelow(event.id, n, false),
    onSuccess: () => {
      setConfirm(false)
      setPreview(null)
      refresh()
    },
  })
  const state = (r: AdminRound) => {
    if (r.begun_at === null) {
      return r.scheduled_at === null ? <Pill>Starts when you press Start</Pill> : <span className="text-muted">Starts by itself at {when(r.scheduled_at)}</span>
    }
    if (r.ended_at !== null) return <span className="text-muted">Ended {timeAgo(r.ended_at)}</span>
    const left = (r.ends_at ?? seconds) - seconds
    return (
      <span className="inline-flex items-center gap-2">
        <Pill tone="text-win">Running</Pill>
        <span className="font-mono tabular-nums">{left > 0 ? clock(left) : 'time is up'}</span>
      </span>
    )
  }
  return (
    <Panel className="flex flex-col gap-3">
      <div>
        <h2 className="text-lg font-semibold tracking-tight">
          Run the rounds{' '}
          <InfoTip>
            Rounds run in order. Starting one starts its countdown and ends the round before it. It releases no challenge: release the next round's challenges in the Challenges tab. When a round is over (ended or out of time), every challenge released before that moment is retired. Then lock the players outside its top places.
          </InfoTip>
        </h2>
        <p className="text-sm text-muted">
          {data.playing} {data.playing === 1 ? 'participant is' : 'participants are'} still in.
        </p>
      </div>
      <DataTable caption="Rounds" head={['Round', 'Length', 'State', 'To continue', '']}>
        {data.rounds.map((r) => {
          const running = r.begun_at !== null && r.ended_at === null
          return (
            <tr key={r.number}>
              <td className={`${TD} font-medium`}>
                {r.number}
                {r.name && <span className="ml-2 text-muted">{r.name}</span>}
              </td>
              <td className={`${TD} font-mono tabular-nums`}>{r.minutes} min</td>
              <td className={TD}>{state(r)}</td>
              <td className={`${TD} text-sm`}>{r.keep_top === null && r.min_flags === null ? <span className="text-muted">not set</span> : [r.keep_top !== null ? `top ${r.keep_top}` : null, r.min_flags !== null ? `at least ${r.min_flags} flags` : null].filter(Boolean).join(' and ')}</td>
              <td className={TD}>
                <div className="flex flex-wrap gap-2">
                  {r.number === nextRound && (
                    <Button variant="primary" onClick={() => setAsk({ kind: 'start', round: r })} disabled={start.isPending} aria-label={`Start round ${r.number}`}>
                      Start now
                    </Button>
                  )}
                  {running && (
                    <Button onClick={() => setAsk({ kind: 'end', round: r })} disabled={end.isPending} aria-label={`End round ${r.number}`}>
                      End now
                    </Button>
                  )}
                  {(r.keep_top !== null || r.min_flags !== null) && r.begun_at !== null && (
                    <Button variant="danger" onClick={() => look.mutate(r.number)} disabled={look.isPending} aria-label={`Lock the players who do not continue after round ${r.number}`}>
                      Lock who does not continue
                    </Button>
                  )}
                </div>
              </td>
            </tr>
          )
        })}
      </DataTable>
      <ErrorText error={look.error} />
      {ask && (
        <ConfirmDialog
          title={ask.kind === 'start' ? `Start round ${ask.round.number}${ask.round.name ? `, ${ask.round.name}` : ''}?` : `End round ${ask.round.number}${ask.round.name ? `, ${ask.round.name}` : ''} now?`}
          message={
            ask.kind === 'start'
              ? `Its countdown starts for players now.${data.rounds.some((r) => r.begun_at !== null && r.ended_at === null) ? ' The round under way ends, and every challenge released before now is retired. This cannot be undone.' : ''}`
              : 'Its countdown stops and every challenge released before now is retired, for every player. This cannot be undone.'
          }
          confirmLabel={ask.kind === 'start' ? 'Start the round' : 'End the round'}
          danger={ask.kind === 'end' || data.rounds.some((r) => r.begun_at !== null && r.ended_at === null)}
          pending={start.isPending || end.isPending}
          error={start.error ?? end.error}
          onConfirm={() => (ask.kind === 'start' ? start.mutate(ask.round.number) : end.mutate(ask.round.number))}
          onClose={() => {
            setAsk(null)
            start.reset()
            end.reset()
          }}
        />
      )}
      {preview && (
        <div className="flex flex-col gap-2 rounded-card border border-line p-4 text-sm">
          <p>
            After round {preview.round}, <strong>{preview.continuing.length}</strong> continue ({[preview.keep > 0 ? `the top ${preview.keep}, with ties` : null, preview.min_flags > 0 ? `at least ${preview.min_flags} flags` : null].filter(Boolean).join(' and ')}) and <strong>{preview.locked.length}</strong> would be locked.
          </p>
          {preview.locked.length > 0 && <p className="text-muted">Locked: {preview.locked.join(', ')}</p>}
          {preview.below_minimum.length > 0 && <p className="text-muted">In the top places but under the minimum of flags: {preview.below_minimum.join(', ')}</p>}
          <div className="flex gap-2">
            <Button variant="danger" onClick={() => setConfirm(true)} disabled={preview.locked.length === 0}>
              Lock {preview.locked.length}
            </Button>
            <Button variant="ghost" onClick={() => setPreview(null)}>
              Cancel
            </Button>
          </div>
        </div>
      )}
      {confirm && preview && (
        <ConfirmDialog
          title={`Lock ${preview.locked.length} ${preview.locked.length === 1 ? 'participant' : 'participants'}?`}
          message="The challenges close for them and their running instances stop. They stay on the scoreboard, and every participant is told whether they continue. You can let anyone back in."
          confirmLabel="Lock them"
          danger
          pending={lock.isPending}
          onConfirm={() => lock.mutate(preview.round)}
          onClose={() => setConfirm(false)}
        />
      )}
      <ErrorText error={lock.error} />
    </Panel>
  )
}

function Locked({ event, data }: { event: EventInfo; data: AdminRounds }) {
  const client = useQueryClient()
  const refresh = () => {
    void client.invalidateQueries({ queryKey: ['rounds', event.id] })
    void client.invalidateQueries({ queryKey: ['participants', event.id] })
    void client.invalidateQueries({ queryKey: ['event', event.slug] })
  }
  const unlockAll = useMutation({ mutationFn: () => platform.unlockAll(event.id), onSuccess: refresh })
  const unlockOne = useMutation({ mutationFn: (id: number) => platform.unlockParticipant(event.id, id), onSuccess: refresh })
  return (
    <Panel className="flex flex-col gap-2">
      <div className="flex items-center justify-between gap-3">
        <h2 className="text-lg font-semibold tracking-tight">Locked ({data.locked.length})</h2>
        {data.locked.length > 0 && (
          <Button onClick={() => unlockAll.mutate()} disabled={unlockAll.isPending}>
            Unlock everyone
          </Button>
        )}
      </div>
      {data.locked.length === 0 ? (
        <p className="text-sm text-muted">Nobody is locked.</p>
      ) : (
        <ul className="flex flex-col gap-1.5">
          {data.locked.map((p) => (
            <li key={p.participant_id} className="flex items-center gap-3 rounded-control border border-line px-3 py-2 text-sm">
              <span className="min-w-0 flex-1 truncate font-medium">{p.name}</span>
              <span className="text-xs text-muted">{p.after_round ? `after round ${p.after_round}` : 'by hand'}</span>
              <Button onClick={() => unlockOne.mutate(p.participant_id)} disabled={unlockOne.isPending} aria-label={`Unlock ${p.name}`}>
                Unlock
              </Button>
            </li>
          ))}
        </ul>
      )}
      <ErrorText error={unlockAll.error ?? unlockOne.error} />
    </Panel>
  )
}

export function RoundsTab({ event }: { event: EventInfo }) {
  const q = useQuery({ queryKey: ['rounds', event.id], queryFn: () => platform.eventRounds(event.id), refetchInterval: 15_000 })
  if (q.isPending) return <Loading />
  if (!q.data) return <Empty>Could not read the rounds.</Empty>
  // The setup form keeps its own draft, so it starts again when the saved setup changes.
  const version = JSON.stringify([q.data.enabled, q.data.rounds.map((r) => [r.name, r.minutes, r.scheduled_at, r.keep_top])])
  return (
    <div className="flex flex-col gap-4">
      <Setup key={version} event={event} data={q.data} />
      {q.data.enabled && q.data.rounds.length > 0 && <Run event={event} data={q.data} />}
      <Locked event={event} data={q.data} />
    </div>
  )
}
