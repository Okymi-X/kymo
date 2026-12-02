import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { useState } from 'react'
import { platform } from '../../api/platform'
import type { Role } from '../../api/platformTypes'
import { DataTable, Empty, Gate, Loading, Pill, TD, Toggle } from '../../components/platform/bits'
import { CreateUserDialog } from '../../components/platform/CreateUserDialog'
import { EditUserDialog } from '../../components/platform/EditUserDialog'
import { RemoveUserDialog } from '../../components/platform/RemoveUserDialog'
import { ConfirmDialog } from '../../components/ConfirmDialog'
import type { User } from '../../api/platformTypes'
import { Pager } from '../../components/Pager'
import { Button, ErrorText, Input, PageTitle, SearchField, Select } from '../../components/ui'
import { timeAgo } from '../../lib/time'
import { usePageTitle } from '../../lib/usePageTitle'

const ROLES: Role[] = ['player', 'referee', 'monitor', 'admin']

function Contact() {
  const client = useQueryClient()
  const q = useQuery({ queryKey: ['contact'], queryFn: platform.contact })
  const [text, setText] = useState<string | null>(null)
  const save = useMutation({
    mutationFn: (v: string) => platform.setContact(v),
    onSuccess: async () => {
      await client.invalidateQueries({ queryKey: ['contact'] })
      void client.invalidateQueries({ queryKey: ['sign-ups-open'] })
      setText(null)
    },
  })
  if (!q.data) return null
  const value = text ?? q.data.contact
  return (
    <details className="rounded-card border border-line bg-surface px-4 py-3">
      <summary className="cursor-pointer text-sm font-medium">Contact shown to visitors{value ? <span className="ml-2 font-normal text-muted">{value}</span> : null}</summary>
      <div className="mt-3 flex flex-col gap-2">
        <div className="flex gap-2">
          <Input value={value} onChange={(e) => setText(e.target.value)} maxLength={200} aria-label="Contact for visitors" placeholder="organizers@example.org" className="min-w-0 flex-1" />
          <Button onClick={() => save.mutate(value)} disabled={text === null || save.isPending}>
            Save
          </Button>
        </div>
        <p className="text-xs text-muted">An email or chat handle, shown to visitors who cannot sign up.</p>
        <ErrorText error={save.error} />
      </div>
    </details>
  )
}

function Registration() {
  const client = useQueryClient()
  const key = ['registration-open']
  const q = useQuery({ queryKey: key, queryFn: platform.registrationOpen })
  // The checkbox follows the click at once. It goes back to what the server says once the
  // request has finished, so a refusal puts it back where it was.
  const [local, setLocal] = useState<boolean | null>(null)
  const set = useMutation({
    mutationFn: (open: boolean) => platform.setRegistrationOpen(open),
    onSettled: async () => {
      await client.invalidateQueries({ queryKey: key })
      void client.invalidateQueries({ queryKey: ['sign-ups-open'] })
      setLocal(null)
    },
  })
  if (!q.data) return null
  const open = local ?? q.data.open
  return (
    <div className="flex flex-wrap items-center justify-between gap-3 rounded-card border border-line bg-surface px-4 py-3">
      <Toggle
        label={open ? 'Sign-ups open' : 'Sign-ups closed'}
        checked={open}
        onChange={(v) => {
          setLocal(v)
          set.mutate(v)
        }}
      />
      <span className="text-xs text-muted">{open ? 'Anyone can create an account.' : 'Only you create accounts.'}</span>
      <ErrorText error={set.error} />
    </div>
  )
}

