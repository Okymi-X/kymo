import { Link } from 'react-router'
import { useMyPermissions } from '../../api/platformHooks'
import { Panel } from '../../components/platform/bits'
import { PageTitle } from '../../components/ui'
import { REF_LINKS } from '../../lib/referee'
import { usePageTitle } from '../../lib/usePageTitle'

/** The referee console's first page: what this account can do here. */
export function RefereeHome() {
  usePageTitle('Referee')
  const mine = useMyPermissions()
  const granted = new Set(mine.data?.permissions ?? [])
  const links = REF_LINKS.filter((l) => granted.has(l.needs))
  return (
    <div className="flex flex-col gap-6">
      <PageTitle>Referee console</PageTitle>
      {links.length === 0 ? (
        <p className="text-sm text-muted">Nothing is open to this account yet. An organizer can grant what a referee may do on the permissions page.</p>
      ) : (
        <div className="grid gap-4 sm:grid-cols-2">
          {links.map((l) => (
            <Link key={l.to} to={l.to} className="block focus:outline-none">
              <Panel className="flex h-full flex-col gap-1 transition-colors hover:bg-line/30">
                <span className="font-semibold">{l.label}</span>
                <span className="text-sm text-muted">{l.about}</span>
              </Panel>
            </Link>
          ))}
        </div>
      )}
    </div>
  )
}
