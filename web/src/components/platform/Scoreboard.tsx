import { keepPreviousData, useQuery } from '@tanstack/react-query'
import { Check, Crown, Medal, Snowflake } from 'lucide-react'
import { useState } from 'react'
import { BOARD_PAGE, platform } from '../../api/platform'
import { useEventStream } from '../../api/platformHooks'
import type { BoardRow, UnitLabel } from '../../api/platformTypes'
import { viewRange } from '../../lib/paging'
import { timeAgo } from '../../lib/time'
import { fraction, share, unitCount, unitHeading } from '../../lib/units'
import { Avatar } from '../Avatar'
import { Pager } from '../Pager'
import { Button, ErrorText } from '../ui'
import { Empty, Loading } from './bits'
import { ScoreChart } from './ScoreChart'

/** How each of the three places looks: the step it stands on, its tint and its mark. */
const PLACES = {
  1: { step: 'h-20', tint: 'border-warning/60 bg-warning/10', badge: 'bg-warning text-bg', bar: 'bg-warning/30', icon: Crown, avatar: 56 },
  2: { step: 'h-14', tint: 'border-line bg-surface', badge: 'bg-muted text-bg', bar: 'bg-muted/25', icon: Medal, avatar: 44 },
  3: { step: 'h-10', tint: 'border-line bg-surface', badge: 'bg-warning/60 text-bg', bar: 'bg-warning/15', icon: Medal, avatar: 44 },
} as const

function Place({ row, place, mine, total, unit }: { row: BoardRow; place: 1 | 2 | 3; mine: number | null; total: number; unit: UnitLabel }) {
  const look = PLACES[place]
  const Icon = look.icon
  return (
    <li className={`flex flex-col ${place === 1 ? 'sm:order-2' : place === 2 ? 'sm:order-1' : 'sm:order-3'} justify-end`}>
      <div className={`relative flex flex-col items-center gap-2 rounded-card border px-4 pb-4 pt-7 text-center ${look.tint} ${place === 1 ? 'shadow-[var(--shadow-card)]' : ''}`}>
        <span className={`absolute -top-3.5 flex size-7 items-center justify-center rounded-full ${look.badge}`} aria-label={`Rank ${row.rank}`}>
          <Icon size={15} aria-hidden="true" />
        </span>
        <Avatar name={row.avatar_seed || row.name} size={look.avatar} />
        <span className="w-full min-w-0">
          <span className={`block truncate font-semibold ${place === 1 ? 'text-lg' : ''}`} title={row.name}>
            {row.name}
          </span>
          {row.participant_id === mine && <span className="text-xs text-accent">you</span>}
        </span>
        <span className={`font-mono font-semibold tabular-nums ${place === 1 ? 'text-3xl' : 'text-2xl'}`}>{row.points}</span>
        <span className="text-xs text-muted">
          {unitHeading(unit)} {fraction(row.done, total)}
          {row.last_solve_at ? ` · ${timeAgo(row.last_solve_at)}` : ''}
        </span>
      </div>
      <div aria-hidden="true" className={`mx-3 hidden rounded-b-control sm:flex sm:items-center sm:justify-center ${look.step} ${look.bar}`}>
        <span className="font-mono text-2xl font-semibold text-ink/30">{row.rank}</span>
      </div>
    </li>
  )
}

/** The three in front on a podium: first in the middle and highest, second on its left, third on its right. */
function Podium({ rows, mine, total, unit }: { rows: BoardRow[]; mine: number | null; total: number; unit: UnitLabel }) {
  return (
    <ol aria-label="Top three" className="grid items-end gap-5 pt-3 sm:grid-cols-3 sm:gap-3">
      {rows.map((row, i) => (
        <Place key={row.participant_id} row={row} place={(i + 1) as 1 | 2 | 3} mine={mine} total={total} unit={unit} />
      ))}
    </ol>
  )
}

