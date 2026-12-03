import { InfoTip } from '../InfoTip'
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { Copy, FileText, KeyRound, Trash2 } from 'lucide-react'
import { useState } from 'react'
import { platform } from '../../api/platform'
import type { SiemEvent } from '../../api/platformTypes'
import { timeAgo } from '../../lib/time'
import { ConfirmDialog } from '../ConfirmDialog'
import { Button, ErrorText } from '../ui'
import { Loading, Panel, Pill } from './bits'

const FEED = `${window.location.origin}/api/v1/siem/events`

function tone(e: SiemEvent): string {
  const s = e.event.severity ?? 0
  return s >= 8 ? 'text-danger' : s >= 5 ? 'text-warning' : 'text-muted'
}

/** How a SIEM (Wazuh, Elastic) reads the platform's monitor. Kymo sends nothing: the SIEM
 *  reads the JSON file on this server or polls the event feed with its own read token. */
export function SiemPanel() {
  const client = useQueryClient()
  const q = useQuery({ queryKey: ['siem'], queryFn: platform.siem, refetchInterval: 15_000 })
  const preview = useQuery({ queryKey: ['siem-preview'], queryFn: platform.siemPreview })
  const [secret, setSecret] = useState<string | null>(null)
  const [ask, setAsk] = useState<'issue' | 'revoke' | null>(null)
  const refresh = () => void client.invalidateQueries({ queryKey: ['siem'] })
  const issue = useMutation({
    mutationFn: platform.siemIssueToken,
    onSuccess: (r) => {
      setSecret(r.token)
      setAsk(null)
      refresh()
    },
  })
  const revoke = useMutation({
    mutationFn: platform.siemRevokeToken,
    onSuccess: () => {
      setSecret(null)
      setAsk(null)
      refresh()
    },
  })
  const test = useMutation({ mutationFn: platform.siemTestFile })
  const data = q.data
  return (
    <Panel className="flex flex-col gap-4">
      <div>
        <h2 className="text-lg font-semibold tracking-tight">
          SIEM{' '}
          <InfoTip>Lets Wazuh, Elastic or any SIEM read the monitor: audit entries, bans, detector alerts and failed requests, as Elastic Common Schema events. Kymo sends nothing; the SIEM reads the file below or polls the feed. Ready-made Wazuh rules, Filebeat settings and a Kibana dashboard are in <code className="font-mono">deploy/siem</code>.</InfoTip>
        </h2>
        
      </div>
      {q.isPending ? (
        <Loading />
      ) : !data ? (
        <ErrorText error={q.error} />
      ) : (
        <>
          <section className="flex flex-col gap-2 border-t border-line pt-4" aria-label="Event feed">
            <h3 className="font-medium">
              Event feed{' '}
              <InfoTip>For a SIEM that polls, such as Filebeat or Elastic Agent with the httpjson input. Send the token as <code className="font-mono">Authorization: Bearer</code>; it reads this feed and opens nothing else.</InfoTip>
            </h3>
            
            <code className="break-all rounded-control border border-line bg-field px-3 py-2 font-mono text-xs">{FEED}</code>
            <div className="flex flex-wrap items-center gap-2">
              {data.token_created_at ? <Pill tone="text-win">Token made {timeAgo(data.token_created_at)}</Pill> : <Pill>No token</Pill>}
              <Button onClick={() => (data.token_created_at ? setAsk('issue') : issue.mutate())} disabled={issue.isPending}>
                <KeyRound size={15} aria-hidden="true" /> {data.token_created_at ? 'Replace the token' : 'Make a token'}
              </Button>
              {data.token_created_at && (
                <Button onClick={() => setAsk('revoke')} disabled={revoke.isPending}>
                  <Trash2 size={15} aria-hidden="true" /> Revoke
                </Button>
              )}
            </div>
            {secret && (
              <div role="status" className="flex flex-col gap-2 rounded-control border border-accent/40 bg-accent/5 p-3 text-sm">
                <p>Copy the token into the SIEM now: it is not shown again.</p>
                <div className="flex items-center gap-2">
                  <code className="min-w-0 flex-1 break-all font-mono text-xs">{secret}</code>
                  <Button onClick={() => void navigator.clipboard?.writeText(secret)} aria-label="Copy the token">
                    <Copy size={15} aria-hidden="true" />
                  </Button>
                </div>
              </div>
            )}
          </section>

          <section className="flex flex-col gap-2 border-t border-line pt-4" aria-label="JSON file">
            <h3 className="font-medium">
              JSON file{' '}
              <InfoTip>For a Wazuh agent (localfile, json) or Filebeat on this server.</InfoTip>
            </h3>
            {data.file ? (
              <>
                <p className="text-sm text-muted">Requests written: {data.file.requests}; moved to <code className="font-mono">.1</code> past {data.file.max_mb} MB.</p>
                <code className="break-all rounded-control border border-line bg-field px-3 py-2 font-mono text-xs">{data.file.path}</code>
                <p className="text-sm">
                  {data.status.last_error ? (
                    <span className="text-danger">Cannot write: {data.status.last_error}</span>
                  ) : data.status.last_ok_at ? (
                    <span className="text-muted">
                      Written {timeAgo(data.status.last_ok_at)}, {data.status.written_total} events since the counter started
                      {data.backlog && Object.values(data.backlog).some((n) => n > 0) ? `, ${Object.values(data.backlog).reduce((a, b) => a + b, 0)} waiting` : ''}.
                    </span>
                  ) : (
                    <span className="text-muted">Not written yet.</span>
                  )}
                </p>
                <div>
                  <Button onClick={() => test.mutate()} disabled={test.isPending}>
                    <FileText size={15} aria-hidden="true" /> Write a test event
                  </Button>
                </div>
                {test.data && <p className="text-sm text-win">Test event written. In Wazuh it shows as rule 100706.</p>}
              </>
            ) : (
              <p className="text-sm text-muted">
                Off. To write one, set <code className="font-mono">KYMO_SIEM_FILE</code> on the server (and <code className="font-mono">KYMO_SIEM_REQUESTS</code> to off, errors or all).
              </p>
            )}
          </section>
        </>
      )}

      <section className="flex flex-col gap-2 border-t border-line pt-4" aria-label="Latest events">
        <h3 className="font-medium">What the SIEM receives</h3>
        {preview.data && preview.data.events.length === 0 && <p className="text-sm text-muted">No events yet.</p>}
        {preview.data && preview.data.events.length > 0 && (
          <ul className="flex flex-col divide-y divide-line text-sm">
            {preview.data.events.map((e) => (
              <li key={e.event.id} className="flex flex-wrap items-baseline gap-x-3 gap-y-1 py-2">
                <span className="font-mono text-xs text-muted">{e.event.dataset}</span>
                <span className={`font-medium ${tone(e)}`}>{e.event.action}</span>
                <span className="min-w-0 flex-1 truncate text-muted">{e.message}</span>
              </li>
            ))}
          </ul>
        )}
      </section>
      <ErrorText error={issue.error ?? revoke.error ?? test.error ?? preview.error} />

      {ask === 'issue' && (
        <ConfirmDialog
          title="Replace the SIEM token?"
          message="The SIEM stops reading the feed until it gets the new token."
          confirmLabel="Replace"
          pending={issue.isPending}
          error={issue.error}
          onConfirm={() => issue.mutate()}
          onClose={() => setAsk(null)}
        />
      )}
      {ask === 'revoke' && (
        <ConfirmDialog
          title="Revoke the SIEM token?"
          message="The SIEM can no longer read the feed. The JSON file is not affected."
          confirmLabel="Revoke"
          danger
          pending={revoke.isPending}
          error={revoke.error}
          onConfirm={() => revoke.mutate()}
          onClose={() => setAsk(null)}
        />
      )}
    </Panel>
  )
}
