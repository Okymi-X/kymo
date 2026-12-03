import { InfoTip } from '../../../components/InfoTip'
import type { ReactNode } from 'react'
import { Button, Field, Input } from '../../../components/ui'

export function Section({ title, help, children }: { title: string; help?: ReactNode; children: ReactNode }) {
  return (
    <section className="flex flex-col gap-4 border-t border-line pt-5 first:border-t-0 first:pt-0">
      <h3 className="flex items-center gap-1 text-xs font-semibold uppercase tracking-wide text-muted">
        {title}
        {help && <InfoTip>{help}</InfoTip>}
      </h3>
      {children}
    </section>
  )
}

export function Num({ label, value, onChange, error, hint, info, min = 0 }: { label: string; value: string; onChange: (v: string) => void; error?: string; hint?: ReactNode; info?: ReactNode; min?: number }) {
  return (
    <Field label={label} error={error} hint={hint} info={info}>
      <Input type="number" min={min} value={value} onChange={(e) => onChange(e.target.value)} aria-invalid={error ? true : undefined} className="font-mono" />
    </Field>
  )
}

/** A date and time with a clear button, so an optional limit can be taken away again. */
export function When({ label, value, onChange, error, hint, info }: { label: string; value: string; onChange: (v: string) => void; error?: string; hint?: ReactNode; info?: ReactNode }) {
  return (
    <Field label={label} error={error} hint={hint} info={info}>
      <span className="flex gap-2">
        <Input type="datetime-local" value={value} onChange={(e) => onChange(e.target.value)} aria-invalid={error ? true : undefined} className="min-w-0 flex-1" />
        {value && (
          <Button variant="ghost" onClick={() => onChange('')} aria-label={`Clear ${label.toLowerCase()}`}>
            Clear
          </Button>
        )}
      </span>
    </Field>
  )
}