function Body() {
  const [q, setQ] = useState('')
  const [page, setPage] = useState(1)
  const [creating, setCreating] = useState(false)
  const [editing, setEditing] = useState<User | null>(null)
  const [removing, setRemoving] = useState<User | null>(null)
  const client = useQueryClient()
  const users = useQuery({ queryKey: ['users', q, page], queryFn: () => platform.users({ q: q.trim() || undefined, page }) })
  const update = useMutation({
    mutationFn: (v: { id: number; role?: Role; banned?: boolean }) => platform.updateUser(v.id, { role: v.role, banned: v.banned }),
    onSuccess: () => {
      setPromoting(null)
      void client.invalidateQueries({ queryKey: ['users'] })
    },
  })
  // Making someone an admin hands them the whole platform: asked first, never on one stray pick.
  const [promoting, setPromoting] = useState<User | null>(null)
  const changeRole = (u: User, role: Role) => (role === 'admin' ? setPromoting(u) : update.mutate({ id: u.id, role }))
  const data = users.data
  const pages = data ? Math.max(1, Math.ceil(data.total / data.per_page)) : 1
  return (
    <div className="flex flex-col gap-6">
      <Registration />
      <Contact />
      <div className="flex flex-wrap items-center justify-between gap-3">
        <SearchField
          label="Search users"
          placeholder="Search by name"
          value={q}
          onChange={(e) => {
            setQ(e.target.value)
            setPage(1)
          }}
          className="w-full max-w-sm"
        />
        <Button variant="primary" onClick={() => setCreating(true)}>
          Create account
        </Button>
      </div>
      {creating && <CreateUserDialog onClose={() => setCreating(false)} />}
      {users.isPending ? (
        <Loading />
      ) : !data || data.items.length === 0 ? (
        <Empty>No users found.</Empty>
      ) : (
        <>
          {/* A wide table on larger screens; on a phone each account is a card, so role, status and
              the ban button are never pushed off the edge. */}
          <div className="hidden sm:block">
            <DataTable caption="Users" head={['User', 'Role', 'Joined', 'Status', '']}>
              {data.items.map((u) => (
                <tr key={u.id}>
                  <td className={TD}>
                    <span className="font-medium">{u.display_name || u.username}</span>
                    <span className="ml-2 text-xs text-muted">@{u.username}</span>
                  </td>
                  <td className={TD}>
                    <Select value={u.role} aria-label={`Role of ${u.username}`} onChange={(e) => changeRole(u, e.target.value as Role)} className="h-9 py-0">
                      {ROLES.map((r) => (
                        <option key={r} value={r}>
                          {r}
                        </option>
                      ))}
                    </Select>
                  </td>
                  <td className={`${TD} text-muted`}>{timeAgo(u.created_at)}</td>
                  <td className={TD}>{u.banned ? <Pill tone="text-danger">Banned</Pill> : <Pill>Active</Pill>}</td>
                  <td className={TD}>
                    <span className="flex gap-2">
                      <Button onClick={() => setEditing(u)} aria-label={`Edit ${u.username}`}>
                        Edit
                      </Button>
                      <Button variant={u.banned ? 'secondary' : 'danger'} onClick={() => update.mutate({ id: u.id, banned: !u.banned })} disabled={update.isPending}>
                        {u.banned ? 'Unban' : 'Ban'}
                      </Button>
                      <Button variant="danger" onClick={() => setRemoving(u)} aria-label={`Remove ${u.username}`}>
                        Remove
                      </Button>
                    </span>
                  </td>
                </tr>
              ))}
            </DataTable>
          </div>
          <ul className="flex flex-col gap-3 sm:hidden" aria-label="Users">
            {data.items.map((u) => (
              <li key={u.id} className="flex flex-col gap-3 rounded-card border border-line bg-surface p-4">
                <div className="flex items-start justify-between gap-3">
                  <span className="min-w-0">
                    <span className="block truncate font-medium">{u.display_name || u.username}</span>
                    <span className="block truncate text-xs text-muted">
                      @{u.username} · joined {timeAgo(u.created_at)}
                    </span>
                  </span>
                  {u.banned ? <Pill tone="text-danger">Banned</Pill> : <Pill>Active</Pill>}
                </div>
                <div className="flex items-center gap-2">
                  <Select value={u.role} aria-label={`Role of ${u.username}`} onChange={(e) => changeRole(u, e.target.value as Role)} className="min-w-0 flex-1">
                    {ROLES.map((r) => (
                      <option key={r} value={r}>
                        {r}
                      </option>
                    ))}
                  </Select>
                  <Button onClick={() => setEditing(u)} aria-label={`Edit ${u.username}`}>
                    Edit
                  </Button>
                  <Button variant={u.banned ? 'secondary' : 'danger'} onClick={() => update.mutate({ id: u.id, banned: !u.banned })} disabled={update.isPending}>
                    {u.banned ? 'Unban' : 'Ban'}
                  </Button>
                  <Button variant="danger" onClick={() => setRemoving(u)} aria-label={`Remove ${u.username}`}>
                    Remove
                  </Button>
                </div>
              </li>
            ))}
          </ul>
          {editing && <EditUserDialog key={editing.id} user={editing} onClose={() => setEditing(null)} />}
          {removing && <RemoveUserDialog key={removing.id} user={removing} onClose={() => setRemoving(null)} />}
          <Pager page={page} pages={pages} from={(page - 1) * data.per_page + 1} to={Math.min(data.total, page * data.per_page)} total={data.total} onChange={setPage} noun="users" />
        </>
      )}
      <ErrorText error={promoting ? null : update.error} />
      {promoting && (
        <ConfirmDialog
          title={`Make ${promoting.username} an admin?`}
          message="Admins can change every setting, every event and every account, including taking admin away from you."
          confirmLabel="Make admin"
          danger
          pending={update.isPending}
          error={update.error}
          onConfirm={() => update.mutate({ id: promoting.id, role: 'admin' })}
          onClose={() => setPromoting(null)}
        />
      )}
    </div>
  )
}

export function AdminUsers() {
  usePageTitle('Users')
  return (
    <div className="flex flex-col gap-6">
      <PageTitle>Users</PageTitle>
      <Gate need="admin">
        <Body />
      </Gate>
    </div>
  )
}
