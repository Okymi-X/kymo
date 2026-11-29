import { useMutation } from '@tanstack/react-query'
import { useState } from 'react'
import { platform } from '../../api/platform'
import type { Participant } from '../../api/platformTypes'
import { Modal, ModalBody, ModalCancel, ModalFooter, ModalHeader, modalForm } from '../Modal'
import { Button, ErrorText, Field, Input } from '../ui'

/** Asks why, then disqualifies the participant. The server checks the permission and writes the
 *  audit entry; this only collects the reason. Shared by the organizer's and the referee's lists. */
export function DisqualifyDialog({ eventId, team, participant, onDone, onClose }: { eventId: number; team: boolean; participant: Participant; onDone: () => void; onClose: () => void }) {
  const [reason, setReason] = useState('')
  const run = useMutation({
    mutationFn: () => platform.disqualifyParticipant(eventId, participant.id, reason.trim()),
    onSuccess: onDone,
  })
  return (
    <Modal label={`Disqualify ${participant.name}`} onClose={onClose} width="28rem">
      <form
        className={modalForm}
        onSubmit={(e) => {
          e.preventDefault()
          if (reason.trim()) run.mutate()
        }}
      >
        <ModalHeader title={`Disqualify ${participant.name}?`} />
        <ModalBody>
          <p className="text-muted">
            {participant.name} leaves the scoreboard and can no longer play in this event. Their running instances stop and their VPN access is revoked. You can reinstate them later. The reason is kept in the audit log
            {team ? ', and the whole team is disqualified' : ''}.
          </p>
          <Field label="Reason">
            <Input value={reason} onChange={(e) => setReason(e.target.value)} maxLength={200} autoFocus placeholder="What they did" />
          </Field>
          <ErrorText error={run.error} />
        </ModalBody>
        <ModalFooter>
          <ModalCancel />
          <Button type="submit" variant="danger" disabled={!reason.trim() || run.isPending}>
            Disqualify
          </Button>
        </ModalFooter>
      </form>
    </Modal>
  )
}
