import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { ArrowDown, ArrowUp } from 'lucide-react'
import { useState } from 'react'
import { Link } from 'react-router'
import { platform } from '../../api/platform'
import type { EventHost, EventInfo, EventLabHostsBody, InstanceMode } from '../../api/platformTypes'
import { Loading, Panel, Toggle } from '../../components/platform/bits'
import { Button, ErrorText, Field, Input, Select } from '../../components/ui'
import { LoadMeter } from '../../components/platform/LoadMeter'
import { MODE_LABEL, SPREAD_HINT, SPREAD_LABEL, move, spreadOf, toggle, type Spread } from '../../lib/labPool'

/** The event's lab hosts, how players are spread over them, and whether instances are shared. */
export function LabPoolPanel({ event, several }: { event: EventInfo; several: boolean }) {
  const client = useQueryClient()
  const pool = useQuery({ queryKey: ['event-lab-hosts', event.id], queryFn: () => platform.eventLabHosts(event.id), refetchInterval: 30_000 })
  const labs = useQuery({ queryKey: ['labs'], queryFn: platform.labs })
  // The organizer's edits; null shows what is saved.
  const [edited, setDraft] = useState<EventLabHostsBody | null>(null)
  const base: EventLabHostsBody | null =
    edited ??
    (pool.data
      ? {
          placement: pool.data.placement,
          lab_hosts: pool.data.hosts.map((h) => h.id),
          fill_threshold_pct: pool.data.fill_threshold_pct,
          instance_mode: pool.data.instance_mode,
          host_switching: pool.data.host_switching,
          expected_instances_per_player: pool.data.expected_instances_per_player,
          stop_on_solve: pool.data.stop_on_solve,
        }
      : null)
  // The choice above ("Run on") decides single or several; here only the way of spreading is picked.
  const draft: EventLabHostsBody | null = base
    ? { ...base, placement: several ? spreadOf(base.placement) : 'single' }
    : null
  const save = useMutation({
    mutationFn: (body: EventLabHostsBody) => platform.setEventLabHosts(event.id, body),
    onSuccess: async (data) => {
      client.setQueryData(['event-lab-hosts', event.id], data)
      setDraft(null)
      await client.invalidateQueries({ queryKey: ['admin-event', event.id] })
    },
  })
  const assign = useMutation({
    mutationFn: ({ scorer, host }: { scorer: string; host: number }) => platform.assignParticipant(event.id, scorer, host),
    onSuccess: (data) => client.setQueryData(['event-lab-hosts', event.id], data),
  })
  if (!pool.data || !draft) return <Loading />
  const data = pool.data
  const all = labs.data?.labs ?? []
  const loads = new Map<number, EventHost>(data.hosts.map((h) => [h.id, h]))
  const pooled = draft.placement !== 'single'
  const ordered = [...draft.lab_hosts.map((id) => all.find((l) => l.id === id)).filter((l) => l !== undefined), ...all.filter((l) => !draft.lab_hosts.includes(l.id))]
  const changed =
    draft.placement !== data.placement ||
    draft.fill_threshold_pct !== data.fill_threshold_pct ||
    draft.instance_mode !== data.instance_mode ||
    draft.host_switching !== data.host_switching ||
    draft.expected_instances_per_player !== data.expected_instances_per_player ||
    draft.stop_on_solve !== data.stop_on_solve ||
    (pooled && draft.lab_hosts.join(',') !== data.hosts.map((h) => h.id).join(','))
  const names = new Map(data.hosts.map((h) => [h.id, h.name]))
  return (
    <Panel className="flex flex-col gap-4">
      <h2 className="text-lg font-semibold tracking-tight">{several ? 'Lab hosts and how players are spread' : 'Instances'}</h2>
      {several && (
        <p className="text-sm text-muted">
          Each player or team gets one lab host when they join and keeps it: their VPN profile and lab network belong to it.
        </p>
      )}
      {several && (
        <Field label="How players are spread" hint={SPREAD_HINT[spreadOf(draft.placement)]}>
          <Select className="w-72" value={draft.placement} onChange={(e) => setDraft({ ...draft, placement: e.target.value as Spread })}>
            {(Object.keys(SPREAD_LABEL) as Spread[]).map((s) => (
              <option key={s} value={s}>
                {SPREAD_LABEL[s]}
              </option>
            ))}
          </Select>
        </Field>
      )}

      {pooled && (
        <>
          {all.length === 0 ? (
            <p className="text-sm text-muted">
              There is no lab host yet: <Link to="/organizer/labs" className="font-medium text-accent hover:underline">add one</Link>. This server alone works only with one lab host.
            </p>
          ) : (
            <fieldset className="flex flex-col gap-2">
              <legend className="mb-1 text-xs font-medium text-ink/70">Lab hosts of the event, in order</legend>
              <ul className="flex flex-col divide-y divide-line rounded-control border border-line">
                {ordered.map((l) => {
                  const on = draft.lab_hosts.includes(l.id)
                  const load = loads.get(l.id)
                  const at = draft.lab_hosts.indexOf(l.id)
                  return (
                    <li key={l.id} className="flex flex-wrap items-center gap-3 px-3 py-2">
                      <Toggle label={l.name} checked={on} onChange={(v) => setDraft({ ...draft, lab_hosts: toggle(draft.lab_hosts, l.id, v) })} disabled={!l.enabled && !on} />
                      {l.tags.length > 0 && <span className="font-mono text-xs text-muted">{l.tags.join(', ')}</span>}
                      {!l.enabled && <span className="text-xs text-muted">switched off</span>}
                      {load && !load.placement_enabled && <span className="text-xs text-warning">draining</span>}
                      {load?.guard_active && <span className="text-xs text-danger">at its guard</span>}
                      {load && !load.healthy && <span className="text-xs text-danger">not answering</span>}
                      <span className="ml-auto flex items-center gap-3">
                        {load && (
                          <>
                            <span className="text-xs text-muted">{load.participants} placed</span>
                            <LoadMeter percent={load.fullness} label={`${l.name} fullness${load.estimated ? ', estimated from its instance count' : ''}`} />
                            {load.estimated && <span className="text-xs text-muted">estimated</span>}
                            {load.percent !== load.fullness && (
                              <span className="text-xs text-muted" title="Placed players who run nothing yet count at their expected load when the next player is placed.">
                                placement counts {load.percent}%
                              </span>
                            )}
                          </>
                        )}
                        {on && (
                          <span className="flex gap-1">
                            <Button aria-label={`Move ${l.name} up`} disabled={at <= 0} onClick={() => setDraft({ ...draft, lab_hosts: move(draft.lab_hosts, l.id, -1) })} className="px-2">
                              <ArrowUp size={16} aria-hidden="true" />
                            </Button>
                            <Button aria-label={`Move ${l.name} down`} disabled={at === draft.lab_hosts.length - 1} onClick={() => setDraft({ ...draft, lab_hosts: move(draft.lab_hosts, l.id, 1) })} className="px-2">
                              <ArrowDown size={16} aria-hidden="true" />
                            </Button>
                          </span>
                        )}
                      </span>
                    </li>
                  )
                })}
              </ul>
              <p className="text-xs text-muted">
                Fullness is what the host reports now: the highest of memory, disk and instance slots, the same number the players and the Monitor see. When placing a player, those already placed who run nothing yet also count at the event's average instance memory times the expected instances below (shown as "placement counts"). Set tags, guards and draining on the lab hosts page.
              </p>
            </fieldset>
          )}
          {draft.placement === 'fill_first' && (
            <Field label="Fill a host up to (percent)" hint="Past this, new players go to the next host. When every host is past it, the least full one still takes players.">
              <Input type="number" min={1} max={100} value={draft.fill_threshold_pct} onChange={(e) => setDraft({ ...draft, fill_threshold_pct: Math.trunc(Number(e.target.value)) })} className="max-w-32 font-mono" />
            </Field>
          )}
          <Field label="Instances each player is expected to run" hint="Used only to place players who have not started anything yet.">
            <Input
              type="number"
              min={1}
              max={20}
              value={draft.expected_instances_per_player}
              onChange={(e) => setDraft({ ...draft, expected_instances_per_player: Math.trunc(Number(e.target.value)) })}
              className="max-w-32 font-mono"
            />
          </Field>
          <Toggle label="Players may switch to another VPN themselves (they see how full each one is)" checked={draft.host_switching} onChange={(v) => setDraft({ ...draft, host_switching: v })} />
        </>
      )}

      <Field
        label="Instances"
        hint="Shared: players of a challenge marked shareable join one instance, which saves memory. A Responder, a challenge with a flag per player and a tournament match always get one per player or team."
      >
        <Select className="w-72" value={draft.instance_mode} onChange={(e) => setDraft({ ...draft, instance_mode: e.target.value as InstanceMode })} disabled={!data.shared_allowed}>
          {(Object.keys(MODE_LABEL) as InstanceMode[]).map((s) => (
            <option key={s} value={s}>
              {MODE_LABEL[s]}
            </option>
          ))}
        </Select>
      </Field>
      {!data.shared_allowed && <p className="text-xs text-muted">A tournament gives each side of a match instances of its own.</p>}
      <Toggle label="Stop a player's instance once they solve its challenge" checked={draft.stop_on_solve} onChange={(v) => setDraft({ ...draft, stop_on_solve: v })} />

      <div className="flex items-center gap-3">
        <Button variant="primary" disabled={!changed || save.isPending || (pooled && draft.lab_hosts.length === 0)} onClick={() => save.mutate(draft)}>
          Save
        </Button>
        {changed && (
          <Button onClick={() => setDraft(null)} disabled={save.isPending}>
            Discard
          </Button>
        )}
      </div>
      <p className="text-xs text-muted">The lab hosts, the way players are spread and the instance mode change only while none of this event's instances run.</p>
      <ErrorText error={save.error} />

      {pooled && data.assignments.length > 0 && (
        <details className="flex flex-col gap-2">
          <summary className="cursor-pointer text-sm font-medium">Players and teams by host ({data.assignments.length})</summary>
          <ul className="mt-2 flex flex-col divide-y divide-line rounded-control border border-line">
            {data.assignments.map((a) => (
              <li key={a.scorer} className="flex flex-wrap items-center gap-3 px-3 py-2 text-sm">
                <span className="font-mono">{a.scorer}</span>
                {!a.used && <span className="text-xs text-muted">not used yet</span>}
                <Select
                  className="ml-auto w-56"
                  aria-label={`Lab host of ${a.scorer}`}
                  value={a.lab_host_id}
                  disabled={assign.isPending}
                  onChange={(e) => assign.mutate({ scorer: a.scorer, host: Number(e.target.value) })}
                >
                  {data.hosts.map((h) => (
                    <option key={h.id} value={h.id}>
                      {names.get(h.id)}
                    </option>
                  ))}
                </Select>
              </li>
            ))}
          </ul>
          <ErrorText error={assign.error} />
        </details>
      )}
    </Panel>
  )
}
