import { useQuery } from '@tanstack/react-query'
import { useState, type ReactNode } from 'react'
import { useSearchParams } from 'react-router'
import { platform } from '../../api/platform'
import type { HealthHistory, MonitorLab } from '../../api/platformTypes'
import { bucketLabel } from '../../lib/monitorCharts'
import { gauges, rows, runs, RANGES } from '../../lib/labHealth'
import { TimePlot } from '../charts/TimePlot'
import { LoadMeter } from '../platform/LoadMeter'
import { Empty, Loading, Panel } from '../platform/bits'
import { ErrorText, Select } from '../ui'

const LINES = [
  { key: 'fullness', label: 'Fullness', color: 'var(--color-accent)' },
  { key: 'memory', label: 'Memory', color: 'var(--color-ink)' },
  { key: 'cpu', label: 'CPU', color: 'var(--color-muted)' },
  { key: 'disk', label: 'Disk', color: 'var(--color-warning)' },
] as const

const MARKER_TEXT: Record<HealthHistory['markers'][number]['kind'], string> = {
  guard_on: 'Guard on',
  guard_off: 'Guard off',
  down: 'Down',
  up: 'Back',
}

/** Every lab host's fullness now, and one host's history with its guard and critical lines. */
export function LabHostsTab() {
  const [params, setParams] = useSearchParams()
  const labs = useQuery({ queryKey: ['monitor-labs'], queryFn: platform.monitorLabs, refetchInterval: 30_000 })
  const [range, setRange] = useState<(typeof RANGES)[number]['id']>('6h')
  const list = labs.data?.labs ?? []
  const asked = Number(params.get('host'))
  const chosen = list.find((l) => l.id === asked) ?? list[0]
  const secs = RANGES.find((r) => r.id === range)?.secs ?? 6 * 3600
  const history = useQuery({
    queryKey: ['lab-health', chosen?.id, range],
    queryFn: () => {
      const to = Math.floor(Date.now() / 1000)
      return platform.labHealthHistory(chosen?.id ?? 0, to - secs, to)
    },
    enabled: chosen !== undefined,
    refetchInterval: 30_000,
  })
  if (labs.isPending) return <Loading />
  if (labs.error) return <ErrorText error={labs.error} />
  if (list.length === 0) return <Empty>No lab host yet.</Empty>
  return (
    <div className="flex flex-col gap-4">
      <ul className="grid gap-3 sm:grid-cols-2 lg:grid-cols-3" aria-label="Lab hosts">
        {list.map((l) => (
          <li key={l.id}>
            <HostCard lab={l} active={l.id === chosen?.id} onPick={() => setParams((p) => ({ ...Object.fromEntries(p), host: String(l.id) }))} />
          </li>
        ))}
      </ul>
      {chosen && (
        <Panel className="flex flex-col gap-3">
          <div className="flex flex-wrap items-center gap-3">
            <h3 className="flex-1 text-sm font-semibold">{chosen.name} over time</h3>
            <Select aria-label="Range" className="w-36" value={range} onChange={(e) => setRange(e.target.value as typeof range)}>
              {RANGES.map((r) => (
                <option key={r.id} value={r.id}>
                  {r.label}
                </option>
              ))}
            </Select>
          </div>
          {history.isPending ? <Loading /> : history.error ? <ErrorText error={history.error} /> : history.data && <HistoryChart h={history.data} />}
        </Panel>
      )}
    </div>
  )
}

function HostCard({ lab, active, onPick }: { lab: MonitorLab; active: boolean; onPick: () => void }) {
  const h = lab.health
  const down = lab.last_error !== null
  return (
    <button
      type="button"
      onClick={onPick}
      aria-pressed={active}
      className={`flex w-full flex-col gap-2 rounded-card border bg-surface p-4 text-left ${active ? 'border-accent' : 'border-line'} hover:bg-line/30`}
    >
      <span className="flex items-center gap-2">
        <span className="flex-1 truncate font-medium">{lab.name}</span>
        {down && <span className="text-xs font-medium text-danger">down</span>}
        {!down && h.guard_active && <span className="text-xs font-medium text-danger">at its guard</span>}
        {!lab.settings.placement_enabled && <span className="text-xs text-warning">draining</span>}
      </span>
      {gauges(h).map((g) => (
        <span key={g.label} className="flex items-center justify-between gap-3 text-xs">
          <span className="text-muted">{g.label}</span>
          {g.value === null ? <span className="text-muted">unknown</span> : <LoadMeter percent={g.value} threshold={lab.settings.guard_pct ?? undefined} label={`${lab.name} ${g.label.toLowerCase()}`} />}
        </span>
      ))}
      <span className="text-xs text-muted">
        {h.running ?? 0} running{h.starting ? `, ${h.starting} starting` : ''}
        {h.max_instances ? ` of ${h.max_instances}` : ''}
        {h.estimated ? ' · fullness estimated from the instance count' : ''}
      </span>
    </button>
  )
}

