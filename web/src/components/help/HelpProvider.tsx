import { useCallback, useMemo, useState, type ReactNode } from 'react'
import { HelpContext, type HelpRequest } from './helpContext'

const KEY = 'kymo.help.open'

function remembered(): boolean {
  try {
    return localStorage.getItem(KEY) === '1'
  } catch {
    return false
  }
}

/** Holds whether the help drawer is open, so any page can open it, and remembers the choice in this browser. */
export function HelpProvider({ children }: { children: ReactNode }) {
  const [open, setOpenState] = useState(remembered)
  const [request, setRequest] = useState<HelpRequest | null>(null)
  const setOpen = useCallback((value: boolean) => {
    setOpenState(value)
    try {
      localStorage.setItem(KEY, value ? '1' : '0')
    } catch {
      /* private mode: it just will not be remembered */
    }
  }, [])
  const api = useMemo(
    () => ({
      open,
      request,
      show: (next?: HelpRequest) => {
        setRequest(next ?? null)
        setOpen(true)
      },
      hide: () => setOpen(false),
      consume: () => setRequest(null),
    }),
    [open, request, setOpen],
  )
  return <HelpContext.Provider value={api}>{children}</HelpContext.Provider>
}
