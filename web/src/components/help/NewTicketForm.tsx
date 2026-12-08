import { useMutation, useQueryClient } from '@tanstack/react-query'
import { X } from 'lucide-react'
import { useState } from 'react'
import { useLocation } from 'react-router'
import { useEvents } from '../../api/platformHooks'
import { TICKETS_KEY } from '../../api/ticketHooks'
import { tickets, type TicketCategory } from '../../api/tickets'
import { BODY_MAX, CATEGORIES, SUBJECT_MAX, remaining, sendable } from '../../lib/tickets'
import { Button, ErrorText, Field, Input, Select, Textarea } from '../ui'
import { useToast } from '../notices/toastContext'
import type { HelpRequest } from './helpContext'

/** The event the player is looking at, when the address names one: `/e/some-event`. */
function useCurrentEvent(): { id: number; name: string } | null {
  const { pathname } = useLocation()
  const slug = /^\/e\/([^/]+)/.exec(pathname)?.[1]
  const events = useEvents().data
  const found = slug ? events?.find((e) => e.slug === slug) : undefined
  return found ? { id: found.id, name: found.name } : null
}

/** Tell the organizers about a problem. What the platform already knows (the event, the last instance) is added
 *  for the player, who only writes what they see. */
export function NewTicketForm({ preset, onDone, onCancel }: { preset: HelpRequest | null; onDone: (id: number) => void; onCancel: () => void }) {
  const here = useCurrentEvent()
  const toast = useToast()
  const client = useQueryClient()
  const [category, setCategory] = useState<TicketCategory>(preset?.category ?? 'instance')
  const [subject, setSubject] = useState(preset?.subject ?? '')
  const [body, setBody] = useState('')
  const [about, setAbout] = useState(true)
  const eventId = preset?.eventId ?? here?.id
  const eventName = preset?.eventName ?? here?.name
  const send = useMutation({
    mutationFn: () => tickets.open({ category, subject: subject.trim(), body: body.trim(), ...(about && eventId ? { event_id: eventId } : {}) }),
    onSuccess: (out) => {
      void client.invalidateQueries({ queryKey: [TICKETS_KEY] })
      if (out.existing) toast.show({ severity: 'info', title: 'Added to your open report', body: 'You already had an open report about this, so your message went into it.' })
      onDone(out.id)
    },
  })
  const ready = sendable(subject, SUBJECT_MAX) && sendable(body, BODY_MAX)
  return (
    <form
      className="flex min-h-0 flex-1 flex-col gap-3 overflow-y-auto p-4"
      onSubmit={(e) => {
        e.preventDefault()
        if (ready) send.mutate()
      }}
    >
      <Field label="What is it about?">
        <Select value={category} onChange={(e) => setCategory(e.target.value as TicketCategory)}>
          {CATEGORIES.map((c) => (
            <option key={c.value} value={c.value}>
              {c.label}
            </option>
          ))}
        </Select>
      </Field>
      <Field label="In a few words" hint={`${remaining(subject, SUBJECT_MAX)} left`}>
        <Input value={subject} maxLength={SUBJECT_MAX * 2} onChange={(e) => setSubject(e.target.value)} placeholder="My instance will not start" />
      </Field>
      <Field label="What do you see?" hint={`${remaining(body, BODY_MAX)} left`}>
        <Textarea value={body} maxLength={BODY_MAX * 2} rows={6} onChange={(e) => setBody(e.target.value)} placeholder="Say what you did and what happened. Never write a flag here." />
      </Field>
      {eventId && eventName && about && (
        <p className="flex items-center gap-2 rounded-control border border-line px-3 py-2 text-sm text-muted">
          <span className="min-w-0 flex-1 truncate">The organizers also get: {eventName}, and the state of your last instance.</span>
          <button type="button" aria-label="Do not send the event" onClick={() => setAbout(false)} className="rounded p-1 hover:text-ink">
            <X size={14} aria-hidden="true" />
          </button>
        </p>
      )}
      <ErrorText error={send.error} />
      <div className="mt-auto flex justify-end gap-2">
        <Button onClick={onCancel}>Back</Button>
        <Button type="submit" variant="primary" disabled={!ready || send.isPending}>
          {send.isPending ? 'Sending' : 'Send report'}
        </Button>
      </div>
    </form>
  )
}
