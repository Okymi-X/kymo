import { Fragment, useEffect, useMemo, useRef, useState, type KeyboardEvent } from 'react'
import { Search } from 'lucide-react'
import { useNavigate } from 'react-router'
import { api, session, useCanMonitor, useIsAdmin, useWho } from '../api/client'
import { useTournaments } from '../api/hooks'
import { useCan, useEvents } from '../api/platformHooks'
import { filterCommands, type Command } from '../lib/palette'

function Key({ children }: { children: string }) {
  return <kbd className="rounded border border-line bg-bg px-1.5 py-0.5 font-mono text-[0.6875rem] leading-none">{children}</kbd>
}

export function CommandPalette({ open, onClose }: { open: boolean; onClose: () => void }) {
  const ref = useRef<HTMLDialogElement>(null)
  const [query, setQuery] = useState('')
  const [active, setActive] = useState(0)
  const navigate = useNavigate()
  const admin = useIsAdmin()
  const who = useWho()
  const monitor = useCanMonitor()
  const tickets = useCan('handle_tickets')
  const { data } = useTournaments()
  const events = useEvents().data

  const commands = useMemo<Command[]>(() => {
    const go = (path: string) => () => navigate(path)
    const signOut = () => {
      void api.logout().catch(() => undefined)
      session.clear()
      navigate('/')
    }
    const list: Command[] = [
      { id: 'events', label: 'Events', group: 'Pages', run: go('/events') },
      { id: 'home', label: 'All tournaments', group: 'Pages', run: go('/') },
      { id: 'ladder', label: 'Ladder', group: 'Pages', run: go('/ladder') },
    ]
    if (who) {
      list.push({ id: 'team', label: 'My team', group: 'Pages', run: go('/team') })
      list.push({ id: 'profile', label: 'Profile', group: 'Pages', run: go('/profile') })
    }
    if (admin) {
      list.push({ id: 'manage', label: 'Manage events', group: 'Pages', run: go('/organizer/events') })
      list.push({ id: 'users', label: 'Users', group: 'Pages', run: go('/organizer/users') })
      list.push({ id: 'permissions', label: 'Permissions', group: 'Pages', run: go('/organizer/permissions') })
      list.push({ id: 'ops', label: 'Operations', group: 'Pages', run: go('/organizer/ops') })
      list.push({ id: 'labs', label: 'Lab hosts', group: 'Pages', run: go('/organizer/labs') })
      list.push({ id: 'appearance', label: 'Appearance', group: 'Pages', run: go('/organizer/appearance') })
      list.push({ id: 'tokens', label: 'API tokens', group: 'Pages', run: go('/organizer/tokens') })
    }
    if (tickets) list.push({ id: 'help-requests', label: 'Help requests', group: 'Pages', run: go('/organizer/help') })
    if (monitor) list.push({ id: 'monitor', label: 'Monitor', group: 'Pages', run: go('/organizer/monitor') })
    // Tournament events are listed with the tournaments below; the rest are Jeopardy events.
    for (const e of events ?? []) {
      if (e.kind === 'jeopardy') list.push({ id: `e-${e.id}`, label: e.name, hint: e.effective_state.replace('_', ' '), group: 'Events', run: go(`/e/${e.slug}`) })
    }
    for (const t of data ?? []) list.push({ id: `t-${t.id}`, label: t.name, hint: t.status, group: 'Tournaments', run: go(`/t/${t.slug}`) })
    if (admin || who) {
      list.push({ id: 'out', label: 'Sign out', group: 'Account', run: signOut })
    } else {
      list.push({ id: 'in', label: 'Sign in', group: 'Account', run: go('/signin') })
      list.push({ id: 'org', label: 'Organizer sign in', group: 'Account', run: go('/login') })
    }
    const order = ['Pages', 'Events', 'Tournaments', 'Account']
    return list.sort((a, b) => order.indexOf(a.group ?? '') - order.indexOf(b.group ?? ''))
  }, [data, events, admin, who, monitor, tickets, navigate])

  const results = useMemo(() => filterCommands(commands, query), [commands, query])

  useEffect(() => {
    document.getElementById(results[active] ? `palette-${results[active].id}` : '')?.scrollIntoView({ block: 'nearest' })
  }, [active, results])

  useEffect(() => {
    const dialog = ref.current
    if (!dialog) return
    if (open && !dialog.open) {
      setQuery('')
      setActive(0)
      dialog.showModal()
    } else if (!open && dialog.open) {
      dialog.close()
    }
  }, [open])

  const choose = (command: Command | undefined) => {
    if (!command) return
    onClose()
    command.run()
  }

  const onKeyDown = (e: KeyboardEvent) => {
    if (e.key === 'ArrowDown') {
      e.preventDefault()
      setActive((i) => Math.min(i + 1, results.length - 1))
    } else if (e.key === 'ArrowUp') {
      e.preventDefault()
      setActive((i) => Math.max(i - 1, 0))
    } else if (e.key === 'Enter') {
      e.preventDefault()
      choose(results[active])
    }
  }

  return (
    <dialog
      ref={ref}
      onClose={onClose}
      onClick={(e) => e.target === ref.current && onClose()}
      aria-label="Command palette"
      className="mx-auto mt-[15vh] w-[min(92vw,32rem)] rounded-card border border-line bg-surface p-0 text-ink"
    >
      <div className="flex items-center gap-3 border-b border-line px-4">
        <Search size={16} aria-hidden="true" className="shrink-0 text-muted" />
      <input
        role="combobox"
        aria-expanded="true"
        aria-controls="palette-list"
        aria-activedescendant={results[active] ? `palette-${results[active].id}` : undefined}
        value={query}
        onChange={(e) => {
          setQuery(e.target.value)
          setActive(0)
        }}
        onKeyDown={onKeyDown}
        placeholder="Search events, tournaments and pages"
        className="h-12 w-full bg-transparent text-base placeholder:text-muted focus:outline-none focus-visible:outline-none focus-visible:shadow-[inset_0_-2px_0_var(--color-accent)]"
      />
      </div>
      <ul id="palette-list" role="listbox" className="palette-scroll max-h-[22rem] overflow-y-auto p-1.5">
        {results.length === 0 && <li className="px-3 py-6 text-center [overflow-wrap:anywhere] text-muted">Nothing matches &ldquo;{query.length > 60 ? `${query.slice(0, 60)}...` : query}&rdquo;</li>}
        {results.map((c, i) => (
          <Fragment key={c.id}>
            {c.group && c.group !== results[i - 1]?.group && (
              <li role="presentation" className="px-3 pb-1 pt-2.5 text-xs font-medium uppercase tracking-wider text-muted first:pt-1">
                {c.group}
              </li>
            )}
            <li
              id={`palette-${c.id}`}
              role="option"
              aria-selected={i === active}
              onMouseMove={() => setActive(i)}
              onClick={() => choose(c)}
              className={`flex cursor-pointer items-center justify-between gap-3 rounded-control px-3 py-2 ${i === active ? 'bg-accent/10 text-ink ring-1 ring-inset ring-accent/30' : ''}`}
            >
              <span className="truncate">{c.label}</span>
              {c.hint && <span className="shrink-0 rounded-full border border-line px-2 py-0.5 text-xs text-muted">{c.hint}</span>}
            </li>
          </Fragment>
        ))}
      </ul>
      <p className="flex flex-wrap items-center gap-x-4 gap-y-1 border-t border-line px-4 py-2 text-xs text-muted">
        <span className="flex items-center gap-1.5"><Key>Up</Key><Key>Down</Key> move</span>
        <span className="flex items-center gap-1.5"><Key>Enter</Key> open</span>
        <span className="flex items-center gap-1.5"><Key>Esc</Key> close</span>
      </p>
    </dialog>
  )
}
