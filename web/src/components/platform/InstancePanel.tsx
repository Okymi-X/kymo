import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { AlertTriangle, Clock, Download, ExternalLink, Loader2, Play, RotateCcw, Square, Users } from 'lucide-react'
import { useRef } from 'react'
import { platform } from '../../api/platform'
import type { InstanceView } from '../../api/platformTypes'
import { countdown } from '../../lib/platform'
import { Button, ErrorText } from '../ui'
import { CopyButton, useNow } from './bits'

const failureText: Record<string, string> = {
  start_failed: 'The instance could not be started. Try again; if it keeps failing, tell an organizer.',
  never_ready: 'It started but never answered, so it was stopped. Try again.',
  exited: 'Your instance stopped unexpectedly. Start a new one.',
}

/** Shown on a private-network challenge when the player has no profile yet. */
function NeedsProfile({ labHost, onDone }: { labHost: number | null; onDone: () => void }) {
  const download = useMutation({ mutationFn: () => platform.vpnProfile(labHost), onSuccess: onDone })
  return (
    <div role="alert" className="flex flex-col gap-2 rounded-control border border-line bg-bg p-3 text-sm">
      <p className="flex items-start gap-2">
        <AlertTriangle size={16} aria-hidden="true" className="mt-0.5 shrink-0 text-danger" />
        <span>This event uses a private network. You have no VPN profile yet, so you could not reach your instance. Download it, import it into OpenVPN and connect.</span>
      </p>
      <Button className="self-start" onClick={() => download.mutate()} disabled={download.isPending}>
        <Download size={15} aria-hidden="true" /> Download my VPN profile
      </Button>
      <ErrorText error={download.error} />
    </div>
  )
}

interface Props {
  slug: string
  challengeId: number
  /** The challenge accepts starts right now. */
  open: boolean
  /** The event reaches instances through the player's VPN. */
  vpn?: boolean
  /** The lab host whose gateway that VPN is, or null for this server's own. */
  labHost?: number | null
}

