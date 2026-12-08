import { useMutation, useQueryClient } from '@tanstack/react-query'
import { useEffect, useState } from 'react'
import { useGroups, useInbox, useSummary, TICKETS_KEY } from '../../api/ticketHooks'
import { tickets, type InboxFilter, type InboxView, type StaffTicket, type TicketCategory, type TicketGroup } from '../../api/tickets'
import { FETCH_SIZE, VIEW_SIZE, fetchPageFor, viewRange, viewRows } from '../../lib/paging'
import { useDebounced } from '../../lib/useDebounced'
import { CATEGORIES, categoryLabel, waiting } from '../../lib/tickets'
import { Pager } from '../Pager'
import { Button, ErrorText, SearchField, Segmented, Select } from '../ui'
import { Composer } from './Composer'
import { useHelp } from './helpContext'
import { StaffThread } from './StaffThread'

const BULK_SHOWN = FETCH_SIZE

function Row({ ticket, active, onOpen }: { ticket: StaffTicket; active: boolean; onOpen: () => void }) {
  return (
    <li>
      <button
        type="button"
        onClick={onOpen}
        aria-current={active ? 'true' : undefined}
        className={`flex w-full flex-col gap-1 border-b border-line px-4 py-3 text-left transition-colors hover:bg-line/30 ${active ? 'bg-line/40' : ''}`}
      >
        <span className="flex items-center gap-2">
          {ticket.state === 'open' && <span aria-label="Waiting for staff" className="size-2 shrink-0 rounded-full bg-accent" />}
          <span className="min-w-0 flex-1 truncate font-medium">{ticket.display_name || ticket.username}</span>
          <span className="shrink-0 text-xs text-muted">{waiting(ticket.last_player_at)}</span>
        </span>
        <span className="truncate text-sm">{ticket.subject}</span>
        <span className="flex flex-wrap items-center gap-x-2 text-xs text-muted">
          <span>{categoryLabel(ticket.category)}</span>
          {ticket.challenge_title && <span>{ticket.challenge_title}</span>}
          {ticket.assignee_name ? <span>{ticket.assignee_name}</span> : ticket.state !== 'resolved' && <span className="text-warning">Unassigned</span>}
          {ticket.stale && <span className="text-warning">stale</span>}
        </span>
      </button>
    </li>
  )
}

/** Many players with one problem: one banner, one answer. */
function Groups({ groups, onPick }: { groups: TicketGroup[]; onPick: (g: TicketGroup) => void }) {
  if (groups.length === 0) return null
  return (
    <ul aria-label="Problems many players share" className="flex flex-col gap-1 border-b border-line px-3 py-2">
      {groups.map((g) => (
        <li key={`${g.category}-${g.event_id}-${g.challenge_id}`} className="flex items-center gap-2 rounded-control bg-warning/10 px-3 py-1.5 text-sm">
          <span className="min-w-0 flex-1 truncate">
            {g.count} reports: {categoryLabel(g.category)}
            {g.challenge_title ? `, ${g.challenge_title}` : g.event_name ? `, ${g.event_name}` : ''}
          </span>
          <Button className="h-8" onClick={() => onPick(g)}>
            Show them
          </Button>
        </li>
      ))}
    </ul>
  )
}

/** One answer or one resolution for every report in the current problem group (up to 50). */
function Bulk({ ids, total, onClear }: { ids: number[]; total: number; onClear: () => void }) {
  const client = useQueryClient()
  const [mode, setMode] = useState<'reply' | 'resolve' | null>(null)
  const [note, setNote] = useState('')
  const done = useMutation({
    mutationFn: (args: { action: 'reply' | 'resolve'; body: string }) => tickets.bulk(ids, args.action, args.body, note),
    onSuccess: () => {
      setMode(null)
      return client.invalidateQueries({ queryKey: [TICKETS_KEY] })
    },
  })
  return (
    <div className="flex flex-col gap-2 border-b border-line px-3 py-2 text-sm">
      <div className="flex flex-wrap items-center gap-2">
        <span className="flex-1">
          One problem, {total} reports{total > BULK_SHOWN ? `, the first ${BULK_SHOWN} are handled` : ''}
        </span>
        <Button className="h-8" onClick={() => setMode(mode === 'reply' ? null : 'reply')}>
          Reply to all
        </Button>
        <Button className="h-8" onClick={() => setMode(mode === 'resolve' ? null : 'resolve')}>
          Resolve all
        </Button>
        <Button variant="ghost" className="h-8" onClick={onClear}>
          Show everything
        </Button>
      </div>
      {mode === 'reply' && (
        <Composer
          label="Answer for all"
          placeholder="One answer, sent to every player in this group"
          buttonLabel={`Send to ${ids.length}`}
          error={done.error}
          busy={done.isPending}
          send={(text) => done.mutateAsync({ action: 'reply', body: text })}
        />
      )}
      {mode === 'resolve' && (
        <div className="flex items-center gap-2">
          <input aria-label="Note for the record" className="h-9 min-w-0 flex-1 rounded-control border border-field-line bg-field px-3 text-sm" value={note} maxLength={1000} onChange={(e) => setNote(e.target.value)} placeholder="Same cause: lab host restarted" />
          <Button variant="primary" className="h-9" disabled={done.isPending} onClick={() => done.mutate({ action: 'resolve', body: '' })}>
            Resolve {ids.length}
          </Button>
        </div>
      )}
      {mode === 'resolve' && <ErrorText error={done.error} />}
      {done.data && <p role="status" className="text-xs text-muted">{done.data.done} done{done.data.skipped ? `, ${done.data.skipped} already finished` : ''}.</p>}
    </div>
  )
}

