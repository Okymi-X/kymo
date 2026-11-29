import { useEffect, useMemo, useRef, useState } from 'react'
import { useMutation, useQueryClient } from '@tanstack/react-query'
import { Link } from 'react-router'
import { NOTICES_KEY, notices, useInbox } from '../api/notices'
import { useEvents } from '../api/platformHooks'
import { Empty, Loading, useNow } from '../components/platform/bits'
import { SeverityTag } from '../components/notices/SeverityIcon'
import { Button, ErrorText, Field, PageTitle, Select } from '../components/ui'
import { SEVERITIES, SEVERITY_LABEL, filterNotices, groupNotices, type Notice, type NoticeFilter, type Severity } from '../lib/notices'
import { exactTime, timeAgo } from '../lib/time'
import { usePageTitle } from '../lib/usePageTitle'

function NoticeItem({ n, onRead, onDismiss, busy }: { n: Notice; onRead: () => void; onDismiss: () => void; busy: boolean }) {
  const unread = n.read_at === null
  return (
    <li data-notice={n.id} className={`flex flex-col gap-2 rounded-card border p-4 sm:flex-row sm:items-start sm:gap-4 ${unread ? 'border-field-line bg-surface' : 'border-line bg-surface/60'}`}>
      <div className="min-w-0 flex-1">
        <div className="flex flex-wrap items-center gap-x-3 gap-y-1">
          <SeverityTag severity={n.severity} />
          {unread && <span className="rounded-full border border-line px-2 py-0.5 text-xs font-medium text-ink">Unread</span>}
          <time dateTime={new Date(n.created_at * 1000).toISOString()} title={exactTime(n.created_at)} className="text-xs text-muted">
            {timeAgo(n.created_at)}
          </time>
        </div>
        <p className={`mt-1 ${unread ? 'font-semibold' : 'font-medium'} [overflow-wrap:anywhere] text-ink`}>{n.title}</p>
        {n.body && <p className="mt-0.5 whitespace-pre-line text-sm [overflow-wrap:anywhere] text-muted">{n.body}</p>}
        {n.link && n.action && (
          <Link to={n.link} onClick={unread ? onRead : undefined} className="mt-2 inline-flex text-sm font-medium text-accent hover:underline">
            {n.action}
          </Link>
        )}
      </div>
      <div className="flex shrink-0 gap-2">
        {unread && (
          <Button onClick={busy ? undefined : onRead} aria-disabled={busy} aria-label={`Mark "${n.title}" as read`}>
            Mark read
          </Button>
        )}
        <Button variant="ghost" data-remove onClick={busy ? undefined : onDismiss} aria-disabled={busy} aria-label={`Remove "${n.title}"`}>
          Remove
        </Button>
      </div>
    </li>
  )
}

export function Notifications() {
  usePageTitle('Notifications')
  const inbox = useInbox()
  const events = useEvents().data
  const client = useQueryClient()
  const now = useNow(60_000)
  const [filter, setFilter] = useState<NoticeFilter>({ severity: 'all', eventId: 'all' })
  const refresh = () => void client.invalidateQueries({ queryKey: NOTICES_KEY })
  const read = useMutation({ mutationFn: notices.read, onSettled: refresh })
  const dismiss = useMutation({ mutationFn: notices.dismiss, onSettled: refresh })
  const readAll = useMutation({ mutationFn: notices.readAll, onSettled: refresh })
  const list = useMemo(() => inbox.data?.notices ?? [], [inbox.data])
  const eventIds = useMemo(() => [...new Set(list.map((n) => n.event_id).filter((id): id is number => id !== null))], [list])
  const eventName = (id: number) => events?.find((e) => e.id === id)?.name ?? `Event ${id}`
  const groups = groupNotices(filterNotices(list, filter), now)
  const unread = inbox.data?.unread ?? 0
  const busy = read.isPending || dismiss.isPending
  // The control that was used goes away (Mark read) or takes its item with it (Remove): focus
  // moves to what comes next instead of falling back to the top of the page.
  const focusAfter = useRef<string | null>(null)
  useEffect(() => {
    const target = focusAfter.current
    if (!target || read.isPending || dismiss.isPending || readAll.isPending) return
    focusAfter.current = null
    ;(document.querySelector<HTMLElement>(target) ?? document.getElementById('notice-status'))?.focus()
  }, [list, read.isPending, dismiss.isPending, readAll.isPending])
  const shownIds = groups.flatMap((g) => g.items.map((n) => n.id))
  const onRead = (id: number) => {
    focusAfter.current = `[data-notice="${id}"] [data-remove]`
    read.mutate(id)
  }
  const onDismiss = (id: number) => {
    const at = shownIds.indexOf(id)
    const next = shownIds[at + 1] ?? shownIds[at - 1]
    focusAfter.current = next === undefined ? '#notice-status' : `[data-notice="${next}"] button`
    dismiss.mutate(id)
  }

  return (
    <div className="flex flex-col gap-6">
      <PageTitle>Notifications</PageTitle>
      <div className="flex flex-col gap-3 sm:flex-row sm:items-end">
        <Field label="Severity">
          <Select value={filter.severity} onChange={(e) => setFilter((f) => ({ ...f, severity: e.target.value as Severity | 'all' }))}>
            <option value="all">All</option>
            {SEVERITIES.map((s) => (
              <option key={s} value={s}>
                {SEVERITY_LABEL[s]}
              </option>
            ))}
          </Select>
        </Field>
        <Field label="Event">
          <Select
            value={String(filter.eventId)}
            onChange={(e) => setFilter((f) => ({ ...f, eventId: e.target.value === 'all' ? 'all' : Number(e.target.value) }))}
          >
            <option value="all">All events</option>
            {eventIds.map((id) => (
              <option key={id} value={id}>
                {eventName(id)}
              </option>
            ))}
          </Select>
        </Field>
        <div className="flex-1" />
        <Button
          onClick={() => {
            focusAfter.current = '#notice-status'
            readAll.mutate()
          }}
          disabled={unread === 0 || readAll.isPending}
        >
          Mark all read
        </Button>
      </div>
      <p id="notice-status" tabIndex={-1} className="text-sm text-muted" aria-live="polite">
        {unread === 0 ? 'Nothing unread.' : `${unread} unread.`}
      </p>
      <ErrorText error={inbox.error ?? read.error ?? dismiss.error ?? readAll.error} />
      {inbox.isPending ? (
        <Loading />
      ) : groups.length === 0 ? (
        <Empty>{list.length === 0 ? 'No notifications yet. Event news, team changes and results will show up here.' : 'No notification matches these filters.'}</Empty>
      ) : (
        groups.map((g) => (
          <section key={g.key} aria-labelledby={`group-${g.key}`} className="flex flex-col gap-2">
            <h2 id={`group-${g.key}`} className="text-sm font-semibold text-muted">
              {g.label}
            </h2>
            <ul className="flex flex-col gap-2">
              {g.items.map((n) => (
                <NoticeItem key={n.id} n={n} busy={busy} onRead={() => onRead(n.id)} onDismiss={() => onDismiss(n.id)} />
              ))}
            </ul>
          </section>
        ))
      )}
    </div>
  )
}
