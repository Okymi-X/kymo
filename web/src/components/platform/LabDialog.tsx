import { useMutation, useQueryClient } from '@tanstack/react-query'
import { CircleAlert, CircleCheck } from 'lucide-react'
import { useState, type FormEvent } from 'react'
import { platform } from '../../api/platform'
import type { LabCheck, LabGuardSettings, LabHost } from '../../api/platformTypes'
import { defaultKeptMb, parseTags } from '../../lib/labPool'
import { Toggle } from './bits'
import { Modal, ModalBody, ModalCancel, ModalFooter, ModalHeader, modalForm } from '../Modal'
import { Button, ErrorText, Field, Input, Select } from '../ui'

/** The host name part of a URL, to suggest as the public address. */
export function hostOf(url: string): string {
  try {
    return new URL(url.trim()).hostname.replace(/^\[|\]$/g, '')
  } catch {
    return ''
  }
}

function Outcome({ check }: { check: LabCheck }) {
  return check.ok ? (
    <div className="flex flex-col gap-2 rounded-control border border-line p-3 text-sm" role="status">
      <p className="flex items-center gap-2 font-medium text-win">
        <CircleCheck size={16} aria-hidden="true" /> Connected in {check.ms} ms
      </p>
      {check.health && (
        <p className="text-muted">
          {check.health.name}, version {check.health.version}, {check.health.runtime}. Runs {check.health.mode === 'manifest' ? 'only the images it has manifests for' : 'any valid image'}; {check.health.running} of {check.health.max_instances} instances in use.
        </p>
      )}
      {(check.notes ?? []).map((n) => (
        <p key={n} className="text-danger">
          {n}
        </p>
      ))}
    </div>
  ) : (
    <div className="flex flex-col gap-1 rounded-control border border-danger/40 bg-danger/10 p-3 text-sm" role="alert">
      <p className="flex items-center gap-2 font-medium text-danger">
        <CircleAlert size={16} aria-hidden="true" /> It was saved, but the lab host did not answer
      </p>
      <p className="break-words">{check.error}</p>
      <p className="text-muted">Fix the settings below and save again, or use Test connection on the card.</p>
    </div>
  )
}

const DEFAULT_SETTINGS: LabGuardSettings = {
  placement_enabled: true,
  guard_pct: null,
  headroom_mb: null,
  capacity_basis: 'actual',
  alert_critical_pct: 95,
  settle_secs: null,
}

/** An optional whole number typed in a field: empty is null. */
const optional = (text: string): number | null => (text.trim() === '' ? null : Math.trunc(Number(text)))

