import { X } from 'lucide-react'
import { useCallback, useEffect, useMemo, useReducer, useRef, useState, type KeyboardEvent, type ReactNode } from 'react'
import { Link } from 'react-router'
import { EMPTY_TOASTS, SEVERITY_LABEL, SEVERITY_TONE, TOAST_MS, closeToast, politeness, pushToast, type Toast, type ToastState } from '../../lib/notices'
import { SeverityIcon } from './SeverityIcon'
import { ToastContext, type ToastApi } from './toastContext'

type Action = { type: 'push'; toast: Toast; replaces?: number } | { type: 'close'; key: string }

function reducer(state: ToastState, action: Action): ToastState {
  return action.type === 'push' ? pushToast(state, action.toast, action.replaces) : closeToast(state, action.key)
}

let clientKey = 0

export function ToastProvider({ children }: { children: ReactNode }) {
  const [state, dispatch] = useReducer(reducer, EMPTY_TOASTS)
  const [said, setSaid] = useState<{ polite: string; assertive: string }>({ polite: '', assertive: '' })
  const announce = useCallback((t: Toast) => {
    const text = t.body ? `${t.title}. ${t.body}` : t.title
    setSaid((s) => ({ ...s, [politeness(t.severity)]: text }))
  }, [])
  const api = useMemo<ToastApi>(
    () => ({
      show: (input) => {
        clientKey += 1
        const toast: Toast = { key: `c${clientKey}`, ...input }
        dispatch({ type: 'push', toast })
        announce(toast)
        return toast.key
      },
      showToast: (toast, replaces) => {
        dispatch({ type: 'push', toast, replaces })
        announce(toast)
      },
      close: (key) => dispatch({ type: 'close', key }),
    }),
    [announce],
  )
  return (
    <ToastContext.Provider value={api}>
      {children}
      {/* Screen readers hear each toast once, through the region its severity calls for. The
          visible stack below is not a live region, so nothing is read twice. */}
      <div className="sr-only" aria-live="polite" aria-atomic="true">
        {said.polite}
      </div>
      <div className="sr-only" aria-live="assertive" aria-atomic="true">
        {said.assertive}
      </div>
      <section
        aria-label="Notifications"
        className="no-print pointer-events-none fixed inset-x-0 top-0 z-50 flex flex-col items-center gap-2 p-3 sm:inset-x-auto sm:top-auto sm:right-0 sm:bottom-0 sm:items-end sm:p-4"
      >
        {state.visible.map((t) => (
          <ToastCard key={t.key} toast={t} onClose={() => api.close(t.key)} />
        ))}
        {state.queued.length > 0 && (
          <p className="pointer-events-auto rounded-full border border-line bg-surface px-3 py-1 text-xs text-muted shadow-[var(--shadow-lift)]">
            {state.queued.length} more waiting
          </p>
        )}
      </section>
    </ToastContext.Provider>
  )
}

function ToastCard({ toast, onClose }: { toast: Toast; onClose: () => void }) {
  const ms = TOAST_MS[toast.severity]
  const [paused, setPaused] = useState(false)
  const remaining = useRef(ms)
  const close = useRef(onClose)
  useEffect(() => {
    close.current = onClose
  }, [onClose])
  // Closes on its own after its time, which stops while the pointer or focus is on it.
  useEffect(() => {
    if (remaining.current === null || paused) return
    const started = Date.now()
    const timer = window.setTimeout(() => close.current(), remaining.current)
    return () => {
      window.clearTimeout(timer)
      if (remaining.current !== null) remaining.current = Math.max(1000, remaining.current - (Date.now() - started))
    }
  }, [paused])
  const onKeyDown = (e: KeyboardEvent) => {
    if (e.key === 'Escape') {
      e.stopPropagation()
      onClose()
    }
  }
  return (
    <div
      role="group"
      aria-label={`${SEVERITY_LABEL[toast.severity]}: ${toast.title}`}
      onKeyDown={onKeyDown}
      onPointerEnter={() => setPaused(true)}
      onPointerLeave={() => setPaused(false)}
      onFocus={() => setPaused(true)}
      onBlur={(e) => {
        if (!e.currentTarget.contains(e.relatedTarget as Node | null)) setPaused(false)
      }}
      className="toast-in pointer-events-auto flex w-full max-w-sm gap-3 rounded-card border border-line bg-surface p-3 shadow-[var(--shadow-lift)]"
    >
      <span className={`mt-0.5 shrink-0 ${SEVERITY_TONE[toast.severity]}`}>
        <SeverityIcon severity={toast.severity} size={18} />
      </span>
      <div className="min-w-0 flex-1">
        <p className="font-medium text-ink">{toast.title}</p>
        {toast.body && <p className="mt-0.5 whitespace-pre-line text-sm text-muted">{toast.body}</p>}
        {toast.action && (
          <Link to={toast.action.href} onClick={onClose} className="mt-2 inline-flex text-sm font-medium text-accent hover:underline">
            {toast.action.label}
          </Link>
        )}
      </div>
      <button
        type="button"
        onClick={onClose}
        aria-label="Close notification"
        className="-m-1 flex size-8 shrink-0 items-center justify-center rounded-control text-muted transition-colors hover:bg-line/50 hover:text-ink"
      >
        <X size={16} aria-hidden="true" />
      </button>
    </div>
  )
}
