import { useMutation, useQuery, useQueryClient, type UseQueryResult } from '@tanstack/react-query'
import { ChevronDown, Download, ShieldCheck } from 'lucide-react'
import { useState } from 'react'
import { platform } from '../../api/platform'
import type { PlayerVpns } from '../../api/platformTypes'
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
        <ol className="ml-5 list-decimal space-y-1 text-sm">
          <li>Install an OpenVPN client (version 2.5 or newer), for example OpenVPN Connect or the <code className="font-mono">openvpn</code> command.</li>
          <li>Download your profile below and import it. Keep the file private: it is your key.</li>
          <li>Connect, then start an instance. Its private address appears on the challenge.</li>
        </ol>
        {movedTo !== null && (
          <p role="status" className="rounded-control border border-accent/50 bg-accent/10 p-3 text-sm">
            You are on {movedTo || 'your new VPN'} now. Download your new profile below and connect with it.
          </p>
        )}
        {v.has_profile && (
          <p className="rounded-control border border-line bg-bg p-3 text-sm">
            <strong>Heads up:</strong> downloading a new profile replaces your current one. The old file stops working at once, so only do it if you lost it or it stopped working.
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
        <ErrorText error={download.error} />
      </div>
    </Panel>
  )
}
