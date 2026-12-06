import { useQuery } from '@tanstack/react-query'
import { useDeferredValue } from 'react'
import { platform } from '../../api/platform'

/** Loose shape check before asking the server; the server parses the address itself. */
const LOOKS_LIKE_IP = /^(\d{1,3}(\.\d{1,3}){3}|[0-9a-fA-F:]{2,39})$/

/** Under an address ban form: says when several people used the address in the last day (a
 *  venue or campus behind one NAT), so the moderator bans the accounts instead of everyone. */
export function SharedAddressNote({ ip }: { ip: string }) {
  const deferred = useDeferredValue(ip.trim())
  const enabled = LOOKS_LIKE_IP.test(deferred)
  const q = useQuery({
    queryKey: ['address-use', deferred],
    queryFn: () => platform.addressUse(deferred),
    enabled,
    staleTime: 30_000,
  })
  if (!enabled || !q.data) return null
  const { accounts, devices, shared } = q.data
  if (!shared) {
    return (
      <p role="status" className="text-sm text-muted">
        One person or none used this address in the last 24 hours.
      </p>
    )
  }
  return (
    <p role="status" className="text-sm text-warning">
      Shared address: {accounts} {accounts === 1 ? 'account' : 'accounts'} and {devices} {devices === 1 ? 'browser' : 'browsers'} used it in the last 24 hours. A ban blocks all of them; ban the accounts that misbehaved instead.
    </p>
  )
}