export function Scoreboard({ slug }: { slug: string }) {
  useEventStream(slug, true)
  const [page, setPage] = useState(1)
  // The server sends one page of 100. The first page is the top 100, and it reloads by itself, so the standings move without a click.
  const q = useQuery({ queryKey: ['scoreboard', slug, page], queryFn: () => platform.scoreboard(slug, page), refetchInterval: 30_000, placeholderData: keepPreviousData })
  const [grid, setGrid] = useState(false)
  if (q.isPending) return <Loading label="Loading scoreboard" />
  if (q.error) return <ErrorText error={q.error} />
  const board = q.data
  if (board.participants === 0) return <Empty>Nobody has registered yet.</Empty>
  const challenges = board.challenges && board.challenges.length > 0 && board.challenges.length <= 40 ? board.challenges : null
  // The server says which row is the caller's, so the board needs no second request to mark "you".
  const mine = board.mine?.participant_id ?? null
  // Every row counts flags and answers out of the same total: the units of the challenges players can see.
  const { total, unit } = board
  const rows = board.rows
  // The podium is the top of the ranking, so it belongs to the first page.
  const podium = board.page === 1 && rows.length >= 3 ? rows.slice(0, 3) : []
  const range = viewRange(board.participants, board.page, board.per_page || BOARD_PAGE)
  const mineOffPage = board.mine && !rows.some((r) => r.participant_id === board.mine?.participant_id) ? board.mine : null
  return (
    <div className="flex flex-col gap-5">
      {board.frozen_at && (
        <p role="status" className="flex items-center gap-2 rounded-control border border-line bg-surface px-3 py-2 text-sm text-muted">
          <Snowflake size={15} aria-hidden="true" className="text-accent" />
          Frozen at {new Date(board.frozen_at * 1000).toLocaleString([], { dateStyle: 'medium', timeStyle: 'short' })}. The final board appears when the event ends; until then it hides everyone's later points, yours included.
        </p>
      )}
      {podium.length > 0 && <Podium rows={podium} mine={mine} total={total} unit={unit} />}
      {!board.public && <p className="text-sm text-muted">Only registered players and staff see this board.</p>}
      <div className="flex flex-col gap-3">
        {challenges && (
          <div className="flex justify-end">
            <Button variant="ghost" aria-pressed={grid} onClick={() => setGrid((v) => !v)}>
              {grid ? 'Hide challenge grid' : 'Show challenge grid'}
            </Button>
          </div>
        )}
        {mineOffPage && (
          <p className="flex flex-wrap items-center gap-x-3 gap-y-1 rounded-card border border-accent/40 bg-accent/5 px-4 py-2.5 text-sm">
            <span className="font-medium text-accent">Your place</span>
            <span className="font-mono font-semibold tabular-nums">#{mineOffPage.rank}</span>
            <span className="font-medium">{mineOffPage.name}</span>
            <span className="ml-auto font-mono font-semibold tabular-nums">{mineOffPage.points}</span>
          </p>
        )}
        <div className={`overflow-x-auto rounded-card border border-line bg-surface ${q.isPlaceholderData ? 'opacity-60' : ''}`} aria-busy={q.isPlaceholderData}>
          <table className="w-full text-sm sm:min-w-[26rem]">
            <caption className="sr-only">Scoreboard</caption>
            <thead>
              <tr className="border-b border-line text-left text-xs text-muted">
                <th scope="col" className="w-14 px-4 py-3 font-medium">#</th>
                <th scope="col" className="px-2 py-3 font-medium">{board.mode === 'team' ? 'Team' : 'Player'}</th>
                <th scope="col" className="hidden px-4 py-3 font-medium sm:table-cell">{unitHeading(unit)}</th>
                <th scope="col" className="px-4 py-3 text-right font-medium">Points</th>
                <th scope="col" className="hidden px-4 py-3 text-right font-medium md:table-cell">Last solve</th>
                {grid &&
                  challenges?.map((c, i) => (
                    <th key={c.id} scope="col" title={c.title} className="hidden w-8 px-1 py-3 text-center font-mono text-[11px] font-medium lg:table-cell">
                      {i + 1}
                    </th>
                  ))}
              </tr>
            </thead>
            <tbody>
              {rows.map((row) => {
                const you = row.participant_id === mine
                return (
                  <tr key={row.participant_id} className={`border-b border-line last:border-0 ${you ? 'bg-accent/5' : ''}`}>
                    <td className={`px-4 py-3 font-mono tabular-nums ${row.rank <= 3 ? 'font-semibold text-ink' : 'text-muted'}`}>{row.rank}</td>
                    <td className="max-w-0 px-2 py-2.5 sm:max-w-[16rem]">
                      <span className="flex min-w-0 items-center gap-2.5">
                        <Avatar name={row.avatar_seed || row.name} size={24} />
                        <span className="block min-w-0 truncate font-medium" title={row.name}>{row.name}</span>
                        {you && <span className="text-xs text-accent">you</span>}
                      </span>
                    </td>
                    <td className="hidden w-2/5 px-4 py-3 sm:table-cell">
                      <span className="flex items-center gap-3">
                        <span aria-hidden="true" className="h-1.5 flex-1 overflow-hidden rounded-full bg-line">
                          <span className="block h-full rounded-full bg-accent" style={{ width: `${share(row.done, total)}%` }} />
                        </span>
                        <span className="w-14 text-right font-mono text-xs tabular-nums text-muted" title={`${unitCount(row.done, unit)} of ${total}`}>
                          {fraction(row.done, total)}
                        </span>
                      </span>
                    </td>
                    <td className="px-4 py-3 text-right font-mono font-semibold tabular-nums">{row.points}</td>
                    <td className="hidden px-4 py-3 text-right text-muted md:table-cell">{row.last_solve_at ? timeAgo(row.last_solve_at) : '·'}</td>
                    {grid &&
                      challenges?.map((c) => (
                        <td key={c.id} className="hidden px-1 py-3 text-center lg:table-cell">
                          {row.solved?.includes(c.id) ? <Check size={14} aria-label={`Solved ${c.title}`} className="mx-auto text-win" /> : null}
                        </td>
                      ))}
                  </tr>
                )
              })}
            </tbody>
          </table>
        </div>
        <Pager page={range.pages > 1 ? Math.min(board.page, range.pages) : 1} pages={range.pages} from={range.from} to={range.to} total={board.participants} onChange={setPage} noun={board.mode === 'team' ? 'teams' : 'players'} />
        <p className="text-center text-xs text-muted">The standings reload by themselves every 30 seconds.</p>
      </div>
      <ScoreChart slug={slug} />
    </div>
  )
}
