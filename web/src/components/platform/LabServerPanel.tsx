import { useMutation, useQueryClient, type UseQueryResult } from '@tanstack/react-query'
import { Server } from 'lucide-react'
import { useState } from 'react'
import { platform } from '../../api/platform'
import type { PlayerVpns } from '../../api/platformTypes'
import { LoadMeter } from './LoadMeter'
import { ConfirmDialog } from '../ConfirmDialog'
import { Button, ErrorText } from '../ui'
import { Panel } from './bits'

type Pooled = Extract<PlayerVpns, { pooled: true }>

/** The player's VPN in an event spread over several, with how full each one is, so the player
 *  can decide whether switching is worth it. Players never see the words lab host. */
export function LabServerPanel({ slug, lab }: { slug: string; lab: UseQueryResult<PlayerVpns> }) {
  const client = useQueryClient()
  const [target, setTarget] = useState<Pooled['hosts'][number] | null>(null)
  const move = useMutation({
    mutationFn: (id: number) => platform.switchVpn(slug, id),
    onSuccess: (data) => {
      client.setQueryData(['player-vpns', slug], data)
      setTarget(null)
      void client.invalidateQueries({ queryKey: ['challenges', slug] })
      void client.invalidateQueries({ queryKey: ['vpn'] })
      void client.invalidateQueries({ queryKey: ['instance', slug] })
    },
  })
  const data = lab.data
  if (!data) return lab.error ? <ErrorText error={lab.error} /> : null
  if (!data.pooled) return null
  const current = data.hosts.find((h) => h.id === data.current)
  return (
    <Panel className="flex flex-col gap-3">
      <div className="flex items-center gap-3">
        <Server size={20} aria-hidden="true" className="shrink-0 text-accent" />
        <h2 className="flex-1 text-lg font-semibold tracking-tight">Your VPN</h2>
        {current && (
          <span className="font-medium">
            {current.name} <span className="text-sm text-muted">{current.percent}% full</span>
          </span>
        )}
      </div>
      <p className="text-sm text-muted">
        This event has several VPN servers. Your instances start on yours and your VPN profile is for it. A fuller one can be slower.
        {data.team ? ' Your team uses one VPN together; only the captain can switch it.' : ''}
      </p>
      <ul className="flex flex-col divide-y divide-line" aria-label="VPN servers">
        {data.hosts.map((h) => (
          <li key={h.id} className="flex flex-wrap items-center gap-3 py-2 first:pt-0 last:pb-0">
            <span className="min-w-0 flex-1 truncate">
              {h.name}
              {h.id === data.current && <span className="ml-2 text-xs text-muted">yours</span>}
            </span>
            <LoadMeter percent={h.percent} label={`${h.name} ${h.percent}% full`} />
            {h.id !== data.current && (
              <Button onClick={() => setTarget(h)} disabled={!data.can_switch || !h.available || move.isPending} className="w-24">
                {h.available ? 'Switch' : 'Full'}
              </Button>
            )}
          </li>
        ))}
      </ul>
      {data.switch_note && <p className="text-xs text-muted">{data.switch_note}</p>}
      <ErrorText error={move.error} />
      {target && (
        <ConfirmDialog
          title={`Switch to ${target.name}?`}
          message={`${target.name} is ${target.percent}% full. Your current VPN profile stops working: download the profile for ${target.name} and connect with it. You also get a new lab network.`}
          confirmLabel="Switch"
          pending={move.isPending}
          onConfirm={() => move.mutate(target.id)}
          onClose={() => setTarget(null)}
        />
      )}
    </Panel>
  )
}
