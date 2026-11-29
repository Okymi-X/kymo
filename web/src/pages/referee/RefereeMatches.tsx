import { Link } from 'react-router'
import { useTournaments } from '../../api/hooks'
import { DataTable, Empty, Loading, TD } from '../../components/platform/bits'
import { PageTitle, StatusPill } from '../../components/ui'
import { formatLabel } from '../../lib/labels'
import { usePageTitle } from '../../lib/usePageTitle'

/** The tournaments a referee can record results in. Recording happens on the tournament page,
 *  where the server allows it only to those with the referee permission. */
export function RefereeMatches() {
  usePageTitle('Matches')
  const q = useTournaments()
  if (q.isPending) return <Loading />
  const list = q.data ?? []
  return (
    <div className="flex flex-col gap-4">
      <PageTitle>Matches</PageTitle>
      {list.length === 0 ? (
        <Empty>No tournament is open yet.</Empty>
      ) : (
        <DataTable caption="Tournaments" head={['Tournament', 'Format', 'Status', '']}>
          {list.map((t) => (
            <tr key={t.id}>
              <td className={`${TD} font-medium`}>{t.name}</td>
              <td className={`${TD} text-muted`}>{formatLabel[t.format]}</td>
              <td className={TD}>
                <StatusPill status={t.status} paused={t.paused} />
              </td>
              <td className={TD}>
                <Link to={`/t/${t.slug}`} className="font-medium text-accent hover:underline">
                  Open
                </Link>
              </td>
            </tr>
          ))}
        </DataTable>
      )}
    </div>
  )
}
