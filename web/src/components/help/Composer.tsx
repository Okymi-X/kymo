import { useState, type ReactNode } from 'react'
import { BODY_MAX, remaining, sendable } from '../../lib/tickets'
import { Button, ErrorText, Textarea } from '../ui'

interface Props {
  label: string
  placeholder: string
  send: (text: string) => Promise<unknown>
  error: unknown
  busy: boolean
  /** Extra controls beside the send button. */
  extra?: ReactNode
  buttonLabel?: string
  max?: number
}

/** A box to write in. The text stays while the request runs and clears only when it is accepted, so a failure loses nothing. */
export function Composer({ label, placeholder, send, error, busy, extra, buttonLabel = 'Send', max = BODY_MAX }: Props) {
  const [text, setText] = useState('')
  const left = remaining(text, max)
  const submit = async () => {
    if (!sendable(text, max) || busy) return
    try {
      await send(text.trim())
      setText('')
    } catch {
      /* shown below, the text is kept */
    }
  }
  return (
    <form
      className="flex flex-col gap-2 border-t border-line p-3"
      onSubmit={(e) => {
        e.preventDefault()
        void submit()
      }}
    >
      <Textarea
        aria-label={label}
        placeholder={placeholder}
        value={text}
        maxLength={max * 2}
        rows={3}
        className="min-h-20 resize-none"
        onChange={(e) => setText(e.target.value)}
        onKeyDown={(e) => {
          if ((e.metaKey || e.ctrlKey) && e.key === 'Enter') {
            e.preventDefault()
            void submit()
          }
        }}
      />
      <div className="flex flex-wrap items-center justify-between gap-2">
        <span className={`text-xs tabular-nums ${left < 100 ? 'text-warning' : 'text-muted'}`}>{left} left</span>
        <div className="flex items-center gap-2">
          {extra}
          <Button type="submit" variant="primary" disabled={!sendable(text, max) || busy}>
            {busy ? 'Sending' : buttonLabel}
          </Button>
        </div>
      </div>
      <ErrorText error={error} />
    </form>
  )
}