function HistoryChart({ h }: { h: HealthHistory }) {
  const data = rows(h.points)
  if (data.length === 0) return <Empty>No samples in this range yet. A sample is taken every 30 seconds.</Empty>
  const step = h.step === 0 ? 30 : h.step
  const times = data.map((d) => d.at)
  const index = (at: number) => {
    let best = 0
    times.forEach((t, i) => {
      if (Math.abs(t - at) < Math.abs(times[best] - at)) best = i
    })
    return best
  }
  const tip = (i: number): ReactNode => (
    <div className="flex flex-col gap-0.5">
      <span className="font-medium">{bucketLabel(data[i].at, step)}</span>
      {!data[i].reachable && <span className="text-danger">not answering</span>}
      {LINES.map((l) => (
        <span key={l.key} className="flex justify-between gap-4">
          <span className="text-muted">{l.label}</span>
          <span className="font-mono tabular-nums">{data[i][l.key] === null ? '-' : `${data[i][l.key]}%`}</span>
        </span>
      ))}
      <span className="flex justify-between gap-4">
        <span className="text-muted">Running</span>
        <span className="font-mono tabular-nums">{data[i].running ?? '-'}</span>
      </span>
    </div>
  )
  return (
    <div className="flex flex-col gap-2">
      <TimePlot
        label={`${h.name}: fullness, memory, CPU and disk in percent, guard at ${h.guard_pct ?? 'off'}, critical at ${h.alert_critical_pct}`}
        times={times}
        step={step}
        top={100}
        tooltip={tip}
        marks={(c) =>
          LINES.flatMap((l) =>
            runs(data.map((d) => d[l.key])).map((run, k) => (
              <polyline key={`${l.key}-${k}`} fill="none" stroke={l.color} strokeWidth="1.75" strokeLinejoin="round" strokeLinecap="round" points={run.map((p) => `${c.x(p.i)},${c.y(p.v)}`).join(' ')} />
            )),
          )
        }
        overlay={(c) => (
          <>
            {h.guard_pct !== null && <line x1={c.x(0) - c.cell / 2} x2={c.x(times.length - 1) + c.cell / 2} y1={c.y(h.guard_pct)} y2={c.y(h.guard_pct)} stroke="var(--color-warning)" strokeDasharray="4 3" />}
            <line x1={c.x(0) - c.cell / 2} x2={c.x(times.length - 1) + c.cell / 2} y1={c.y(h.alert_critical_pct)} y2={c.y(h.alert_critical_pct)} stroke="var(--color-danger)" strokeDasharray="4 3" />
            {h.markers.map((m) => (
              <line key={`${m.kind}-${m.at}`} x1={c.x(index(m.at))} x2={c.x(index(m.at))} y1={c.y(100)} y2={c.bottom} stroke={m.kind === 'down' || m.kind === 'guard_on' ? 'var(--color-danger)' : 'var(--color-muted)'} strokeWidth="1">
                <title>{`${MARKER_TEXT[m.kind]} at ${bucketLabel(m.at, step)}`}</title>
              </line>
            ))}
          </>
        )}
      />
      <p className="flex flex-wrap gap-x-4 gap-y-1 text-xs text-muted">
        {LINES.map((l) => (
          <span key={l.key} className="flex items-center gap-1.5">
            <span className="inline-block h-0.5 w-4" style={{ background: l.color }} aria-hidden="true" />
            {l.label}
          </span>
        ))}
        <span>Dashed: guard (amber) and critical (red). Vertical lines: the guard switching and downtime.</span>
      </p>
    </div>
  )
}
