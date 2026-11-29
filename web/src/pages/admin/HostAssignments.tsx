import { useMemo, useState } from 'react'
import type { EventLabHosts } from '../../api/platformTypes'
import { ErrorText, Input, Select } from '../../components/ui'

type Assignment = EventLabHosts['assignments'][number]

/** Who is on which lab host, built for a few hundred rows: a count per host that doubles as a
 *  filter, a search by name, and one small select per row to move someone. The list scrolls inside
 *  a box of fixed height, so two hundred players do not make the page any taller. */
export function HostAssignments({
  assignments,
  hosts,
  pending,
  error,
  onMove,
}: {
  assignments: Assignment[]
  hosts: { id: number; name: string }[]
  pending: boolean
  error: unknown
  onMove: (scorer: string, host: number) => void
}) {
  const [needle, setNeedle] = useState('')
  const [only, setOnly] = useState<number | null>(null)
  const names = useMemo(() => new Map(hosts.map((h) => [h.id, h.name])), [hosts])
  const counts = useMemo(() => {
    const c = new Map<number, number>()
    for (const a of assignments) c.set(a.lab_host_id, (c.get(a.lab_host_id) ?? 0) + 1)
    return c
  }, [assignments])
  const shown = useMemo(() => {
    const q = needle.trim().toLowerCase()
    return assignments
      .filter((a) => (only === null || a.lab_host_id === only) && (q === '' || a.name.toLowerCase().includes(q)))
      .sort((a, b) => a.name.localeCompare(b.name, undefined, { sensitivity: 'base' }))
  }, [assignments, needle, only])
  return (
    <div className="mt-2 flex flex-col gap-3">
      <div className="flex flex-wrap items-center gap-2">
        {hosts.map((h) => {
          const on = only === h.id
          return (
            <button
              key={h.id}
              type="button"
              aria-pressed={on}
              onClick={() => setOnly(on ? null : h.id)}
              className={`rounded-full border px-2.5 py-1 text-xs font-medium transition-colors ${on ? 'border-accent bg-accent/10 text-ink' : 'border-line text-muted hover:text-ink'}`}
            >
              {h.name}
              <span className="ml-1.5 rounded-full bg-line/70 px-1.5 py-0.5 font-mono text-[11px] tabular-nums text-ink">{counts.get(h.id) ?? 0}</span>
            </button>
          )
        })}
        <Input
          value={needle}
          onChange={(e) => setNeedle(e.target.value)}
          placeholder="Search by name"
          aria-label="Search players and teams"
          className="ml-auto h-8 w-48 text-sm"
          autoComplete="off"
        />
      </div>
      {shown.length === 0 ? (
        <p className="text-sm text-muted">Nobody matches.</p>
      ) : (
        <ul tabIndex={0} aria-label="Players and teams by lab host" className="max-h-72 divide-y divide-line overflow-y-auto rounded-control border border-line">
          {shown.map((a) => (
            <li key={a.scorer} data-assign-row className="flex items-center gap-2 px-3 py-1.5 text-sm">
              <span className="min-w-0 flex-1 truncate font-medium">{a.name}</span>
              {!a.used && (
                <span className="size-1.5 shrink-0 rounded-full bg-muted/60" title="Has not used this lab host yet">
                  <span className="sr-only">not used yet</span>
                </span>
              )}
              <Select
                className="h-8 w-44 text-xs"
                aria-label={`Lab host of ${a.name}`}
                value={a.lab_host_id}
                disabled={pending}
                onChange={(e) => onMove(a.scorer, Number(e.target.value))}
              >
                {hosts.map((h) => (
                  <option key={h.id} value={h.id}>
                    {names.get(h.id)}
                  </option>
                ))}
              </Select>
            </li>
          ))}
        </ul>
      )}
      {shown.length !== assignments.length && (
        <p className="text-xs text-muted" aria-live="polite">
          Showing {shown.length} of {assignments.length}
        </p>
      )}
      <ErrorText error={error} />
    </div>
  )
}
