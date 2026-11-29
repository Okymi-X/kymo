import { useQuery } from '@tanstack/react-query'
import { Link } from 'react-router'
import { platform } from '../../api/platform'
import { DataTable, Empty, Loading, StatePill, TD } from '../../components/platform/bits'
import { PageTitle } from '../../components/ui'
import { usePageTitle } from '../../lib/usePageTitle'

/** The events whose scoreboard a referee may see before it is published. */
export function RefereeScoreboards() {
  usePageTitle('Scoreboards')
  const q = useQuery({ queryKey: ['events'], queryFn: platform.events })
  if (q.isPending) return <Loading />
  const list = (q.data ?? []).filter((e) => e.kind === 'jeopardy')
  return (
    <div className="flex flex-col gap-4">
      <PageTitle>Scoreboards</PageTitle>
      {list.length === 0 ? (
        <Empty>No event is open yet.</Empty>
      ) : (
        <DataTable caption="Events" head={['Event', 'State', '']}>
          {list.map((e) => (
            <tr key={e.id}>
              <td className={`${TD} font-medium`}>{e.name}</td>
              <td className={TD}>
                <StatePill state={e.effective_state} />
              </td>
              <td className={TD}>
                <Link to={`/e/${e.slug}`} className="font-medium text-accent hover:underline">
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