/** The organizers' side of the drawer: the inbox, and the report open beside it when the drawer is wide. */
export function StaffPanel({ expanded, openId = null }: { expanded: boolean; openId?: number | null }) {
  const help = useHelp()
  const summary = useSummary(true).data
  const groups = useGroups(true).data?.groups ?? []
  const [view, setView] = useState<InboxView>('unassigned')
  const [text, setText] = useState('')
  const [category, setCategory] = useState<TicketCategory | ''>('')
  const [grouped, setGrouped] = useState<{ event: number | null; challenge: number | null } | null>(null)
  const [viewPage, setViewPage] = useState(1)
  const [selected, setSelected] = useState<number | null>(openId)
  const q = useDebounced(text)
  const filter: InboxFilter = { view, q, category, event: grouped?.event ?? null, challenge: grouped?.challenge ?? null }
  const fetchPage = fetchPageFor(viewPage)
  const inbox = useInbox(filter, fetchPage, true)
  const total = inbox.data?.total ?? 0
  const rows = inbox.data ? viewRows(inbox.data.items, inbox.data.page, viewPage) : []
  const range = viewRange(total, viewPage)
  const request = help.request
  const [applied, setApplied] = useState<typeof request>(null)
  if (request?.id && request !== applied) {
    setApplied(request)
    setSelected(request.id)
  }
  useEffect(() => {
    if (request?.id) help.consume()
  }, [request, help])
  const reset = () => setViewPage(1)
  const counts: Record<InboxView, string> = {
    mine: `Mine${summary ? ` ${summary.mine}` : ''}`,
    unassigned: `Unassigned${summary ? ` ${summary.unassigned}` : ''}`,
    all: `All${summary ? ` ${summary.active}` : ''}`,
    escalated: `Admins${summary ? ` ${summary.escalated}` : ''}`,
    history: 'History',
  }
  const showList = expanded || selected === null
  const showThread = expanded || selected !== null
  return (
    <>
      <div className="flex min-h-0 flex-1">
        {showList && (
          <section aria-label="Inbox" className={`flex min-h-0 flex-col ${expanded ? 'w-[22rem] shrink-0 border-r border-line' : 'flex-1'}`}>
            <div className="flex flex-col gap-2 border-b border-line px-3 py-3">
              <Segmented
                label="Which reports"
                value={view}
                options={(['mine', 'unassigned', 'all', 'escalated', 'history'] as InboxView[]).map((v) => ({ value: v, label: counts[v] }))}
                onChange={(v) => {
                  setView(v)
                  reset()
                }}
              />
              <div className="flex gap-2">
                <SearchField
                  label="Search reports"
                  className="min-w-0 flex-1"
                  placeholder="Player or subject"
                  value={text}
                  maxLength={100}
                  onChange={(e) => {
                    setText(e.target.value)
                    reset()
                  }}
                />
                <Select
                  aria-label="Category"
                  value={category}
                  onChange={(e) => {
                    setCategory(e.target.value as TicketCategory | '')
                    reset()
                  }}
                  className="w-32"
                >
                  <option value="">Any</option>
                  {CATEGORIES.map((c) => (
                    <option key={c.value} value={c.value}>
                      {c.value}
                    </option>
                  ))}
                </Select>
              </div>
            </div>
            {view !== 'history' && !grouped && (
              <Groups
                groups={groups}
                onPick={(g) => {
                  setCategory(g.category)
                  setGrouped({ event: g.event_id, challenge: g.challenge_id })
                  setView('all')
                  reset()
                }}
              />
            )}
            {grouped && inbox.data && view !== 'history' && (
              <Bulk
                ids={inbox.data.items.map((t) => t.id)}
                total={total}
                onClear={() => {
                  setGrouped(null)
                  setCategory('')
                  reset()
                }}
              />
            )}
            <ul className="min-h-0 flex-1 overflow-y-auto" aria-label="Reports">
              {rows.map((t) => (
                <Row key={t.id} ticket={t} active={t.id === selected} onOpen={() => setSelected(t.id)} />
              ))}
              {inbox.data && total === 0 && <li className="px-4 py-8 text-center text-sm text-muted">{view === 'history' ? 'Nothing resolved yet.' : 'Nothing waiting. Quiet is good.'}</li>}
              {inbox.isLoading && <li className="px-4 py-8 text-center text-sm text-muted">Loading</li>}
            </ul>
            <div className="px-3">
              <ErrorText error={inbox.error} />
              <Pager page={viewPage} pages={range.pages} from={range.from} to={range.to} total={total} onChange={setViewPage} noun="reports" />
            </div>
          </section>
        )}
        {showThread && (
          <section aria-label="Report" className="flex min-h-0 min-w-0 flex-1 flex-col">
            {selected !== null ? (
              <StaffThread key={selected} id={selected} showBack={!expanded} onBack={() => setSelected(null)} />
            ) : (
              <p className="m-auto px-6 text-center text-sm text-muted">Pick a report to read it. Take it first so nobody answers twice.</p>
            )}
          </section>
        )}
      </div>
      <p className="sr-only" aria-live="polite">
        {total} reports in this list, page size {VIEW_SIZE}
      </p>
    </>
  )
}
