import { Check, ChevronDown, Lock } from 'lucide-react'
import { useQueryClient } from '@tanstack/react-query'
import { useEffect, useRef, useState } from 'react'
import type { EventInfo, RoundsView } from '../../api/platformTypes'
import { Modal, ModalBody, ModalFooter, ModalHeader } from '../Modal'
import { MODAL_WITHIN, clock, roundLine, roundState, roundTrack, type RoundState } from '../../lib/rounds'
import { Button } from '../ui'
import { useNow } from './bits'

type Props = { event: Pick<EventInfo, 'rounds' | 'locked' | 'slug'> }

/** Where the round stands, as a strip of steps: done, running, waiting. */
function Track({ view }: { view: RoundsView }) {
  const steps = roundTrack(view)
  return (
    <ol className="flex items-center gap-1.5" aria-label="Rounds">
      {steps.map((s, i) => (
        <li
          key={i}
          aria-label={`Round ${i + 1}: ${s === 'done' ? 'over' : s === 'running' ? 'running' : 'waiting'}`}
          className={`flex size-7 items-center justify-center rounded-full border text-xs font-semibold tabular-nums ${
            s === 'running' ? 'border-win bg-win/15 text-win' : s === 'done' ? 'border-line bg-surface text-muted' : 'border-dashed border-line text-muted'
          }`}
        >
          {s === 'done' ? <Check size={14} aria-hidden="true" /> : i + 1}
        </li>
      ))}
    </ol>
  )
}

function Timer({ label, value, tone }: { label: string; value: string; tone: string }) {
  return (
    <div role="timer" aria-label={`${label} ${value}`} className={`flex flex-col items-end ${tone}`}>
      <span className="text-sm font-medium">{label}</span>
      <span className="font-mono text-3xl font-black tabular-nums tracking-tight">{value}</span>
    </div>
  )
}

function Clock({ state }: { state: RoundState }) {
  if (state.kind === 'running') {
    const tone = state.left < 120 ? 'text-danger' : state.left < 300 ? 'text-warning' : 'text-win'
    return <Timer label="Round ends in" value={clock(state.left)} tone={tone} />
  }
  if ((state.kind === 'rest' || state.kind === 'next') && state.startsIn !== null) {
    return <Timer label={state.kind === 'rest' ? 'Rest. Next round in' : 'First round in'} value={clock(state.startsIn)} tone="text-warning" />
  }
  if (state.kind === 'rest') return <span className="text-sm font-medium text-warning">Rest. The next round starts when the organizers say</span>
  if (state.kind === 'next') return <span className="text-sm text-muted">Starts when the organizers say</span>
  if (state.kind === 'over') return <span className="text-sm font-semibold text-warning">Time is up</span>
  return null
}

/** Every round: how long it lasts, when it starts, and how many flags in all it takes to continue. */
function Schedule({ view, now }: { view: RoundsView; now: number }) {
  const [open, setOpen] = useState(true)
  if (view.rounds.length === 0) return null
  return (
    <div className="flex flex-col gap-2">
      <button type="button" onClick={() => setOpen(!open)} aria-expanded={open} aria-controls="round-schedule" className="flex w-fit items-center gap-1.5 text-sm font-medium text-muted hover:text-ink">
        <ChevronDown size={16} aria-hidden="true" className={`transition-transform ${open ? '' : '-rotate-90'}`} />
        {open ? 'Hide the rounds' : `Show the rounds (${view.rounds.length})`}
      </button>
      {open && (
    <ul id="round-schedule" className="flex flex-col divide-y divide-line rounded-control border border-line text-sm" aria-label="Round schedule">
      {view.rounds.map((r) => {
        const current = view.current?.number === r.number
        const over = r.number < (view.current?.number ?? view.next?.number ?? view.total + 1)
        return (
          <li key={r.number} aria-current={current ? 'step' : undefined} className={`flex flex-wrap items-center gap-x-4 gap-y-1 px-3 py-2 ${current ? 'bg-win/10' : over ? 'text-muted' : ''}`}>
            <span className="min-w-0 flex-1 font-medium">
              Round {r.number}
              {r.name && <span className="ml-2 font-normal text-muted">{r.name}</span>}
            </span>
            <span className="font-mono tabular-nums">{roundLine(r, now)}</span>
            {r.min_flags !== null && (
              <span className="rounded-full border border-line px-2 py-0.5 text-xs">
                at least {r.min_flags} {r.min_flags === 1 ? 'flag' : 'flags'} to continue
              </span>
            )}
          </li>
        )
      })}
    </ul>
      )}
    </div>
  )
}

