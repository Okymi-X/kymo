import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { useState } from 'react'
import { platform } from '../../api/platform'
import type { Participant } from '../../api/platformTypes'
import { DisqualifyDialog } from '../../components/platform/DisqualifyDialog'
import { DataTable, Empty, Loading, Pill, TD } from '../../components/platform/bits'
import { Button, ErrorText, PageTitle, Select } from '../../components/ui'
import { timeAgo } from '../../lib/time'
import { usePageTitle } from '../../lib/usePageTitle'

/** The players or teams of an event, with the one action a referee has here. Reads and acts only
 *  through the disqualify permission: the server refuses everything else. */
export function RefereePlayers() {
  usePageTitle('Players')
  const client = useQueryClient()
  const events = useQuery({ queryKey: ['referee-events'], queryFn: platform.refereeEvents })
  const [picked, setPicked] = useState<number | null>(null)
  const list = events.data ?? []
  const eventId = picked ?? list[0]?.id ?? null
  const event = list.find((e) => e.id === eventId) ?? null
  const key = ['referee-participants', eventId]
  const rows = useQuery({ queryKey: key, queryFn: () => platform.refereeParticipants(eventId as number), enabled: eventId !== null, refetchInterval: 20_000 })
  const [disqualifying, setDisqualifying] = useState<Participant | null>(null)
  const done = () => {
    void client.invalidateQueries({ queryKey: key })
    void client.invalidateQueries({ queryKey: ['scoreboard'] })
  }
  const reinstate = useMutation({ mutationFn: (p: Participant) => platform.reinstateParticipant(eventId as number, p.id), onSuccess: done })
  if (events.isPending) return <Loading />
  const team = event?.mode === 'team'
  return (
    <div className="flex flex-col gap-4">
      <PageTitle>Players</PageTitle>
      {list.length === 0 ? (
        <Empty>No event is open yet.</Empty>
      ) : (
        <>
          <Select className="w-72" value={eventId ?? ''} onChange={(e) => setPicked(Number(e.target.value))} aria-label="Event">
            {list.map((e) => (
              <option key={e.id} value={e.id}>
                {e.name}
              </option>
            ))}
          </Select>
          {rows.isPending ? (
            <Loading />
          ) : (rows.data ?? []).length === 0 ? (
            <Empty>Nobody has registered in this event.</Empty>
          ) : (
            <DataTable caption="Players" head={[team ? 'Team' : 'Player', 'Members', 'Registered', '']}>
              {(rows.data ?? []).map((p) => (
                <tr key={p.id}>
                  <td className={`${TD} font-medium`}>
                    {p.name}
                    {p.disqualified_at !== null && (
                      <span className="ml-2" title={p.disqualified_reason}>
                        <Pill tone="text-danger">Disqualified</Pill>
                      </span>
                    )}
                  </td>
                  <td className={`${TD} font-mono tabular-nums`}>{p.members}</td>
                  <td className={`${TD} text-muted`}>{timeAgo(p.registered_at)}</td>
                  <td className={TD}>
                    {p.disqualified_at === null ? (
                      <Button variant="danger" onClick={() => setDisqualifying(p)} aria-label={`Disqualify ${p.name}`}>
                        Disqualify
                      </Button>
                    ) : (
                      <Button onClick={() => reinstate.mutate(p)} disabled={reinstate.isPending} aria-label={`Reinstate ${p.name}`}>
                        Reinstate
                      </Button>
                    )}
                  </td>
                </tr>
              ))}
            </DataTable>
          )}
          <ErrorText error={reinstate.error} />
        </>
      )}
      {disqualifying && eventId !== null && (
        <DisqualifyDialog
          eventId={eventId}
          team={team}
          participant={disqualifying}
          onDone={() => {
            setDisqualifying(null)
            done()
          }}
          onClose={() => setDisqualifying(null)}
        />
      )}
    </div>
  )
}
