import { useEffect, useState } from 'react'

/** A value that follows `value` after it has stayed the same for `ms`: a search box asks the server once the
 *  typing stops, not at every key. */
export function useDebounced<T>(value: T, ms = 350): T {
  const [shown, setShown] = useState(value)
  useEffect(() => {
    const t = setTimeout(() => setShown(value), ms)
    return () => clearTimeout(t)
  }, [value, ms])
  return shown
}
