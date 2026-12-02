import { useQuery } from '@tanstack/react-query'
import { Check, Lock } from 'lucide-react'
import { useMemo } from 'react'
import { useSearchParams } from 'react-router'
import { platform } from '../../api/platform'
import { useEventStream } from '../../api/platformHooks'
import { groupByCategory, unlockText } from '../../lib/platform'
import { ErrorText } from '../ui'
import { Empty, Loading } from './bits'
import { ChallengeDialog } from './ChallengeDialog'

export function ChallengeBoard({ slug, vpn = false, labHost = null }: { slug: string; vpn?: boolean; labHost?: number | null }) {
  useEventStream(slug, true)
  const q = useQuery({ queryKey: ['challenges', slug], queryFn: () => platform.challenges(slug), refetchInterval: 20_000 })
  // The open challenge lives in the URL (?challenge=<id>), so a refresh keeps it open and Back
  // closes it. The header's instance icon links here the same way.
  const [params, setParams] = useSearchParams()
  const roundLocked = q.data?.event?.round_locked === true
  const shownId = Number(params.get('challenge')) || null
  const openChallenge = (id: number) =>
    setParams((prev) => {
      const next = new URLSearchParams(prev)
      next.set('challenge', String(id))
      return next
    })
  const close = () => {
    if (params.has('challenge')) {
      setParams(
        (prev) => {
          const next = new URLSearchParams(prev)
          next.delete('challenge')
          return next
        },
        { replace: true },
      )
    }
  }
  const groups = useMemo(() => (q.data ? groupByCategory(q.data.categories, q.data.challenges) : []), [q.data])
  if (q.isPending) return <Loading label="Loading challenges" />
  // A failed refresh must not replace a board that is on screen: an open challenge would vanish with the flag being typed.
  if (q.error && !q.data) return <ErrorText error={q.error} />
  const selected = q.data?.challenges.find((c) => c.id === shownId)
  const category = groups.find((g) => g.challenges.some((c) => c.id === shownId))?.category.name ?? ''
  if (groups.length === 0) return <Empty>No challenges are visible yet.</Empty>
  return (
    <div className="flex flex-col gap-8">
      {groups.map(({ category: cat, challenges }) => (
        <section key={cat.id} aria-labelledby={`cat-${cat.id}`} className="flex flex-col gap-3">
          <h2 id={`cat-${cat.id}`} className="text-sm font-semibold uppercase tracking-wide text-muted">
            {cat.name}
          </h2>
          <ul className="grid gap-3 sm:grid-cols-2 lg:grid-cols-3">
            {challenges.map((c) => (
              <li key={c.id}>
                <button
                  type="button"
                  onClick={() => openChallenge(c.id)}
                  className={`flex h-full w-full flex-col gap-2 rounded-card border p-4 text-left transition-[transform,box-shadow] hover:shadow-[var(--shadow-lift)] active:scale-[0.99] ${c.solved ? 'border-win/50 bg-win/5' : c.locked ? 'border-dashed border-line bg-surface' : 'border-line bg-surface'} ${c.status !== 'open' && !c.solved ? 'opacity-70' : ''}`}
                >
                  <span className="flex items-start justify-between gap-2">
                    <span className="font-medium">{c.title}</span>
                    {c.solved ? (
                      <Check size={18} aria-label="Solved" className="shrink-0 text-win" />
                    ) : c.locked ? (
                      <Lock size={16} aria-label="Locked" className="shrink-0 text-muted" />
                    ) : c.status === 'closed' ? (
                      <Lock size={16} aria-label="Closed" className="shrink-0 text-muted" />
                    ) : null}
                  </span>
                  <span className="mt-auto flex items-center justify-between text-sm text-muted">
                    <span className="font-mono tabular-nums text-ink">{c.points} pts</span>
                    <span>
                      {c.locked
                        ? roundLocked
                          ? 'Not in this round'
                          : unlockText(c.requires)
                        : c.kind === 'dfir'
                          ? `${c.items.filter((i) => i.solved).length} of ${c.items.length} answered`
                          : `${c.solved_by} ${c.solved_by === 1 ? 'solve' : 'solves'}`}
                    </span>
                  </span>
                </button>
              </li>
            ))}
          </ul>
        </section>
      ))}
      {selected && <ChallengeDialog slug={slug} roundLocked={roundLocked} challenge={selected} category={category} vpn={vpn} labHost={labHost} onClose={close} />}
    </div>
  )
}
