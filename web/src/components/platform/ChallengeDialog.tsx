import { keepPreviousData, useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { Check, Download, Hourglass, Lightbulb, Lock } from 'lucide-react'
import { useEffect, useRef, useState, type FormEvent } from 'react'
import { platform } from '../../api/platform'
import { ownRefreshDone, useCan } from '../../api/platformHooks'
import type { PlayerChallenge, SubmitResult } from '../../api/platformTypes'
import { flagProgress } from '../../lib/flags'
import { fileSize, flagHint, unlockText, verdictText } from '../../lib/platform'
import { Modal, ModalBody, ModalHeader } from '../Modal'
import { Button, ErrorText, Input } from '../ui'
import { Markdown } from '../Markdown'
import { Pill } from './bits'
import { CodePanel } from './CodePanel'
import { InstancePanel } from './InstancePanel'

interface Props {
  slug: string
  /** The organizer lets players see who solved a challenge (staff always can). */
  showSolvers?: boolean
  challenge: PlayerChallenge
  category: string
  /** Instances of this event are reached through the player's VPN. */
  vpn?: boolean
  labHost?: number | null
  /** The player is not in the current round: every challenge is closed to them. */
  roundLocked?: boolean
  /** Rounds are on and none is running: the challenge is closed until the next one starts. */
  betweenRounds?: boolean
  onClose: () => void
}

/** One answer box for a DFIR question. */
function QuestionForm({ slug, challengeId, itemId, label, format, locked, refresh }: { slug: string; challengeId: number; itemId: number; label: string; format: string; locked: boolean; refresh: () => void }) {
  const [value, setValue] = useState('')
  const [result, setResult] = useState<SubmitResult | null>(null)
  // Set before the first render after a click, so a double click sends one answer, not two.
  const sending = useRef(false)
  const send = useMutation({
    mutationFn: () => platform.submitItem(slug, challengeId, itemId, value.trim()),
    onSettled: () => {
      sending.current = false
    },
    onSuccess: (r) => {
      setResult(r)
      if (r.correct) setValue('')
      refresh()
    },
  })
  return (
    <form
      onSubmit={(e) => {
        e.preventDefault()
        if (!value.trim() || sending.current) return
        sending.current = true
        send.mutate()
      }}
      className="flex flex-col gap-1.5"
    >
      <div className="flex gap-2">
        <Input value={value} onChange={(e) => setValue(e.target.value)} aria-label={format ? `${label}, format: ${format}` : label} placeholder={format || 'Your answer'} disabled={locked} autoComplete="off" spellCheck={false} className="min-w-0 flex-1 font-mono" />
        <Button type="submit" variant="primary" disabled={locked || !value.trim() || send.isPending}>
          {send.isPending ? 'Checking...' : 'Submit'}
        </Button>
      </div>
      <div aria-live="polite" className="min-h-5 text-sm">
        {result && (
          <span className={result.correct ? 'text-win' : 'text-danger'}>
            {result.correct ? `Correct, ${result.points} ${result.points === 1 ? 'point' : 'points'}.` : 'Not correct.'}
            {!result.correct && result.attempts_remaining !== null && ` ${result.attempts_remaining} ${result.attempts_remaining === 1 ? 'attempt' : 'attempts'} left.`}
          </span>
        )}
      </div>
      <ErrorText error={send.error} />
    </form>
  )
}

/** Who solved this challenge and when, for staff only: the server refuses everyone else. */
function Solvers({ slug, challengeId, staff }: { slug: string; challengeId: number; staff: boolean }) {
  const [page, setPage] = useState(1)
  const list = useQuery({ queryKey: ['solvers', staff, slug, challengeId, page], queryFn: () => (staff ? platform.solvers(challengeId, page) : platform.playerSolvers(slug, challengeId, page)), placeholderData: keepPreviousData })
  const data = list.data
  const pages = data ? Math.max(1, Math.ceil(data.total / data.per_page)) : 1
  return (
    <section aria-label="Solved by" className="max-h-[50vh] overflow-y-auto">
      <h3 className="text-sm font-semibold">Solved by {data ? `(${data.total})` : ''}</h3>
      {list.isError && <ErrorText error={list.error} />}
      {data && data.items.length === 0 && <p className="mt-1 text-sm text-muted">Nobody yet.</p>}
      {data && data.items.length > 0 && (
        <ol className="mt-2 space-y-1 text-sm">
          {data.items.map((s) => (
            <li key={s.position} className="flex items-baseline gap-2">
              <span className="w-8 text-right text-muted">{s.position}.</span>
              <span className="min-w-0 flex-1 truncate">{s.name}</span>
              <time className="text-xs text-muted" dateTime={new Date(s.at * 1000).toISOString()}>
                {new Date(s.at * 1000).toLocaleString([], { month: 'short', day: 'numeric', hour: '2-digit', minute: '2-digit', second: '2-digit' })}
              </time>
            </li>
          ))}
        </ol>
      )}
      {pages > 1 && (
        <div className="mt-2 flex items-center gap-2 text-sm">
          <Button type="button" variant="ghost" disabled={page <= 1} onClick={() => setPage(page - 1)}>Previous</Button>
          <span className="text-muted">{page} / {pages}</span>
          <Button type="button" variant="ghost" disabled={page >= pages} onClick={() => setPage(page + 1)}>Next</Button>
        </div>
      )}
    </section>
  )
}

export function ChallengeDialog({ slug, showSolvers = false, challenge, category, vpn = false, labHost = null, roundLocked = false, betweenRounds = false, onClose }: Props) {
  const client = useQueryClient()
  const refresh = () => {
    // This refresh fetches the newest board, so a reload still waiting on the event stream is not needed.
    ownRefreshDone(slug)
    void client.invalidateQueries({ queryKey: ['challenges', slug] })
    void client.invalidateQueries({ queryKey: ['scoreboard', slug] })
    void client.invalidateQueries({ queryKey: ['progress', slug] })
  }
  const [flag, setFlag] = useState('')
  const [result, setResult] = useState<SubmitResult | null>(null)
  const sending = useRef(false)
  const submit = useMutation({
    mutationFn: () => platform.submit(slug, challenge.id, flag.trim()),
    onSettled: () => {
      sending.current = false
    },
    onSuccess: (r) => {
      setResult(r)
      if (r.correct) setFlag('')
      if (r.instance_stopped) {
        void client.invalidateQueries({ queryKey: ['instance', slug, challenge.id] })
        void client.invalidateQueries({ queryKey: ['instances', slug] })
      }
      refresh()
    },
  })
  const unlock = useMutation({
    mutationFn: (hint: number) => platform.unlockHint(slug, challenge.id, hint),
    onSuccess: () => {
      // The last verdict was about the answer before the hint; it does not belong under it.
      setResult(null)
      refresh()
    },
  })
  const [confirming, setConfirming] = useState<number | null>(null)
  const download = useMutation({ mutationFn: (a: { id: number; name: string }) => platform.download(slug, challenge.id, a.id, a.name) })

  // The Submit button goes away on a solve: keep focus inside the dialog, on the result.
  const solvedRef = useRef<HTMLParagraphElement>(null)
  const justSolved = challenge.solved && result?.correct === true
  useEffect(() => {
    if (justSolved) solvedRef.current?.focus()
  }, [justSolved])

  const open = challenge.status === 'open'
  const locked = challenge.locked
  const canSee = useCan('view_solvers') || showSolvers
  const staff = useCan('view_solvers')
  const [tab, setTab] = useState<'challenge' | 'solvers'>('challenge')
  const onSolvers = canSee && tab === 'solvers'
  const onSubmit = (e: FormEvent) => {
    e.preventDefault()
    // A double click sends one answer: the second click lands before the button is disabled.
    if (!flag.trim() || sending.current) return
    sending.current = true
    submit.mutate()
  }
  const hintText = flagHint(challenge.flag_format.prefix, challenge.flag_format.suffix)
  // Several flags: how many are found, shown next to the one input every flag goes into.
  const found = result?.flags_found ?? challenge.flags_found ?? 0
  const total = result?.flags_total ?? challenge.flags_total ?? 1
  const progress = flagProgress(found, total)

  return (
    <Modal label={challenge.title} onClose={onClose} width={challenge.kind === 'code' ? '48rem' : '40rem'}>
      <ModalHeader
        title={challenge.title}
        subtitle={
          <>
            {category} · {challenge.solved_by} {challenge.solved_by === 1 ? 'solve' : 'solves'}
            {challenge.solved && ' · solved by you'}
            {locked ? ' · locked' : betweenRounds ? ' · no round running' : !open && ' · closed'}
          </>
        }
        actions={<Pill tone="text-ink">{challenge.points} pts</Pill>}
      />
      {canSee && (
        <div role="tablist" aria-label="Challenge sections" className="flex gap-1 border-b border-line px-6 pt-2">
          {([['challenge', 'Challenge'], ['solvers', 'Solved by']] as const).map(([id, label]) => (
            <button
              key={id}
              type="button"
              role="tab"
              aria-selected={tab === id}
              onClick={() => setTab(id)}
              className={`-mb-px border-b-2 px-3 py-2 text-sm font-medium ${tab === id ? 'border-accent text-ink' : 'border-transparent text-muted hover:text-ink'}`}
            >
              {label}
            </button>
          ))}
        </div>
      )}
      <ModalBody>
        {onSolvers && <Solvers slug={slug} challengeId={challenge.id} staff={staff} />}
        <div hidden={onSolvers}>
        {locked && (
          <p className="flex items-start gap-2 rounded-card border border-dashed border-line p-4 text-sm text-muted" role="status">
            <Lock size={16} aria-hidden="true" className="mt-0.5 shrink-0" />
            {roundLocked ? (
              <span>You are not in the current round, so the challenges are locked for you. You stay on the scoreboard.</span>
            ) : (
              <span>
                {unlockText(challenge.requires)}.{' '}
                {challenge.requires?.title ? 'This challenge opens as soon as you have solved it.' : 'This challenge opens once you have solved another one.'}
              </span>
            )}
          </p>
        )}
        {betweenRounds && !locked && (
          <p className="flex items-start gap-2 rounded-card border border-dashed border-warning/50 p-4 text-sm text-muted" role="status">
            <Hourglass size={16} aria-hidden="true" className="mt-0.5 shrink-0 text-warning" />
            <span>No round is running. You can read this challenge now; the flag, hints, files and instance are open only during a round.</span>
          </p>
        )}
        {challenge.description && <Markdown text={challenge.description} />}
        {challenge.author && <p className="text-xs text-muted">Created by <span className="font-medium text-ink">{challenge.author}</span></p>}

        {challenge.attachments.length > 0 && (
          <div className="flex flex-col gap-2">
            <h3 className="text-sm font-semibold">Files</h3>
            <ul className="flex flex-col gap-1.5">
              {challenge.attachments.map((a) => (
                <li key={a.id}>
                  <Button className="w-full justify-start" disabled={betweenRounds} onClick={() => download.mutate({ id: a.id, name: a.name })}>
                    <Download size={15} aria-hidden="true" />
                    <span className="truncate">{a.name}</span>
                    <span className="ml-auto text-xs text-muted">{fileSize(a.size)}</span>
                  </Button>
                </li>
              ))}
            </ul>
            {download.isSuccess && download.variables && (
              <p role="status" className="text-sm font-medium text-win">
                Saved {download.variables.name}. Look in your browser's downloads.
              </p>
            )}
            <ErrorText error={download.error} />
          </div>
        )}

        {challenge.kind === 'dfir' && (
          <ol className="flex flex-col gap-3">
            {challenge.items.map((item, i) => (
              <li key={item.id} className="flex flex-col gap-2 rounded-card border border-line p-3">
                <p className="flex items-start gap-2 text-sm">
                  <span className="min-w-0 flex-1 whitespace-pre-wrap break-words">
                    <strong>{i + 1}.</strong> {item.question}
                  </span>
                  <span className="font-mono text-xs text-muted">{item.points} pts</span>
                  {item.solved && <Check size={16} aria-label="Answered" className="shrink-0 text-win" />}
                </p>
                {!item.solved && (
                  <>
                    <QuestionForm slug={slug} challengeId={challenge.id} itemId={item.id} label={`Answer to question ${i + 1}`} format={item.answer_format} locked={!open || item.attempts_remaining === 0} refresh={refresh} />
                    {item.attempts_remaining !== null && <p className="text-xs text-muted">{item.attempts_remaining} attempts left on this question.</p>}
                  </>
                )}
              </li>
            ))}
          </ol>
        )}

        {challenge.kind === 'code' && !locked && <CodePanel slug={slug} challenge={challenge} open={open} />}

        {challenge.requires_instance && !locked && <InstancePanel slug={slug} challengeId={challenge.id} open={open && !challenge.solved} vpn={vpn} labHost={challenge.lab_host_id ?? labHost} />}
        {challenge.requires_instance && challenge.solved && (
          <p className="text-sm text-muted">Solved. Instances are for unsolved challenges, so you cannot start a new one here.</p>
        )}

        {challenge.hints.length > 0 && (
          <div className="flex flex-col gap-2">
            <h3 className="text-sm font-semibold">Hints</h3>
            {challenge.hints.map((h, i) =>
              h.unlocked ? (
                <p key={h.id} className="whitespace-pre-wrap break-words rounded-control border border-line bg-bg p-3 text-sm">
                  <Lightbulb size={14} aria-hidden="true" className="mr-1.5 inline text-accent" />
                  {h.content}
                </p>
              ) : confirming === h.id ? (
                <div key={h.id} className="flex flex-wrap items-center gap-2 rounded-control border border-line p-3 text-sm">
                  <span>
                    Unlock hint {i + 1} for <strong>{h.cost}</strong> {h.cost === 1 ? 'point' : 'points'}? The cost comes off this challenge when you solve it.
                  </span>
                  <span className="ml-auto flex gap-2">
                    <Button variant="ghost" onClick={() => setConfirming(null)}>
                      Cancel
                    </Button>
                    <Button variant="primary" disabled={unlock.isPending} onClick={() => unlock.mutate(h.id, { onSettled: () => setConfirming(null) })}>
                      Unlock
                    </Button>
                  </span>
                </div>
              ) : (
                <Button key={h.id} className="justify-start" disabled={!open || challenge.solved} onClick={() => setConfirming(h.id)}>
                  <Lock size={15} aria-hidden="true" /> Hint {i + 1}
                  <span className="ml-auto text-xs text-muted">costs {h.cost}</span>
                </Button>
              ),
            )}
            <ErrorText error={unlock.error} />
          </div>
        )}
        </div>
      </ModalBody>

      {/* The flag form stays in view while the rest scrolls: it is what the player came here to do. */}
      {challenge.kind === 'flag' && !locked && !onSolvers && (
      <form onSubmit={onSubmit} className="flex flex-col gap-2 border-t border-line bg-surface px-6 py-4">
        {/* Stays mounted across the switch to the solved state, so "Correct" is announced. */}
        <p aria-live="polite" className="sr-only">
          {result?.correct && challenge.solved ? `Flag accepted: ${result.points} ${result.points === 1 ? 'point' : 'points'}, challenge solved.` : ''}
        </p>
        {challenge.solved ? (
          <p ref={solvedRef} className="flex items-center gap-2 text-win" tabIndex={-1}>
            <Check size={18} aria-hidden="true" />
            {result?.correct ? `Correct, ${result.points} ${result.points === 1 ? 'point' : 'points'}.` : 'You solved this challenge.'}
          </p>
        ) : (
          <>
            <div className="flex items-center gap-2">
              <label htmlFor="flag" className="text-sm font-semibold">
                Flag
              </label>
              {progress && (
                <span aria-label={`${found} of ${total} flags found`} className={`rounded-full border border-line px-2 py-0.5 font-mono text-xs ${found === total ? 'text-win' : 'text-accent'}`}>
                  {progress}
                </span>
              )}
            </div>
            <div className="flex gap-2">
              <Input
                id="flag"
                value={flag}
                aria-invalid={result !== null && !result.correct ? true : undefined}
                aria-describedby="flag-verdict"
                onChange={(e) => setFlag(e.target.value)}
                placeholder={challenge.responder ? 'Paste the flag the Verifier shows' : hintText || 'Enter the flag'}
                disabled={!open}
                autoComplete="off"
                spellCheck={false}
                className="min-w-0 flex-1 font-mono"
              />
              <Button type="submit" variant="primary" disabled={!open || !flag.trim() || submit.isPending}>
                {submit.isPending ? 'Checking...' : 'Submit'}
              </Button>
            </div>
            <div id="flag-verdict" aria-live="assertive" className="min-h-5 text-sm">
              {result?.correct && !challenge.solved && result.flags_total && result.flags_total > 1 && (
                <span className="text-win">
                  Flag {result.flags_found} of {result.flags_total} found, {result.points} points.
                </span>
              )}
              {result && !result.correct && (
                <span className="text-danger">
                  {verdictText[result.verdict]}.
                  {result.attempts_remaining !== null && ` ${result.attempts_remaining} ${result.attempts_remaining === 1 ? 'attempt' : 'attempts'} left.`}
                </span>
              )}
              {result?.sharing && (
                <p className="mt-1 text-danger">
                  {result.sharing.status === 'disqualified'
                    ? 'That flag belongs to another player. You have been disqualified from this event for sharing flags.'
                    : result.sharing.status === 'warning'
                    ? 'That flag belongs to another player. Sharing flags is against the rules; doing it again can get you banned.'
                    : result.sharing.status === 'banned'
                      ? 'That flag belongs to another player. Your account has been banned for sharing flags.'
                      : 'That flag belongs to another player. The organizers have been told.'}
                </p>
              )}
              {!result && challenge.max_attempts !== null && challenge.attempts_remaining !== null && (
                <span className="text-muted">{challenge.attempts_remaining} attempts left on this challenge.</span>
              )}
              {!open && <span className="text-muted">{betweenRounds ? 'Open only during a round.' : 'This challenge is closed.'}</span>}
            </div>
          </>
        )}
        <ErrorText error={submit.error} />
      </form>
      )}
    </Modal>
  )
}
