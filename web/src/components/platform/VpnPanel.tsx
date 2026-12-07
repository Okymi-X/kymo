import { useMutation, useQuery, useQueryClient, type UseQueryResult } from '@tanstack/react-query'
import { Check, ChevronDown, Circle, Download, RefreshCw, ShieldCheck } from 'lucide-react'
import { useState } from 'react'
import { platform } from '../../api/platform'
import type { PlayerVpns } from '../../api/platformTypes'
import { getReady, readySummary } from '../../lib/getReady'
import { describeUnavailable } from '../../lib/unavailable'
import { Button, ErrorText } from '../ui'
import { Panel } from './bits'
import { VpnServers } from './VpnServers'

const when = (t: number) => new Date(t * 1000).toLocaleDateString([], { dateStyle: 'medium' })

/** How a player gets their own VPN profile for an event whose instances live on private networks. */
export function VpnPanel({ labHost = null, event, lab }: { labHost?: number | null; event?: string; lab?: UseQueryResult<PlayerVpns> }) {
  const client = useQueryClient()
  // Folded once the player has a profile; open until then, so a first visit shows the steps.
  const [toggled, setToggled] = useState<boolean | null>(null)
  // The VPN the player just moved to, until they download its profile.
  const [movedTo, setMovedTo] = useState<string | null>(null)
  const q = useQuery({ queryKey: ['vpn', labHost], queryFn: () => platform.vpnStatus(labHost), placeholderData: (previous) => previous })
  const download = useMutation({
    mutationFn: () => platform.vpnProfile(labHost, event),
    onSuccess: () => {
      setMovedTo(null)
      void client.invalidateQueries({ queryKey: ['vpn'] })
    },
  })
  // The same answer the header asks for, so this adds no request of its own while the header is on screen.
  const connection = useQuery({ queryKey: ['vpn-connection'], queryFn: platform.vpnConnection, refetchInterval: 20_000, retry: false, enabled: q.data?.has_profile === true })
  const v = q.data
  if (!v) return null
  // Choosing another VPN is offered even when the current one is down: it may be the way out.
  const servers =
    event && lab ? (
      <VpnServers
        slug={event}
        lab={lab}
        onSwitched={(name) => {
          setMovedTo(name)
          setToggled(true)
        }}
      />
    ) : null
  const open = toggled ?? !v.has_profile
  const setOpen = (next: (prev: boolean) => boolean) => setToggled(next(open))
  if (!v.enabled) {
    return (
      <Panel className="flex flex-col gap-3">
        <p className="text-sm text-muted">This event uses a private network, but its VPN is not available{labHost === null ? ' on this server' : ' on the lab host that runs it'} right now. Try again shortly or ask the organizer.</p>
        {servers}
      </Panel>
    )
  }
  if (v.available === false) {
    return (
      <Panel className="flex flex-col gap-3">
        <p role="alert" className="text-sm text-danger">
          The VPN for this event is not available right now{v.reason ? `: ${v.reason}` : ''}. Try again shortly or ask the organizer.
        </p>
        {servers}
      </Panel>
    )
  }
  return (
    <Panel className="flex flex-col gap-4">
      <button
        type="button"
        onClick={() => setOpen((o) => !o)}
        aria-expanded={open}
        aria-controls="vpn-details"
        className="flex w-full items-center gap-3 text-left"
      >
        <ShieldCheck size={20} aria-hidden="true" className="shrink-0 text-accent" />
        <h2 className="flex-1 text-lg font-semibold tracking-tight">Your private network</h2>
        <ChevronDown size={18} aria-hidden="true" className={`shrink-0 text-muted transition-transform ${open ? 'rotate-180' : ''}`} />
      </button>
      <div id="vpn-details" hidden={!open} className="flex flex-col gap-4">
        {servers}
        <ReadyList hasProfile={v.has_profile === true} connected={connection.data?.connected === true} checking={connection.isFetching} onCheck={() => void connection.refetch()} />
        {movedTo !== null && (
          <p role="status" className="rounded-control border border-accent/50 bg-accent/10 p-3 text-sm">
            You are on {movedTo || 'your new VPN'} now. Download your new profile below and connect with it.
          </p>
        )}
        {v.has_profile && (
          <p className="rounded-control border border-line bg-bg p-3 text-sm">
            <strong>Download once.</strong> Downloading again replaces your file: the old one stops working at once, so only do it if you lost it or it stopped working.
          </p>
        )}
        <div className="flex flex-wrap items-center gap-3">
          <Button variant="primary" onClick={() => download.mutate()} disabled={download.isPending}>
            <Download size={15} aria-hidden="true" /> {v.has_profile ? 'Download a new profile' : 'Download my VPN profile'}
          </Button>
          {v.has_profile && (
            <span className="text-sm text-muted">
              Your tunnel address <code className="font-mono text-ink">{v.tunnel_ip}</code>
              {v.expires_at ? `, valid until ${when(v.expires_at)}` : ''}
            </span>
          )}
        </div>
        {download.isSuccess && (
          <p role="status" className="text-sm font-medium text-win">
            Profile generated and saved as kymo.ovpn. Look in your browser's downloads, then import it into your OpenVPN client.
          </p>
        )}
        {download.error && <DownloadFailed error={download.error} />}
      </div>
    </Panel>
  )
}

/** What a failed download means for the player: when the server behind the VPN is the problem, nothing was changed. */
function DownloadFailed({ error }: { error: unknown }) {
  const down = describeUnavailable(error)
  if (!down) return <ErrorText error={error} />
  return (
    <div role="alert" className="flex flex-col gap-1 rounded-control border border-line bg-bg p-3 text-sm">
      <p className="font-medium text-danger">The VPN server is not responding, so no profile was made.</p>
      <p className="text-muted">Nothing changed: a profile you already have still works. Try again in a minute; there is time before the event starts.</p>
      {down.detail && <p className="text-xs text-muted">{down.detail}</p>}
    </div>
  )
}

/** The steps to be ready, each ticked off as it happens, with a button to check the tunnel now. */
function ReadyList({ hasProfile, connected, checking, onCheck }: { hasProfile: boolean; connected: boolean; checking: boolean; onCheck: () => void }) {
  const steps = getReady({ has_profile: hasProfile, connected })
  const { done, of, ready } = readySummary(steps)
  return (
    <div className="flex flex-col gap-2 rounded-control border border-line bg-bg p-3 text-sm">
      <p className={`font-medium ${ready ? 'text-win' : ''}`}>{ready ? 'You are ready.' : `Get ready: ${done} of ${of} done`}</p>
      <ol className="flex flex-col gap-1.5">
        {steps.map((step) => (
          <li key={step.id} className="flex items-start gap-2">
            {step.done ? <Check size={15} aria-label="Done" className="mt-0.5 shrink-0 text-win" /> : <Circle size={15} aria-hidden="true" className="mt-0.5 shrink-0 text-muted" />}
            <span className={step.done ? 'text-muted' : ''}>{step.text}</span>
          </li>
        ))}
      </ol>
      {hasProfile && (
        <Button variant="ghost" className="self-start" onClick={onCheck} disabled={checking}>
          <RefreshCw size={14} aria-hidden="true" className={checking ? 'animate-spin' : ''} /> Check my connection
        </Button>
      )}
    </div>
  )
}
