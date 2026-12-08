import { useMutation, useQueryClient } from '@tanstack/react-query'
import { ArrowLeft } from 'lucide-react'
import { useState } from 'react'
import { useWho } from '../../api/client'
import { useMyPermissions } from '../../api/platformHooks'
import { TICKETS_KEY, useStaffTicket } from '../../api/ticketHooks'
import { tickets } from '../../api/tickets'
import { NOTE_MAX, ago, categoryLabel, remaining } from '../../lib/tickets'
import { Button, ErrorText, Input } from '../ui'
import { Composer } from './Composer'
import { Thread } from './Thread'

/** One report for the organizers: who wrote, what the platform knew, the conversation, and what to do about it. */
export function StaffThread({ id, onBack, showBack }: { id: number; onBack: () => void; showBack: boolean }) {
  const client = useQueryClient()
  const me = useWho()?.id ?? null
  const admin = useMyPermissions().data?.permissions.includes('manage_settings') ?? false
  const thread = useStaffTicket(id)
  const [internal, setInternal] = useState(false)
  const [confirmed, setConfirmed] = useState(false)
  const [ask, setAsk] = useState(false)
  const [resolving, setResolving] = useState(false)
  const [note, setNote] = useState('')
  const [forwarding, setForwarding] = useState(false)
  const [why, setWhy] = useState('')
  const refresh = () => client.invalidateQueries({ queryKey: [TICKETS_KEY] })
  const reply = useMutation({ mutationFn: (body: string) => tickets.staffReply(id, body, internal), onSuccess: refresh })
  const take = useMutation({ mutationFn: () => tickets.take(id), onSuccess: refresh, onError: refresh })
  const release = useMutation({ mutationFn: () => tickets.release(id), onSuccess: refresh })
  const resolve = useMutation({
    mutationFn: () => tickets.resolve(id, note.trim()),
    onSuccess: () => {
      setResolving(false)
      setNote('')
      return refresh()
    },
  })
  const escalate = useMutation({
    mutationFn: () => tickets.escalate(id, why.trim()),
    onSuccess: () => {
      setForwarding(false)
      setWhy('')
      return refresh()
    },
    onError: refresh,
  })
  const reopen = useMutation({ mutationFn: () => tickets.staffReopen(id), onSuccess: refresh })
  const data = thread.data
  if (!data) return <div className="p-4 text-sm text-muted">{thread.error ? <ErrorText error={thread.error} /> : 'Loading'}</div>
  const t = data.report
  const resolved = t.state === 'resolved'
  const mine = me !== null && t.assignee_id === me
  // Forwarded to the admins: everyone can read it, only an admin can act on it.
  const withAdmins = t.escalated_at !== null && !resolved
  const locked = withAdmins && !admin
  const elsewhere = t.assignee_id !== null && !mine
  const canTake = !resolved && !locked && !mine && (t.assignee_id === null || t.stale)
  const canForward = !admin && !resolved && !withAdmins && (t.assignee_id === null || mine)
  const player = t.display_name || t.username
  const last = t.context.instance
  return (
    <div className="flex min-h-0 flex-1 flex-col">
      <div className="flex flex-col gap-1 border-b border-line px-4 py-3">
        <div className="flex items-center gap-2">
          {showBack && (
            <button type="button" aria-label="Back to the inbox" onClick={onBack} className="-ml-1 rounded p-1 text-muted hover:text-ink">
              <ArrowLeft size={18} aria-hidden="true" />
            </button>
          )}
          <h3 className="min-w-0 flex-1 truncate font-medium">{t.subject}</h3>
          <span className="shrink-0 text-xs text-muted">#{t.id}</span>
        </div>
        <p className="text-xs text-muted">
          {player} ({t.username}) · {categoryLabel(t.category)}
          {t.event_name ? ` · ${t.event_name}` : ''}
          {t.challenge_title ? ` · ${t.challenge_title}` : ''}
        </p>
        <p className="text-xs">
          {resolved ? (
            <span className="text-muted">Resolved {t.resolved_at ? ago(t.resolved_at) : ''}</span>
          ) : withAdmins ? (
            <span className="text-warning">
              With the admins, forwarded by {t.escalated_by_name ?? 'a colleague'} {ago(t.escalated_at ?? 0)}
              {t.assignee_id !== null && <span className="ml-1.5 text-muted">{mine ? 'You have this' : `Taken by ${t.assignee_name ?? 'someone'}`}</span>}
            </span>
          ) : t.assignee_id === null ? (
            <span className="text-warning">Unassigned</span>
          ) : (
            <span className="text-muted">
              {mine ? 'You have this' : `Taken by ${t.assignee_name ?? 'someone'}`}
              {t.stale && <span className="ml-1.5 text-warning">no answer for a while: anyone may take it</span>}
            </span>
          )}
        </p>
        {last && (
          <p className="mt-1 rounded-control border border-line px-3 py-2 text-xs text-muted">
            Last instance: {last.challenge}, {last.state}, started {ago(last.started_at)}
            {last.stopped_at ? `, stopped ${ago(last.stopped_at)}` : ''}
          </p>
        )}
      </div>
      <Thread messages={data.messages} viewer="staff" />
      <div className="flex flex-wrap items-center gap-2 border-t border-line px-3 py-2">
        {canTake && (
          <Button variant="primary" className="h-9" disabled={take.isPending} onClick={() => take.mutate()}>
            {t.stale ? 'Take over' : 'Take it'}
          </Button>
        )}
        {mine && !resolved && !locked && (
          <Button className="h-9" disabled={release.isPending} onClick={() => release.mutate()}>
            Release
          </Button>
        )}
        {canForward && (
          <Button className="h-9" onClick={() => setForwarding((v) => !v)} aria-expanded={forwarding}>
            Forward to admin
          </Button>
        )}
        {!resolved && !locked && (
          <Button className="h-9" onClick={() => setResolving((v) => !v)} aria-expanded={resolving}>
            Resolve
          </Button>
        )}
        {resolved && !(t.escalated_at !== null && !admin) && (
          <Button className="h-9" disabled={reopen.isPending} onClick={() => reopen.mutate()}>
            Reopen
          </Button>
        )}
      </div>
      <div className="px-3">
        <ErrorText error={take.error ?? release.error ?? reopen.error} />
      </div>
      {locked && (
        <p className="border-t border-line px-4 py-3 text-sm text-muted">An admin will answer this report. You can read it, but not reply to it.</p>
      )}
      {forwarding && canForward && (
        <form
          className="flex flex-col gap-2 border-t border-line p-3"
          onSubmit={(e) => {
            e.preventDefault()
            escalate.mutate()
          }}
        >
          <label className="text-sm font-medium" htmlFor={`why-${id}`}>
            What should the admin know? <span className="font-normal text-muted">({remaining(why, NOTE_MAX)} left)</span>
          </label>
          <Input id={`why-${id}`} value={why} maxLength={NOTE_MAX * 2} onChange={(e) => setWhy(e.target.value)} placeholder="Needs the lab host restarted" />
          <p className="text-xs text-muted">The report leaves your list. Only admins can answer it after this, and the player is not told.</p>
          <div className="flex justify-end gap-2">
            <Button onClick={() => setForwarding(false)}>Cancel</Button>
            <Button type="submit" variant="primary" disabled={escalate.isPending}>
              Forward this report
            </Button>
          </div>
          <ErrorText error={escalate.error} />
        </form>
      )}
      {resolving && !resolved && !locked && (
        <form
          className="flex flex-col gap-2 border-t border-line p-3"
          onSubmit={(e) => {
            e.preventDefault()
            resolve.mutate()
          }}
        >
          <label className="text-sm font-medium" htmlFor={`note-${id}`}>
            One line for the record <span className="font-normal text-muted">({remaining(note, NOTE_MAX)} left)</span>
          </label>
          <Input id={`note-${id}`} value={note} maxLength={NOTE_MAX * 2} onChange={(e) => setNote(e.target.value)} placeholder="Lab host restarted" />
          <div className="flex justify-end gap-2">
            <Button onClick={() => setResolving(false)}>Cancel</Button>
            <Button type="submit" variant="primary" disabled={resolve.isPending}>
              Resolve this report
            </Button>
          </div>
          <ErrorText error={resolve.error} />
        </form>
      )}
      {!resolved && !locked && (
        <>
          {ask && elsewhere && !internal && !confirmed && (
            <div role="alert" className="flex items-center gap-2 border-t border-line bg-warning/10 px-3 py-2 text-sm">
              <span className="flex-1">{t.assignee_name ?? 'Someone'} has this report. Answer anyway?</span>
              <Button
                className="h-8"
                onClick={() => {
                  setConfirmed(true)
                  setAsk(false)
                }}
              >
                Answer anyway
              </Button>
            </div>
          )}
          <Composer
            label={internal ? 'Staff only note' : 'Reply to the player'}
            placeholder={internal ? 'Only staff can read this' : 'Write the answer the player will read'}
            buttonLabel={internal ? 'Add note' : 'Send reply'}
            error={reply.error}
            busy={reply.isPending}
            send={async (text) => {
              if (elsewhere && !internal && !confirmed) {
                setAsk(true)
                throw new Error('confirm first')
              }
              await reply.mutateAsync(text)
            }}
            extra={
              <label className="flex items-center gap-1.5 text-sm text-muted">
                <input type="checkbox" checked={internal} onChange={(e) => setInternal(e.target.checked)} />
                Staff only
              </label>
            }
          />
        </>
      )}
    </div>
  )
}
