import { useEffect, useRef } from 'react'
import type { TicketMessage } from '../../api/tickets'
import { ago } from '../../lib/tickets'

/** The conversation. A player sees their own words and "Organizers"; staff see names and their own private notes. */
export function Thread({ messages, viewer }: { messages: TicketMessage[]; viewer: 'player' | 'staff' }) {
  const end = useRef<HTMLDivElement>(null)
  useEffect(() => {
    end.current?.scrollIntoView?.({ block: 'end' })
  }, [messages.length])
  return (
    <div role="log" aria-label="Conversation" className="flex min-h-0 flex-1 flex-col gap-3 overflow-y-auto px-4 py-3">
      {messages.map((m) => {
        if (m.kind === 'system') {
          return (
            <p key={m.id} className="self-center text-center text-xs text-muted">
              {viewer === 'staff' && m.author ? `${m.author} ${m.body}` : m.body}
              <span className="ml-1.5">{ago(m.created_at)}</span>
            </p>
          )
        }
        const mine = viewer === 'player' ? m.kind === 'player' : m.kind === 'staff'
        const who = m.kind === 'player' ? (viewer === 'player' ? 'You' : 'Player') : viewer === 'player' ? 'Organizers' : (m.author ?? 'Organizer')
        const note = m.internal
        return (
          <div key={m.id} className={`flex max-w-[88%] flex-col gap-1 ${mine ? 'self-end items-end' : 'self-start items-start'}`}>
            <p className="text-xs text-muted">
              {who}
              {note && <span className="ml-1.5 rounded border border-warning/50 px-1 text-[11px] font-medium text-warning">Staff only</span>}
              <span className="ml-1.5">{ago(m.created_at)}</span>
            </p>
            {/* Plain text only: a line break stays a line break, markup is shown as typed. */}
            <p className={`whitespace-pre-wrap break-words rounded-card border px-3 py-2 text-sm ${note ? 'border-warning/40 bg-warning/10' : mine ? 'border-accent/30 bg-accent/10' : 'border-line bg-line/30'}`}>{m.body}</p>
          </div>
        )
      })}
      <div ref={end} />
    </div>
  )
}
