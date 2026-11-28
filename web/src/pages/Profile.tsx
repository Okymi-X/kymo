import { useEffect, useState, type FormEvent } from 'react'
import { useMutation, useQueryClient } from '@tanstack/react-query'
import { useMe } from '../api/platformHooks'
import { platform } from '../api/platform'
import { Gate, Loading, Panel, Toggle } from '../components/platform/bits'
import { readMuteInfo, writeMuteInfo } from '../lib/notices'
import { Button, ErrorText, Field, Input, PageTitle, Textarea } from '../components/ui'
import { usePageTitle } from '../lib/usePageTitle'

/** Per browser: info toasts can be turned off. Warnings and errors always show. */
function NotificationPrefs() {
  const [mute, setMute] = useState(readMuteInfo)
  return (
    <Panel>
      <div className="flex flex-col gap-3">
        <h2 className="text-lg font-semibold tracking-tight">Notifications</h2>
        <Toggle
          label="Show info pop-ups"
          checked={!mute}
          onChange={(show) => {
            writeMuteInfo(!show)
            setMute(!show)
          }}
        />
        <p className="text-sm text-muted">
          Info notices still reach your Notifications page. Warnings and errors always pop up, because they say what to do next. This setting is kept in this browser.
        </p>
      </div>
    </Panel>
  )
}

function ProfileForm() {
  const me = useMe().data
  const client = useQueryClient()
  const [displayName, setDisplayName] = useState('')
  const [bio, setBio] = useState('')
  useEffect(() => {
    if (me) {
      setDisplayName(me.display_name)
      setBio(me.bio)
    }
  }, [me])
  const save = useMutation({
    mutationFn: () => platform.updateMe({ display_name: displayName, bio }),
    onSuccess: () => void client.invalidateQueries({ queryKey: ['me'] }),
  })
  const [current, setCurrent] = useState('')
  const [next, setNext] = useState('')
  const change = useMutation({
    mutationFn: () => platform.updateMe({ current_password: current, new_password: next }),
    onSuccess: () => {
      setCurrent('')
      setNext('')
    },
  })
  if (!me) return <Loading />
  const onSave = (e: FormEvent) => {
    e.preventDefault()
    save.mutate()
  }
  const onChange = (e: FormEvent) => {
    e.preventDefault()
    change.mutate()
  }
  return (
    <div className="flex max-w-xl flex-col gap-6">
      <Panel>
        <form onSubmit={onSave} className="flex flex-col gap-4">
          <h2 className="text-lg font-semibold tracking-tight">Your details</h2>
          <p className="text-sm text-muted">
            Signed in as <span className="font-mono">{me.username}</span>
            {me.email ? `, ${me.email}` : ''}
          </p>
          <Field label="Display name">
            <Input value={displayName} onChange={(e) => setDisplayName(e.target.value)} maxLength={40} />
          </Field>
          <Field label="About you">
            <Textarea value={bio} onChange={(e) => setBio(e.target.value)} maxLength={500} />
          </Field>
          <ErrorText error={save.error} />
          <div className="flex items-center gap-3">
            <Button type="submit" variant="primary" disabled={save.isPending}>
              Save
            </Button>
            <span role="status" className="text-sm text-win">{save.isSuccess ? 'Saved' : ''}</span>
          </div>
        </form>
      </Panel>
      <Panel>
        <form onSubmit={onChange} className="flex flex-col gap-4">
          <h2 className="text-lg font-semibold tracking-tight">Change password</h2>
          <Field label="Current password">
            <Input type="password" value={current} onChange={(e) => setCurrent(e.target.value)} autoComplete="current-password" />
          </Field>
          <Field
            label="New password (at least 10 characters)"
            error={next.length > 0 && next.length < 10 ? `${10 - next.length} more ${10 - next.length === 1 ? 'character' : 'characters'} needed.` : undefined}
          >
            <Input type="password" value={next} onChange={(e) => setNext(e.target.value)} autoComplete="new-password" />
          </Field>
          <p className="text-sm text-muted">Changing it signs you out everywhere else.</p>
          <ErrorText error={change.error} />
          <div className="flex items-center gap-3">
            <Button type="submit" disabled={!current || next.length < 10 || change.isPending}>
              Change password
            </Button>
            <span role="status" className="text-sm text-win">{change.isSuccess ? 'Password changed' : ''}</span>
          </div>
        </form>
      </Panel>
      <NotificationPrefs />
    </div>
  )
}

export function Profile() {
  usePageTitle('Profile')
  return (
    <div className="flex flex-col gap-6">
      <PageTitle>Profile</PageTitle>
      <Gate need="player">
        <ProfileForm />
      </Gate>
    </div>
  )
}
