import { createContext, useContext } from 'react'
import type { Severity, Toast } from '../../lib/notices'

/** A toast made in the browser, for example after a save. */
export interface ToastInput {
  severity: Severity
  title: string
  body?: string
  action?: { label: string; href: string }
}

export interface ToastApi {
  /** Shows a toast made in the browser. Returns its key, for `close`. */
  show: (toast: ToastInput) => string
  /** Shows a toast for a notice; `replaces` drops the toast of the notice it replaced. */
  showToast: (toast: Toast, replaces?: number) => void
  close: (key: string) => void
}

export const ToastContext = createContext<ToastApi | null>(null)

/** Any code can show a toast: `const toast = useToast(); toast.show({ severity: 'success', title: 'Saved' })`. */
export function useToast(): ToastApi {
  const api = useContext(ToastContext)
  if (!api) throw new Error('useToast needs a ToastProvider')
  return api
}
