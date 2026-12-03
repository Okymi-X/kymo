import { InfoTip } from '../../components/InfoTip'
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { useState, type FormEvent } from 'react'
import { broadcasts, type BroadcastBody, type BroadcastSent } from '../../api/notices'
import { platform } from '../../api/platform'
import { ConfirmDialog } from '../../components/ConfirmDialog'
import { SeverityIcon } from '../../components/notices/SeverityIcon'
import { Empty, Loading, Panel } from '../../components/platform/bits'
import { Button, ErrorText, Field, Input, PageTitle, Select, Textarea } from '../../components/ui'
import { MESSAGE_KIND_LABEL, SEVERITY_BADGE, SEVERITY_BAR, SEVERITY_TONE, type Severity } from '../../lib/notices'
import { exactTime, timeAgo } from '../../lib/time'
import { usePageTitle } from '../../lib/usePageTitle'

const LASTS: [string, string][] = [
  ['', 'Until read'],
  ['60', '1 hour'],
  ['240', '4 hours'],
  ['1440', '1 day'],
  ['10080', '1 week'],
]

const SEVERITY_HELP: Record<Severity, string> = {
  info: 'News: the pop-up closes on its own after a few seconds; it stays in the inbox.',
  success: 'Good news: the pop-up closes on its own after a few seconds; it stays in the inbox.',
  warning: 'Needs attention: the pop-up stays on screen until each player closes it.',
  error: 'Something is wrong: the pop-up stays on screen until each player closes it, and is read out at once.',
}

const TITLE_MAX = 120
const BODY_MAX = 2000
/** Characters as the server counts them (an emoji is one), not UTF-16 units. */
const length = (text: string) => [...text].length

/** What players will see, drawn like the real banner. */
function Preview({ title, body, severity, banner }: { title: string; body: string; severity: Severity; banner: boolean }) {
  return (
    <section aria-label="Preview" className="flex flex-col gap-2">
      <p className="text-xs font-semibold uppercase tracking-wide text-muted">{banner ? 'Players see a banner on every page and a pop-up' : 'Players see a pop-up and an inbox entry'}</p>
      <div className="relative flex items-start gap-3 overflow-hidden rounded-card border border-line bg-surface py-3.5 pr-4 pl-5 shadow-[var(--shadow-lift)]">
        <span aria-hidden="true" className={`absolute inset-y-0 left-0 w-1 ${SEVERITY_BAR[severity]}`} />
        <span className={`flex size-9 shrink-0 items-center justify-center rounded-full ${SEVERITY_BADGE[severity]}`}>
          <SeverityIcon severity={severity} size={18} />
        </span>
        <div className="min-w-0 flex-1">
          <p className="text-xs font-medium text-muted">
            <span className="sr-only">{MESSAGE_KIND_LABEL[severity]}: </span>From the organizers
          </p>
          <p className="mt-0.5 leading-snug font-semibold [overflow-wrap:anywhere] text-ink">{title.trim() || 'Your title'}</p>
          {body.trim() && <p className="mt-0.5 whitespace-pre-line text-sm leading-relaxed [overflow-wrap:anywhere] text-muted">{body.trim()}</p>}
        </div>
      </div>
    </section>
  )
}

