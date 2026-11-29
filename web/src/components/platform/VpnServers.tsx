import { useMutation, useQueryClient, type UseQueryResult } from '@tanstack/react-query'
import { Check, ChevronDown } from 'lucide-react'
import { useEffect, useId, useRef, useState, type KeyboardEvent } from 'react'
import { platform } from '../../api/platform'
import type { PlayerVpns } from '../../api/platformTypes'
import { blockedText } from '../../lib/labPool'
import { LoadMeter } from './LoadMeter'
import { ConfirmDialog } from '../ConfirmDialog'
import { ErrorText } from '../ui'

type Pooled = Extract<PlayerVpns, { pooled: true }>
type Host = Pooled['hosts'][number]

/** The player's VPN in an event spread over several: a dropdown of the servers with how full each
 *  is and which challenges it cannot run, so the player can decide whether switching is worth it.
 *  It sits inside "Your private network". Players never see the words lab host. Shows nothing for
 *  an event with one place. */
export function VpnServers({ slug, lab, onSwitched }: { slug: string; lab: UseQueryResult<PlayerVpns>; onSwitched?: (name: string) => void }) {
  const client = useQueryClient()
  const [target, setTarget] = useState<Host | null>(null)
  const [open, setOpen] = useState(false)
  const [active, setActive] = useState(0)
  // The VPN whose list of challenges it cannot run is open.
  const [names, setNames] = useState<number | null>(null)
  const root = useRef<HTMLDivElement>(null)
  const listId = useId()
  const move = useMutation({
    mutationFn: (id: number) => platform.switchVpn(slug, id),
    onSuccess: (data) => {
      client.setQueryData(['player-vpns', slug], data)
      onSwitched?.(target?.name ?? '')
      setTarget(null)
      void client.invalidateQueries({ queryKey: ['challenges', slug] })
      void client.invalidateQueries({ queryKey: ['vpn'] })
      void client.invalidateQueries({ queryKey: ['instance', slug] })
    },
  })
  useEffect(() => {
    if (!open) return
    const close = (e: Event) => {
      if (!root.current?.contains(e.target as Node)) setOpen(false)
    }
    document.addEventListener('pointerdown', close)
    return () => document.removeEventListener('pointerdown', close)
  }, [open])
  const data = lab.data
  if (!data) return lab.error ? <ErrorText error={lab.error} /> : null
  if (!data.pooled) return null
  const hosts = data.hosts
  const current = hosts.find((h) => h.id === data.current)
  const canSwitch = data.can_switch
  const pick = (h: Host) => {
    if (h.id === data.current || !h.available || !canSwitch) return
    setOpen(false)
    setTarget(h)
  }
  const onKeyDown = (e: KeyboardEvent) => {
    if (e.key === 'Escape') {
      setOpen(false)
    } else if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
      e.preventDefault()
      if (!open) {
        setOpen(true)
        return
      }
      setActive((i) => (e.key === 'ArrowDown' ? Math.min(hosts.length - 1, i + 1) : Math.max(0, i - 1)))
    } else if ((e.key === 'Enter' || e.key === ' ') && open) {
      e.preventDefault()
      pick(hosts[active])
    }
  }
  return (
    <section className="flex max-w-sm flex-col gap-1.5" aria-label="VPN server">
      <span className="text-xs font-medium text-muted">VPN server</span>
      <div ref={root} className="relative" onKeyDown={onKeyDown}>
        <button
          type="button"
          role="combobox"
          aria-haspopup="listbox"
          aria-expanded={open}
          aria-controls={listId}
          aria-label={`VPN server, ${current?.name ?? 'none'}`}
          onClick={() => {
            setActive(Math.max(0, hosts.findIndex((h) => h.id === data.current)))
            setOpen((v) => !v)
          }}
          className="flex w-full items-center gap-3 rounded-control border border-line bg-bg px-3 py-2 text-left text-sm transition-colors hover:border-accent/60 focus-visible:border-accent"
        >
          <span className="min-w-0 flex-1 truncate font-medium">{current?.name ?? 'Choose a VPN'}</span>
          {current && <LoadMeter percent={current.percent} label={`${current.name} ${current.percent}% full`} />}
          <ChevronDown size={16} aria-hidden="true" className={`shrink-0 text-muted transition-transform ${open ? 'rotate-180' : ''}`} />
        </button>
        {open && (
          <ul
            id={listId}
            role="listbox"
            aria-label="VPN servers"
            aria-activedescendant={`${listId}-${active}`}
            className="menu-pop absolute left-0 right-0 top-full z-20 mt-1 max-h-72 overflow-y-auto rounded-card border border-line bg-surface p-1 shadow-[var(--shadow-lift)]"
          >
            {hosts.map((h, i) => {
              const mine = h.id === data.current
              const off = !mine && (!h.available || !canSwitch)
              return (
                <li
                  key={h.id}
                  id={`${listId}-${i}`}
                  role="option"
                  aria-selected={mine}
                  aria-disabled={off || undefined}
                  onClick={() => pick(h)}
                  onMouseEnter={() => setActive(i)}
                  className={`flex cursor-pointer items-center gap-2 rounded-control px-2.5 py-2 text-sm ${i === active ? 'bg-line/60' : ''} ${off ? 'cursor-not-allowed opacity-60' : ''}`}
                >
                  <span className="flex min-w-0 flex-1 flex-col">
                    <span className="flex items-center gap-1.5 font-medium">
                      <span className="truncate">{h.name}</span>
                      {mine && <Check size={14} aria-hidden="true" className="shrink-0 text-accent" />}
                    </span>
                    {h.blocked.length === 0 ? (
                      <span className="truncate text-xs text-win">{blockedText(h.blocked)}</span>
                    ) : (
                      <>
                        <button
                          type="button"
                          aria-expanded={names === h.id}
                          aria-controls={`${listId}-names-${h.id}`}
                          onClick={(e) => {
                            e.stopPropagation()
                            setNames((cur) => (cur === h.id ? null : h.id))
                          }}
                          className="flex items-center gap-1 self-start text-xs text-muted hover:text-ink"
                        >
                          {blockedText(h.blocked)}
                          <ChevronDown size={12} aria-hidden="true" className={`transition-transform ${names === h.id ? 'rotate-180' : ''}`} />
                        </button>
                        {names === h.id && (
                          <ul id={`${listId}-names-${h.id}`} className="mt-0.5 list-disc pl-4 text-xs text-muted" aria-label={`Challenges ${h.name} cannot run`}>
                            {h.blocked.map((t) => (
                              <li key={t}>{t}</li>
                            ))}
                          </ul>
                        )}
                      </>
                    )}
                  </span>
                  <LoadMeter percent={h.percent} label={`${h.name} ${h.percent}% full`} />
                  {!mine && !h.available && <span className="text-xs text-muted">Full</span>}
                </li>
              )
            })}
          </ul>
        )}
      </div>
      {data.switch_note && <p className="text-xs text-muted">{data.switch_note}</p>}
      {data.team && <p className="text-xs text-muted">Your team uses one VPN; only the captain can switch it.</p>}
      <ErrorText error={move.error} />
      {target && (
        <ConfirmDialog
          title={`Switch to ${target.name}?`}
          message={`${target.name} is ${target.percent}% full.${target.blocked.length > 0 ? ` ${target.blocked.length} challenge${target.blocked.length === 1 ? '' : 's'} can't run there.` : ''} Your current profile stops working: download the one for ${target.name} and connect with it. You also get a new lab network.`}
          confirmLabel="Switch"
          pending={move.isPending}
          onConfirm={() => move.mutate(target.id)}
          onClose={() => setTarget(null)}
        />
      )}
    </section>
  )
}