/**
 * The next round's countdown as a dialog, near its start. Players can close it and the countdown
 * goes on in the panel. It goes away by itself when the countdown ends.
 */
function StartDialog({ state, locked, minFlags }: { state: RoundState; locked: boolean; minFlags: number | null }) {
  const [closed, setClosed] = useState<string | null>(null)
  if ((state.kind !== 'rest' && state.kind !== 'next') || state.startsIn === null || state.startsIn <= 0 || state.startsIn > MODAL_WITHIN) return null
  if (closed === state.title) return null
  const close = () => setClosed(state.title)
  return (
    <Modal label={`${state.title} starts soon`} onClose={close} width="26rem">
      <ModalHeader title={state.title} subtitle={state.kind === 'rest' ? 'Rest before the next round' : 'The first round is about to start'} />
      <ModalBody className="items-center text-center">
        <div role="timer" aria-label={`Starts in ${clock(state.startsIn)}`} className="flex flex-col items-center gap-1 text-warning">
          <span className="text-sm font-medium">Starts in</span>
          <span className="font-mono text-6xl font-black tabular-nums tracking-tight">{clock(state.startsIn)}</span>
        </div>
        {locked ? (
          <p className="flex items-start gap-2 text-left text-sm text-muted">
            <Lock size={16} aria-hidden="true" className="mt-0.5 shrink-0 text-warning" />
            You are not in this round. Please leave your seat, so the others can settle in. You stay on the scoreboard.
          </p>
        ) : (
          <p className="text-sm text-muted">Take a breath and get ready. The challenges of the round open when the countdown ends, and it lasts {state.minutes} minutes.</p>
        )}
        {!locked && minFlags !== null && <p className="text-sm text-muted">To continue after this round you need at least <strong className="text-ink">{minFlags}</strong> {minFlags === 1 ? 'flag' : 'flags'} in all.</p>}
      </ModalBody>
      <ModalFooter note="You can close this. The countdown stays on the page.">
        <Button variant="primary" onClick={close}>
          Close
        </Button>
      </ModalFooter>
    </Modal>
  )
}

/**
 * A round starts and ends on the clock, with nothing pushed to the browser, so the moment the
 * countdown crosses into another phase (a round starts, its time runs out) the event and the
 * challenges are fetched again: the board opens or closes with the panel, not up to 20 s later.
 */
function usePhaseRefresh(slug: string, state: RoundState | null) {
  const client = useQueryClient()
  const phase = state === null ? '' : state.kind === 'done' ? 'done' : `${state.kind}:${state.title}`
  const seen = useRef(phase)
  useEffect(() => {
    if (seen.current === phase) return
    seen.current = phase
    void client.invalidateQueries({ queryKey: ['event', slug] })
    void client.invalidateQueries({ queryKey: ['challenges', slug] })
    void client.invalidateQueries({ queryKey: ['instances', slug] })
  }, [client, phase, slug])
}

/**
 * The rounds of the event, apart from the event's own countdown: where the round stands, its own
 * clock, the rest before the next one, and the notice for a player who is not continuing.
 */
export function RoundsPanel({ event }: Props) {
  const now = useNow()
  const state = event.rounds ? roundState(event.rounds, Math.floor(now / 1000)) : null
  usePhaseRefresh(event.slug, state)
  if (!event.rounds || !state) return null
  const view = event.rounds
  const locked = event.locked === true
  const heading = state.kind === 'running' ? 'Round in progress' : state.kind === 'rest' ? 'Rest between rounds' : state.kind === 'next' ? 'Next round' : state.kind === 'over' ? 'Last round' : 'Rounds'
  return (
    <section aria-label="Rounds" className="flex flex-col gap-4 rounded-card border border-line bg-surface p-5">
      <div className="flex flex-wrap items-center justify-between gap-4">
        <div className="flex flex-col gap-2">
          <span className="text-xs font-semibold uppercase tracking-wide text-muted">{heading}</span>
          <span className="text-lg font-semibold">{state.kind === 'done' ? 'All the rounds are over' : state.title}</span>
          <Track view={view} />
        </div>
        <Clock state={state} />
      </div>
      {locked && (
        <p className="flex items-start gap-3 rounded-control border border-warning/50 p-3 text-sm" role="status">
          <Lock size={16} aria-hidden="true" className="mt-0.5 shrink-0 text-warning" />
          <span>
            <span className="font-medium">You are not in the current round.</span> <span className="text-muted">The challenges are locked for you. You stay on the scoreboard, and you can watch it.</span>
          </span>
        </p>
      )}
      <Schedule view={view} now={Math.floor(now / 1000)} />
      <StartDialog state={state} locked={locked} minFlags={view.next?.min_flags ?? null} />
    </section>
  )
}
