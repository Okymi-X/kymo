import { useMutation, useQueryClient } from '@tanstack/react-query'
import { ArrowLeft, Plus } from 'lucide-react'
import { useEffect, useState } from 'react'
import { TICKETS_KEY, useMyTicket, useMyTickets } from '../../api/ticketHooks'
import { tickets, type PlayerTicket } from '../../api/tickets'
import { ago, categoryLabel, playerState } from '../../lib/tickets'
import { Button, ErrorText, Segmented } from '../ui'
import { Composer } from './Composer'
import { useHelp } from './helpContext'
import { NewTicketForm } from './NewTicketForm'
import { Thread } from './Thread'

type View = { kind: 'list' } | { kind: 'thread'; id: number } | { kind: 'new' }

function Row({ ticket, onOpen }: { ticket: PlayerTicket; onOpen: () => void }) {
  return (
    <li>
      <button type="button" onClick={onOpen} className="flex w-full flex-col gap-1 border-b border-line px-4 py-3 text-left transition-colors hover:bg-line/30">
        <span className="flex items-center gap-2">
          {ticket.unread && <span aria-label="New answer" className="size-2 shrink-0 rounded-full bg-accent" />}
          <span className="min-w-0 flex-1 truncate font-medium">{ticket.subject}</span>
          <span className="shrink-0 text-xs text-muted">{ago(ticket.updated_at)}</span>
        </span>
        <span className="text-xs text-muted">
          {categoryLabel(ticket.category)} · {playerState(ticket.state)}
        </span>
      </button>
    </li>
  )
}

function List({ onOpen, onNew }: { onOpen: (id: number) => void; onNew: () => void }) {
  const [history, setHistory] = useState(false)
  const [page, setPage] = useState(1)
  const list = useMyTickets(history, page, true)
  const pages = Math.max(1, Math.ceil((list.data?.total ?? 0) / (list.data?.per_page ?? 25)))
  return (
    <div className="flex min-h-0 flex-1 flex-col">
      <div className="flex items-center justify-between gap-2 border-b border-line px-4 py-3">
        <Segmented
          label="Which reports"
          value={history ? 'history' : 'active'}
          options={[
            { value: 'active', label: 'Active' },
            { value: 'history', label: 'History' },
          ]}
          onChange={(v) => {
            setHistory(v === 'history')
            setPage(1)
          }}
        />
      </div>
      <ul className="min-h-0 flex-1 overflow-y-auto" aria-label={history ? 'Resolved reports' : 'Open reports'}>
        {list.data?.items.map((t) => <Row key={t.id} ticket={t} onOpen={() => onOpen(t.id)} />)}
        {list.data && list.data.items.length === 0 && (
          <li className="px-4 py-8 text-center text-sm text-muted">{history ? 'Nothing resolved yet.' : 'No open reports. If something is wrong, tell the organizers below.'}</li>
        )}
        {list.isLoading && <li className="px-4 py-8 text-center text-sm text-muted">Loading</li>}
      </ul>
      <ErrorText error={list.error} />
      {pages > 1 && (
        <div className="flex items-center justify-between border-t border-line px-4 py-2 text-sm">
          <Button disabled={page <= 1} onClick={() => setPage(page - 1)}>
            Previous
          </Button>
          <span className="text-muted">
            {page} of {pages}
          </span>
          <Button disabled={page >= pages} onClick={() => setPage(page + 1)}>
            Next
          </Button>
        </div>
      )}
      <div className="border-t border-line p-3">
        <Button variant="primary" className="w-full" onClick={onNew}>
          <Plus size={16} aria-hidden="true" /> Report a problem
        </Button>
      </div>
    </div>
  )
}