/** Start, restart and stop the player's own container for one challenge, and say honestly what state it is in. */
export function InstancePanel({ slug, challengeId, open, vpn = false, labHost = null }: Props) {
  const client = useQueryClient()
  const key = ['instance', slug, challengeId]
  // Poll quickly while the service is coming up, slowly otherwise.
  const q = useQuery({
    queryKey: key,
    queryFn: () => platform.instance(slug, challengeId),
    refetchInterval: (query) => (query.state.data?.state === 'starting' ? 1500 : 15_000),
  })
  const profile = useQuery({ queryKey: ['vpn', labHost], queryFn: () => platform.vpnStatus(labHost), enabled: vpn })
  // After Start, Restart or Stop, focus goes to the status line, so keyboard and screen reader
  // users land on what changed instead of on a button that may have disappeared.
  const statusRef = useRef<HTMLParagraphElement>(null)
  const set = (view: InstanceView) => {
    client.setQueryData(key, view)
    void client.invalidateQueries({ queryKey: ['instances', slug] })
    requestAnimationFrame(() => statusRef.current?.focus())
  }
  // A refused call (409: already starting, cooldown) says nothing about the current state:
  // read it again rather than keep what the screen showed before.
  const reread = () => void client.invalidateQueries({ queryKey: key })
  const start = useMutation({ mutationFn: () => platform.startInstance(slug, challengeId), onSuccess: set, onError: reread })
  const restart = useMutation({ mutationFn: () => platform.restartInstance(slug, challengeId), onSuccess: set, onError: reread })
  const stop = useMutation({ mutationFn: () => platform.stopInstance(slug, challengeId), onSuccess: set, onError: reread })
  const busy = start.isPending || restart.isPending || stop.isPending
  const now = useNow()
  const view = q.data
  if (q.isPending) return <p className="text-sm text-muted">Checking your instance...</p>
  if (!view) return <ErrorText error={q.error} />

  const nowSecs = Math.floor(now / 1000)
  const left = view.expires_at ? view.expires_at - nowSecs : 0
  const cooldown = view.restart_after ? Math.max(0, view.restart_after - nowSecs) : 0
  const starting = start.isPending || restart.isPending || view.state === 'starting'
  const running = !starting && view.state === 'running' && left > 0
  const expired = view.state === 'expired' || (view.state === 'running' && left <= 0)
  const failed = view.state === 'failed'
  const machine = view.machine === true
  // A machine on the player's network is a bare address; one reached through forwarded ports has a port.
  const address = running && view.host && (machine || view.port) ? (view.port ? `${view.host}:${view.port}` : view.host) : null
  const portName = view.port_name?.toLowerCase() ?? null
  const web = portName === 'http' || portName === 'https'
  const webUrl = web && address ? `${portName}://${address}` : null
  // What a terminal wants: `nc host port`, `ssh -p port host`.
  const command = address && view.port && !web ? (portName === 'ssh' ? `ssh -p ${view.port} ${view.host}` : `nc ${view.host} ${view.port}`) : null
  const verifier = running ? view.endpoints?.find((e) => e.role === 'verifier') : undefined
  const verifierUrl = verifier ? `${verifier.scheme ?? 'http'}://${verifier.host}${verifier.port ? `:${verifier.port}` : ''}` : null
  const budgetLeft = view.starts_max - view.starts_used
  const privateNet = vpn || view.network === 'vpn'
  const needsProfile = privateNet && profile.data?.enabled === true && profile.data.has_profile === false
  // Every player uses a shared instance: nobody stops or restarts it, starting it again extends it.
  const shared = view.shared === true
  const statusText = starting
    ? 'Starting'
    : running
      ? 'Running'
      : expired
        ? 'Expired'
        : failed
          ? 'Failed'
          : 'Not running'

  return (
    <section aria-label="Your instance" className="flex flex-col gap-3 rounded-card border border-line p-4">
      <div className="flex items-center justify-between gap-3">
        <h3 className="text-sm font-semibold">{shared ? 'Shared instance' : 'Your instance'}</h3>
        {/* Only the state is announced, not every countdown tick. */}
        <p ref={statusRef} tabIndex={-1} role="status" className="sr-only">
          Instance {statusText.toLowerCase()}
        </p>
        {shared ? (
          <span className="flex items-center gap-1.5 text-xs text-muted">
            <Users size={14} aria-hidden="true" /> Every player uses this one
          </span>
        ) : (
          <span className="text-xs text-muted">
            {budgetLeft} of {view.starts_max} starts left
          </span>
        )}
      </div>

      {needsProfile && <NeedsProfile labHost={labHost} onDone={() => void client.invalidateQueries({ queryKey: ['vpn'] })} />}

      {starting ? (
        <p className="flex items-center gap-2 text-sm">
          <Loader2 size={16} aria-hidden="true" className="animate-spin text-accent" />
          {shared ? 'Starting the shared instance.' : 'Starting your instance.'} The address appears when it is ready to accept connections.
          {machine && ' A virtual machine can take a minute or two to boot.'}
        </p>
      ) : running && address ? (
        <>
          {verifierUrl && <span className="text-xs font-semibold text-muted">Machine</span>}
          <div className="flex flex-wrap items-center gap-2">
            {view.port_name && <span className="text-xs font-semibold uppercase text-muted">{view.port_name}</span>}
            <code className="rounded-control border border-line bg-bg px-2.5 py-1.5 font-mono text-sm">{address}</code>
            <CopyButton text={address} />
            {webUrl && (
              <a href={webUrl} target="_blank" rel="noreferrer" className="inline-flex min-h-9 items-center gap-1.5 rounded-control border border-line px-3 text-sm text-accent hover:bg-bg">
                <ExternalLink size={14} aria-hidden="true" /> Open
              </a>
            )}
          </div>
          {command && (
            <div className="flex flex-wrap items-center gap-2 text-sm">
              <span className="text-muted">Connect with</span>
              <code className="rounded-control border border-line bg-bg px-2 py-1 font-mono text-xs">{command}</code>
              <CopyButton text={command} />
            </div>
          )}
          {verifierUrl && (
            <div className="flex flex-col gap-1.5" aria-label="Verifier">
              <span className="text-xs font-semibold text-muted">Verifier</span>
              <div className="flex flex-wrap items-center gap-2">
                <code className="rounded-control border border-line bg-bg px-2.5 py-1.5 font-mono text-sm">{verifierUrl}</code>
                <CopyButton text={verifierUrl} />
                <a href={verifierUrl} target="_blank" rel="noreferrer" className="inline-flex min-h-9 items-center gap-1.5 rounded-control border border-line px-3 text-sm text-accent hover:bg-bg">
                  <ExternalLink size={14} aria-hidden="true" /> Open
                </a>
              </div>
              <p className="text-sm text-muted">Press Verify after each fix. When every check passes, it shows the flag: paste it into the flag box below.</p>
            </div>
          )}
          {(view.services ?? []).length > 0 && (
            <ul className="flex flex-col gap-1.5" aria-label="Other services">
              {view.services?.map((svc) => (
                <li key={svc.name} className="flex flex-wrap items-center gap-2 text-sm">
                  <span className="w-14 text-muted">{svc.name}</span>
                  <code className="rounded-control border border-line bg-bg px-2 py-1 font-mono text-xs">{`${view.host}:${svc.port}`}</code>
                  <CopyButton text={`${view.host}:${svc.port}`} />
                  {(svc.name === 'http' || svc.name === 'https') && (
                    <a href={`${svc.name}://${view.host}:${svc.port}`} target="_blank" rel="noreferrer" className="inline-flex min-h-8 items-center gap-1.5 rounded-control border border-line px-2.5 text-xs text-accent hover:bg-bg">
                      <ExternalLink size={13} aria-hidden="true" /> Open
                    </a>
                  )}
                </li>
              ))}
            </ul>
          )}
          <p className="text-sm text-muted">
            Stops in <span className="font-mono tabular-nums text-ink">{countdown(left)}</span>
            {privateNet && '. This address is private and only works while your VPN is connected.'}
          </p>
          {shared && <p className="text-sm text-muted">Other players work on this same machine, so what you change, they see. Be fair: leave it the way you found it.</p>}
        </>
      ) : expired ? (
        <p className="text-sm text-muted">Your instance expired and was stopped. Start a new one to continue.</p>
      ) : failed ? (
        <p role="alert" className="text-sm text-danger">
          {failureText[view.failure ?? 'start_failed']}
        </p>
      ) : (
        <p className="text-sm text-muted">
          {view.may_share ? 'Nothing is running. Starting it gives every player the same instance of this challenge.' : 'Nothing is running. Starting one gives you a private copy of this challenge.'}
        </p>
      )}

      <div className="flex flex-wrap gap-2">
        {shared && running ? (
          <Button onClick={() => start.mutate()} disabled={!open || busy}>
            <Clock size={15} aria-hidden="true" /> Extend time
          </Button>
        ) : shared && starting ? null : starting ? (
          <Button variant="danger" onClick={() => stop.mutate()} disabled={stop.isPending || view.state !== 'starting'}>
            <Square size={15} aria-hidden="true" /> Cancel
          </Button>
        ) : running ? (
          <>
            <Button onClick={() => restart.mutate()} disabled={!open || busy || cooldown > 0}>
              <RotateCcw size={15} aria-hidden="true" /> {cooldown > 0 ? `Restart in ${cooldown}s` : 'Restart'}
            </Button>
            <Button variant="danger" onClick={() => stop.mutate()} disabled={busy}>
              <Square size={15} aria-hidden="true" /> Stop
            </Button>
          </>
        ) : (
          <Button variant="primary" onClick={() => start.mutate()} disabled={!open || busy || cooldown > 0 || (!view.may_share && budgetLeft <= 0)}>
            <Play size={15} aria-hidden="true" /> {cooldown > 0 ? `Start again in ${cooldown}s` : failed || expired ? 'Start a new instance' : 'Start instance'}
          </Button>
        )}
      </div>
      <ErrorText error={start.error ?? restart.error ?? stop.error} />
    </section>
  )
}