function Sent({ b, onWithdraw }: { b: BroadcastSent; onWithdraw: () => void }) {
  const gone = b.withdrawn_at !== null
  const [now] = useState(() => Date.now())
  const expired = b.expires_at !== null && b.expires_at * 1000 < now
  const percent = b.recipients > 0 ? Math.round((b.read / b.recipients) * 100) : 0
  return (
    <li className={`flex flex-col gap-2 rounded-card border border-line p-4 sm:flex-row sm:items-start sm:gap-4 ${gone ? 'opacity-60' : ''}`}>
      <div className="min-w-0 flex-1">
        <div className="flex flex-wrap items-center gap-x-3 gap-y-1 text-xs text-muted">
          <span className={`inline-flex items-center gap-1 font-medium ${SEVERITY_TONE[b.severity]}`}>
            <SeverityIcon severity={b.severity} size={14} />
            {MESSAGE_KIND_LABEL[b.severity]}
          </span>
          <span>{b.event_name ? `To ${b.event_name}` : 'To everyone'}</span>
          {b.banner && <span className="rounded-full border border-line px-2 py-0.5">Banner</span>}
          <time dateTime={new Date(b.created_at * 1000).toISOString()} title={exactTime(b.created_at)}>
            {timeAgo(b.created_at)} by {b.sender_name}
          </time>
          {gone && <span className="font-medium text-ink">Withdrawn</span>}
          {!gone && expired && <span>Expired</span>}
        </div>
        <p className="mt-1 font-medium [overflow-wrap:anywhere] text-ink">{b.title}</p>
        {b.body && <p className="mt-0.5 whitespace-pre-line text-sm [overflow-wrap:anywhere] text-muted">{b.body}</p>}
        <p className="mt-2 text-sm text-muted">
          Read by {b.read} of {b.recipients} ({percent}%)
        </p>
      </div>
      {!gone && !expired && (
        <Button variant="ghost" onClick={onWithdraw} aria-label={`Withdraw "${b.title}"`}>
          Withdraw
        </Button>
      )}
    </li>
  )
}

/** Messages from the organizers to every player or to one event: an update, a maintenance
 *  window, a reminder. */
