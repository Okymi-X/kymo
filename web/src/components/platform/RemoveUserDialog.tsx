import { useMutation, useQueryClient } from '@tanstack/react-query'
import { useState } from 'react'
import { platform } from '../../api/platform'
import type { User } from '../../api/platformTypes'
import { Modal, ModalBody, ModalFooter, ModalHeader } from '../Modal'
import { Button, ErrorText, Input } from '../ui'

/** Removing an account for good: the organizer types the username, so it is never one stray click. */
export function RemoveUserDialog({ user, onClose }: { user: User; onClose: () => void }) {
  const client = useQueryClient()
  const [typed, setTyped] = useState('')
  const remove = useMutation({
    mutationFn: () => platform.deleteUser(user.id),
    onSuccess: () => {
      void client.invalidateQueries({ queryKey: ['users'] })
      onClose()
    },
  })
  const ready = typed.trim().toLowerCase() === user.username.toLowerCase()
  return (
    <Modal label={`Remove ${user.username}`} onClose={onClose} width="30rem">
      <ModalHeader title={`Remove ${user.username} from the platform?`} subtitle="This cannot be undone." />
      <ModalBody>
        <ul className="list-disc space-y-1 pl-5 text-sm text-muted">
          <li>The account, its sign in, sessions, tokens and notices are deleted.</li>
          <li>Its machines stop and its VPN profile is revoked.</li>
          <li>It leaves every event. In an event played alone, its solves and submissions go with it, and the scoreboard changes.</li>
          <li>If it owned a team, the longest standing member takes the team over. A team it was alone in is deleted. A team's own solves stay, with no name on them.</li>
        </ul>
        <p className="text-sm">
          To ban the account instead, close this and use Ban: it keeps the history and can be undone.
        </p>
        <label className="flex flex-col gap-1.5 text-sm">
          Type <span className="font-mono font-semibold">{user.username}</span> to confirm
          <Input value={typed} onChange={(e) => setTyped(e.target.value)} autoComplete="off" spellCheck={false} data-autofocus aria-label="Type the username to confirm" />
        </label>
        <ErrorText error={remove.error} />
      </ModalBody>
      <ModalFooter>
        <Button variant="ghost" onClick={onClose}>
          Cancel
        </Button>
        <Button variant="danger" onClick={() => remove.mutate()} disabled={!ready || remove.isPending}>
          Remove for good
        </Button>
      </ModalFooter>
    </Modal>
  )
}