function Conversation({ id }: { id: number }) {
  const client = useQueryClient()
  const thread = useMyTicket(id)
  const refresh = () => client.invalidateQueries({ queryKey: [TICKETS_KEY] })
  const reply = useMutation({ mutationFn: (body: string) => tickets.reply(id, body), onSuccess: refresh })
  const close = useMutation({ mutationFn: () => tickets.close(id), onSuccess: refresh })
  const reopen = useMutation({ mutationFn: () => tickets.reopen(id), onSuccess: refresh })
  // Opening a thread marks it read on the server; the badge and the list were fetched a moment earlier, so ask again.
  const readAt = thread.dataUpdatedAt
  useEffect(() => {
    if (!readAt) return
    void client.invalidateQueries({ queryKey: [TICKETS_KEY, 'unread'] })
    void client.invalidateQueries({ queryKey: [TICKETS_KEY, 'mine'] })
  }, [readAt, client])
  const t = thread.data
  if (!t) return <p className="p-4 text-sm text-muted">{thread.error ? <ErrorText error={thread.error} /> : 'Loading'}</p>
  const resolved = t.report.state === 'resolved'
  return (
    <div className="flex min-h-0 flex-1 flex-col">
      <div className="border-b border-line px-4 py-3">
        <h3 className="truncate font-medium">{t.report.subject}</h3>
        <p className="text-xs text-muted">
          {categoryLabel(t.report.category)} · {playerState(t.report.state)}
          {t.report.event_name ? ` · ${t.report.event_name}` : ''}
        </p>
      </div>
      <Thread messages={t.messages} viewer="player" />
      {resolved ? (
        <div className="flex flex-col gap-2 border-t border-line p-3 text-sm">
          <p className="text-muted">This report is resolved and kept in your history.</p>
          {t.can_reopen ? (
            <Button disabled={reopen.isPending} onClick={() => reopen.mutate()}>
              Reopen
            </Button>
          ) : (
            <p className="text-muted">It was resolved more than two days ago. Open a new report if the problem is back.</p>
          )}
          <ErrorText error={reopen.error} />
        </div>
      ) : (
        <>
          <Composer label="Your reply" placeholder="Write a reply" send={(text) => reply.mutateAsync(text)} error={reply.error} busy={reply.isPending} />
          <div className="border-t border-line px-3 py-2">
            <Button variant="ghost" className="h-9 w-full" disabled={close.isPending} onClick={() => close.mutate()}>
              It works now: close this report
            </Button>
            <ErrorText error={close.error} />
          </div>
        </>
      )}
    </div>
  )
}

/** The player's side of the drawer: their reports, one conversation, and a form for a new report. */
export function PlayerPanel() {
  const help = useHelp()
  const [view, setView] = useState<View>({ kind: 'list' })
  const request = help.request
  // A request from elsewhere (a notice link, a button) moves the drawer to that view once, while rendering.
  const [applied, setApplied] = useState<typeof request>(null)
  if (request && request !== applied) {
    setApplied(request)
    if (request.compose) setView({ kind: 'new' })
    else if (request.id) setView({ kind: 'thread', id: request.id })
  }
  useEffect(() => {
    if (request && !request.compose) help.consume()
  }, [request, help])
  const title = view.kind === 'new' ? 'Report a problem' : view.kind === 'thread' ? 'Your report' : 'Help'
  return (
    <>
      <div className="flex items-center gap-2 border-b border-line px-4 py-3">
        {view.kind !== 'list' && (
          <button type="button" aria-label="Back to my reports" onClick={() => setView({ kind: 'list' })} className="-ml-1 rounded p-1 text-muted hover:text-ink">
            <ArrowLeft size={18} aria-hidden="true" />
          </button>
        )}
        <h2 className="flex-1 text-base font-semibold">{title}</h2>
      </div>
      {view.kind === 'list' && <List onOpen={(id) => setView({ kind: 'thread', id })} onNew={() => setView({ kind: 'new' })} />}
      {view.kind === 'thread' && <Conversation id={view.id} />}
      {view.kind === 'new' && (
        <NewTicketForm
          preset={request}
          onCancel={() => {
            help.consume()
            setView({ kind: 'list' })
          }}
          onDone={(id) => {
            help.consume()
            setView({ kind: 'thread', id })
          }}
        />
      )}
    </>
  )
}