/** Adds a lab host, or edits one. A saved lab host is tested at once and the answer is shown. */
export function LabDialog({ lab, onClose }: { lab?: LabHost; onClose: () => void }) {
  const client = useQueryClient()
  const [name, setName] = useState(lab?.name ?? '')
  const [url, setUrl] = useState(lab?.api_url ?? '')
  const [token, setToken] = useState('')
  const [pin, setPin] = useState(lab?.fingerprint ?? '')
  const [host, setHost] = useState(lab?.public_host ?? '')
  const [tags, setTags] = useState((lab?.tags ?? []).join(', '))
  const [settings, setSettings] = useState<LabGuardSettings>(lab?.settings ?? DEFAULT_SETTINGS)
  const [result, setResult] = useState<LabCheck | null>(null)
  const set = (patch: Partial<LabGuardSettings>) => setSettings({ ...settings, ...patch })
  const savedSettings = lab?.settings ?? DEFAULT_SETTINGS
  const settingsChanged = JSON.stringify(settings) !== JSON.stringify(savedSettings)
  const refresh = () => void client.invalidateQueries({ queryKey: ['labs'] })
  const save = useMutation({
    mutationFn: async () => {
      if (lab) {
        await platform.updateLab(lab.id, { name, api_url: url, token: token || undefined, fingerprint: pin, public_host: host, tags: parseTags(tags), settings })
        return platform.testLab(lab.id)
      }
      const made = await platform.createLab({ name, api_url: url, token, fingerprint: pin, public_host: host, tags: parseTags(tags) })
      if (settingsChanged) await platform.updateLab(made.lab.id, { settings })
      return made.check
    },
    onSuccess: (check) => {
      refresh()
      setResult(check)
    },
  })
  const submit = (e: FormEvent) => {
    e.preventDefault()
    save.mutate()
  }
  const dirty = !result && (name !== (lab?.name ?? '') || url !== (lab?.api_url ?? '') || token !== '' || pin !== (lab?.fingerprint ?? '') || host !== (lab?.public_host ?? '') || tags !== (lab?.tags ?? []).join(', ') || settingsChanged)
  const ready = name.trim() !== '' && url.trim() !== '' && (lab !== undefined || token.trim() !== '') && host.trim() !== ''

  if (result) {
    return (
      <Modal label="Lab host saved" onClose={onClose} width="32rem">
        <ModalHeader title={lab ? 'Lab host updated' : 'Lab host added'} subtitle={name} />
        <ModalBody>
          <Outcome check={result} />
        </ModalBody>
        <ModalFooter>
          <Button variant="primary" onClick={onClose}>
            Done
          </Button>
        </ModalFooter>
      </Modal>
    )
  }
  return (
    <Modal label={lab ? 'Edit lab host' : 'Add a lab host'} onClose={onClose} width="34rem" dirty={dirty}>
      <form onSubmit={submit} className={modalForm}>
        <ModalHeader title={lab ? 'Edit lab host' : 'Add a lab host'} subtitle="A separate machine that runs challenge containers." />
        <ModalBody>
          <Field label="Name" info="Shown in the event settings, for example Lab Paris.">
            <Input value={name} onChange={(e) => setName(e.target.value)} autoFocus required maxLength={40} autoComplete="off" />
          </Field>
          <Field label="API address" info="The lab host's address and port, for example https://203.0.113.7:7400.">
            <Input
              value={url}
              onChange={(e) => setUrl(e.target.value)}
              onBlur={() => !host && setHost(hostOf(url))}
              required
              inputMode="url"
              autoComplete="off"
              placeholder="https://"
              className="font-mono"
            />
          </Field>
          <Field label="Token" info={lab ? 'Leave empty to keep the saved token. It is never shown again.' : 'The secret printed by the installer, kept in the lab host settings file.'}>
            <Input type="password" value={token} onChange={(e) => setToken(e.target.value)} required={!lab} autoComplete="new-password" className="font-mono" />
          </Field>
          <Field label="Certificate fingerprint" hint='From the installer or "kymo-lab fingerprint". Leave empty only for a CA certificate or trusted plain http.'>
            <Input value={pin} onChange={(e) => setPin(e.target.value)} autoComplete="off" spellCheck={false} placeholder="AB:CD:EF:…" className="font-mono text-xs" />
          </Field>
          <Field label="Public address" info="The name or IP players connect to. Its instance ports must be reachable.">
            <Input value={host} onChange={(e) => setHost(e.target.value)} required autoComplete="off" placeholder="203.0.113.7" className="font-mono" />
          </Field>
          <Field label="Tags" info="What this host can run, for example gpu or windows. A challenge that needs a tag starts only on a host that has it.">
            <Input value={tags} onChange={(e) => setTags(e.target.value)} autoComplete="off" spellCheck={false} placeholder="gpu, windows" className="font-mono" />
          </Field>
          <details className="flex flex-col gap-3 rounded-control border border-line p-3">
            <summary className="cursor-pointer text-sm font-medium">Placement and guard</summary>
            <div className="mt-3 flex flex-col gap-3">
              <Toggle label="Take new players and teams (off drains the host: running instances stay)" checked={settings.placement_enabled} onChange={(v) => set({ placement_enabled: v })} />
              <Field label="Guard (percent)" info="At or above this fullness the host refuses new instances; it accepts again 5 points below. Empty is off.">
                <Input type="number" min={1} max={100} value={settings.guard_pct ?? ''} onChange={(e) => set({ guard_pct: optional(e.target.value) })} className="max-w-32 font-mono" />
              </Field>
              <Field label="Memory kept for the machine (MB)" info="Empty keeps 10% of the memory, at least 1024 MB and at most 5120 MB.">
                <Input type="number" min={0} value={settings.headroom_mb ?? ''} placeholder={lab?.health?.mem_total_mb ? `${defaultKeptMb(lab.health.mem_total_mb)} (10%)` : '10%'} onChange={(e) => set({ headroom_mb: optional(e.target.value) })} className="max-w-40 font-mono" />
              </Field>
              <Field label="Count memory by" info="Actual reads what the machine uses. Manifest counts what each instance declares, which is safer when instances grow.">
                <Select className="w-56" value={settings.capacity_basis} onChange={(e) => set({ capacity_basis: e.target.value as LabGuardSettings['capacity_basis'] })}>
                  <option value="actual">Actual use</option>
                  <option value="manifest">Declared memory</option>
                </Select>
              </Field>
              <Field label="Critical alert at (percent)" info="Organizers are alerted when the host stays at or above this.">
                <Input type="number" min={1} max={100} value={settings.alert_critical_pct} onChange={(e) => set({ alert_critical_pct: Math.trunc(Number(e.target.value)) })} className="max-w-32 font-mono" />
              </Field>
              <Field label="Settle time (seconds)" info="How long a new instance counts at its declared memory. Empty is 20 s for containers, 120 s for machines.">
                <Input type="number" min={0} max={3600} value={settings.settle_secs ?? ''} onChange={(e) => set({ settle_secs: optional(e.target.value) })} className="max-w-32 font-mono" />
              </Field>
            </div>
          </details>
          {url.trim().startsWith('http://') && <p className="text-sm text-danger">This connection is not encrypted: the token and instance details cross the network in clear text. Use it only on a private network.</p>}
          <ErrorText error={save.error} />
        </ModalBody>
        <ModalFooter>
          <ModalCancel />
          <Button type="submit" variant="primary" disabled={!ready || save.isPending}>
            {save.isPending ? 'Connecting…' : lab ? 'Save and test' : 'Add and test'}
          </Button>
        </ModalFooter>
      </form>
    </Modal>
  )
}