export function Messages() {
  usePageTitle('Messages')
  const client = useQueryClient()
  const events = useQuery({ queryKey: ['admin-events'], queryFn: platform.adminEvents })
  const history = useQuery({ queryKey: ['broadcasts'], queryFn: broadcasts.list, refetchInterval: 10_000 })
  const [audience, setAudience] = useState('everyone')
  const [severity, setSeverity] = useState<Severity>('info')
  const [title, setTitle] = useState('')
  const [body, setBody] = useState('')
  const [banner, setBanner] = useState(false)
  const [lasts, setLasts] = useState('')
  const [confirm, setConfirm] = useState(false)
  const [withdrawing, setWithdrawing] = useState<BroadcastSent | null>(null)
  const [sentTo, setSentTo] = useState<number | null>(null)
  const refresh = () => void client.invalidateQueries({ queryKey: ['broadcasts'] })
  const send = useMutation({
    mutationFn: (b: BroadcastBody) => broadcasts.send(b),
    onSuccess: (out) => {
      setSentTo(out.sent)
      setTitle('')
      setBody('')
      setConfirm(false)
      refresh()
      // The Send button is disabled once the form is empty: the result takes focus instead.
      window.setTimeout(() => document.getElementById('message-sent')?.focus())
    },
  })
  const withdraw = useMutation({
    mutationFn: (id: number) => broadcasts.withdraw(id),
    onSuccess: () => {
      setWithdrawing(null)
      refresh()
      window.setTimeout(() => document.getElementById('sent')?.focus())
    },
  })
  const live = (events.data ?? []).filter((e) => !['archived'].includes(e.effective_state))
  const target = audience === 'everyone' ? 'every player on the platform' : `the players of ${live.find((e) => String(e.id) === audience)?.name ?? 'this event'}`
  const submit = (e: FormEvent) => {
    e.preventDefault()
    setSentTo(null)
    setConfirm(true)
  }
  const payload = (): BroadcastBody => ({
    title,
    body,
    severity,
    banner,
    expires_in_minutes: lasts === '' ? null : Number(lasts),
    to: audience === 'everyone' ? { kind: 'everyone' } : { kind: 'event', event_id: Number(audience) },
  })
  return (
    <div className="flex flex-col gap-6">
      <div>
        <div className="flex items-center gap-2">
          <PageTitle>Messages</PageTitle>
          <InfoTip>Tell every player, or one event, about an update, a maintenance window or a change of plan.</InfoTip>
        </div>
      </div>
      <Panel className="flex flex-col gap-4">
        <form onSubmit={submit} className="grid gap-4 lg:grid-cols-2">
          <div className="flex flex-col gap-4">
            <Field label="Send to">
              <Select value={audience} onChange={(e) => setAudience(e.target.value)}>
                <option value="everyone">Everyone on the platform</option>
                {live.map((e) => (
                  <option key={e.id} value={String(e.id)}>
                    Players of {e.name}
                  </option>
                ))}
              </Select>
            </Field>
            <Field label="Kind" hint={SEVERITY_HELP[severity]}>
              <Select value={severity} onChange={(e) => setSeverity(e.target.value as Severity)}>
                <option value="info">Information</option>
                <option value="success">Good news</option>
                <option value="warning">Important</option>
                <option value="error">Urgent</option>
              </Select>
            </Field>
            <Field label="Title" error={length(title) > TITLE_MAX ? `${length(title)} of ${TITLE_MAX} characters: shorten it.` : undefined}>
              <Input value={title} onChange={(e) => setTitle(e.target.value)} required />
            </Field>
            <Field label="Message" error={length(body) > BODY_MAX ? `${length(body)} of ${BODY_MAX} characters: shorten it.` : undefined} hint={`${length(body)} of ${BODY_MAX} characters.`}>
              <Textarea value={body} rows={4} onChange={(e) => setBody(e.target.value)} />
            </Field>
            <div className="grid gap-4 sm:grid-cols-2">
              <label className="flex items-start gap-2 text-sm">
                <input type="checkbox" checked={banner} onChange={(e) => setBanner(e.target.checked)} className="mt-0.5 size-4 accent-[var(--color-accent)]" />
                <span>
                  <span className="font-medium text-ink">Show as a banner</span>
                  <span className="block text-muted">On top of every page until each player reads it.</span>
                </span>
              </label>
              <Field label="Disappears">
                <Select value={lasts} onChange={(e) => setLasts(e.target.value)}>
                  {LASTS.map(([v, label]) => (
                    <option key={v} value={v}>
                      {label}
                    </option>
                  ))}
                </Select>
              </Field>
            </div>
            <div className="flex flex-wrap items-center gap-3">
              <Button type="submit" variant="primary" disabled={title.trim() === '' || length(title) > TITLE_MAX || length(body) > BODY_MAX || send.isPending}>
                Send
              </Button>
              {sentTo !== null && (
                <p id="message-sent" tabIndex={-1} role="status" className="text-sm text-win">
                  Sent to {sentTo} {sentTo === 1 ? 'player' : 'players'}.
                </p>
              )}
            </div>
            <ErrorText error={send.error} />
          </div>
          <Preview title={title} body={body} severity={severity} banner={banner} />
        </form>
      </Panel>

      <section aria-labelledby="sent" className="flex flex-col gap-3">
        <h2 id="sent" tabIndex={-1} className="text-lg font-semibold tracking-tight">
          Sent
        </h2>
        {history.isLoading ? (
          <Loading />
        ) : (history.data?.broadcasts ?? []).length === 0 ? (
          <Empty>No messages yet.</Empty>
        ) : (
          <ul className="flex flex-col gap-3">
            {history.data!.broadcasts.map((b) => (
              <Sent key={b.id} b={b} onWithdraw={() => setWithdrawing(b)} />
            ))}
          </ul>
        )}
        <ErrorText error={history.error ?? withdraw.error} />
      </section>

      {confirm && (
        <ConfirmDialog
          title="Send this message?"
          message={`"${title.trim()}" goes to ${target}${banner ? ' as a banner on every page' : ''}. You can withdraw it later.`}
          confirmLabel="Send"
          pending={send.isPending}
          error={send.error}
          onConfirm={() => send.mutate(payload())}
          onClose={() => setConfirm(false)}
        />
      )}
      {withdrawing && (
        <ConfirmDialog
          title="Withdraw this message?"
          message={`"${withdrawing.title}" leaves every inbox and banner it is still in.`}
          confirmLabel="Withdraw"
          danger
          pending={withdraw.isPending}
          error={withdraw.error}
          onConfirm={() => withdraw.mutate(withdrawing.id)}
          onClose={() => setWithdrawing(null)}
        />
      )}
    </div>
  )
}
