import { X } from 'lucide-react'
import { useCallback, useEffect, useMemo, useReducer, useRef, useState, useSyncExternalStore, type KeyboardEvent, type ReactNode } from 'react'
import { createPortal } from 'react-dom'
import { session } from '../../api/client'
import { Link } from 'react-router'
import { EMPTY_TOASTS, SEVERITY_BADGE, SEVERITY_BAR, SEVERITY_LABEL, STICKY_TOAST_MS, TOAST_MS, closeToast, politeness, pushToast, type Toast, type ToastState } from '../../lib/notices'
import { SeverityIcon } from './SeverityIcon'
import { timeAgo } from '../../lib/time'
import { ToastContext, type ToastApi } from './toastContext'

/** The open modal dialog on top, if any. A modal dialog sits in the browser's top layer and makes
 *  the rest of the page inert, so toasts drawn outside it would be under its backdrop, not
 *  clickable and not read out. They are drawn inside it instead while it is open. */
function topModal(): HTMLDialogElement | null {
  const open = [...document.querySelectorAll<HTMLDialogElement>('dialog[open]')]
  for (let i = open.length - 1; i >= 0; i -= 1) {
    try {
      if (open[i].matches(':modal')) return open[i]
    } catch {
      return null // a browser (or test DOM) without :modal: keep toasts where they are
    }
  }
  return null
}

function subscribeDialogs(onChange: () => void) {
  const watch = new MutationObserver(onChange)
  watch.observe(document.body, { subtree: true, childList: true, attributes: true, attributeFilter: ['open'] })
  return () => watch.disconnect()
}

type Action = { type: 'push'; toast: Toast; replaces?: number } | { type: 'close'; key: string } | { type: 'clear' }

function reducer(state: ToastState, action: Action): ToastState {
  if (action.type === 'clear') return EMPTY_TOASTS
  return action.type === 'push' ? pushToast(state, action.toast, action.replaces) : closeToast(state, action.key)
}

let clientKey = 0

export function ToastProvider({ children }: { children: ReactNode }) {
  const [state, dispatch] = useReducer(reducer, EMPTY_TOASTS)
  // Signing out (or a session that ended) takes the account's toasts with it, so the next person
  // at this screen does not see them over the sign in form.
  const token = useSyncExternalStore(session.subscribe, session.token)
  useEffect(() => {
    if (!token) dispatch({ type: 'clear' })
  }, [token])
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
  const dialog = useSyncExternalStore(subscribeDialogs, topModal, () => null)
  const layer = (
    <>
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
        className="toast-stack no-print pointer-events-none fixed inset-x-0 bottom-0 z-50 flex flex-col-reverse items-center gap-2 p-3 sm:inset-x-auto sm:right-0 sm:items-end sm:p-5"
      >
        {/* On a phone only the newest toast shows, so a pile of them never hides the page. */}
        {state.visible.map((t, i) => (
          <ToastCard key={t.key} toast={t} hiddenOnPhone={i < state.visible.length - 1} onClose={() => api.close(t.key)} />
        ))}
        {state.queued.length > 0 && (
          <p className="pointer-events-auto hidden rounded-full border border-line bg-surface px-3 py-1 text-xs text-muted shadow-[var(--shadow-lift)] sm:block">
            {state.queued.length} more waiting
          </p>
        )}
        {state.visible.length + state.queued.length > 1 && (
          <p className="pointer-events-auto rounded-full border border-line bg-surface px-3 py-1 text-xs text-muted shadow-[var(--shadow-lift)] sm:hidden">
            {state.visible.length + state.queued.length - 1} more in your notifications
          </p>
        )}
      </section>
    </>
  )
  return (
    <ToastContext.Provider value={api}>
      {children}
      {dialog ? createPortal(layer, dialog) : layer}
    </ToastContext.Provider>
  )
}

function ToastCard({ toast, hiddenOnPhone, onClose }: { toast: Toast; hiddenOnPhone: boolean; onClose: () => void }) {
  const card = useRef<HTMLDivElement>(null)
  // Closed from the keyboard: focus goes to the next toast, or to the page, never to the top.
  const closeByHand = () => {
    const el = card.current
    if (el && el.contains(document.activeElement)) {
      const next = [...document.querySelectorAll<HTMLButtonElement>('[data-toast-close]')].find((b) => !el.contains(b))
      ;(next ?? document.getElementById('main'))?.focus()
    }
    onClose()
  }
  const ms = toast.sticky ? STICKY_TOAST_MS : TOAST_MS[toast.severity]
  const [paused, setPaused] = useState(false)
  const remaining = useRef(ms)
  const close = useRef(onClose)
  useEffect(() => {
    close.current = onClose
  }, [onClose])
  // Closes on its own after its time, which stops while the pointer or focus is on it.
  // The bar under the toast shrinks with the time it has left; it stops while paused.
  const bar = useRef<HTMLSpanElement>(null)
  useEffect(() => {
    const el = bar.current
    if (!el || remaining.current === null || ms === null) return
    el.style.transition = 'none'
    el.style.transform = `scaleX(${remaining.current / ms})`
    if (paused) return
    void el.offsetWidth
    el.style.transition = `transform ${remaining.current}ms linear`
    el.style.transform = 'scaleX(0)'
  }, [paused, ms])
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
      closeByHand()
    }
  }
  // Read once when the toast appears, so its age does not shift while it is on screen.
  const [age] = useState(() => (toast.at && Date.now() / 1000 - toast.at > 60 ? timeAgo(toast.at) : 'just now'))
  return (
    <div
      ref={card}
      role="group"
      aria-label={`${SEVERITY_LABEL[toast.severity]}: ${toast.title}`}
      onKeyDown={onKeyDown}
      onPointerEnter={() => setPaused(true)}
      onPointerLeave={() => setPaused(false)}
      onFocus={() => setPaused(true)}
      onBlur={(e) => {
        if (!e.currentTarget.contains(e.relatedTarget as Node | null)) setPaused(false)
      }}
      className={`toast-in pointer-events-auto relative w-full overflow-hidden rounded-card border border-line bg-surface shadow-[0_12px_32px_rgb(0_0_0/0.28),0_0_0_1px_rgb(0_0_0/0.04)] sm:w-[23rem] ${hiddenOnPhone ? 'max-sm:hidden' : ''}`}
    >
      <span aria-hidden="true" className={`absolute inset-y-0 left-0 w-1 ${SEVERITY_BAR[toast.severity]}`} />
      <div className="flex gap-3 py-3.5 pr-3 pl-4">
        <span className={`flex size-9 shrink-0 items-center justify-center rounded-full ${SEVERITY_BADGE[toast.severity]}`}>
          <SeverityIcon severity={toast.severity} size={18} />
        </span>
        <div className="min-w-0 flex-1">
          <p className="flex items-center gap-1.5 text-xs text-muted">
            <span className="font-medium">{toast.source ?? SEVERITY_LABEL[toast.severity]}</span>
            <span aria-hidden="true">·</span>
            <span>{age}</span>
          </p>
          <p className="mt-0.5 text-[0.9375rem] leading-snug font-semibold [overflow-wrap:anywhere] text-ink">{toast.title}</p>
          {toast.body && <p className="mt-1 line-clamp-5 whitespace-pre-line text-sm leading-relaxed [overflow-wrap:anywhere] text-muted">{toast.body}</p>}
          {toast.action && toast.action.href !== window.location.pathname && (
            <Link
              to={toast.action.href}
              onClick={onClose}
              className="mt-3 inline-flex h-8 items-center rounded-control bg-ink px-3 text-sm font-medium text-bg transition-opacity hover:opacity-90"
            >
              {toast.action.label}
            </Link>
          )}
        </div>
        <button
          type="button"
          data-toast-close
          onClick={closeByHand}
          aria-label={`Close notification: ${toast.title}`}
          className="-mt-1.5 -mr-1 flex size-10 shrink-0 items-center justify-center rounded-control text-muted transition-colors hover:bg-line/60 hover:text-ink sm:-mt-0.5 sm:mr-0 sm:size-7"
        >
          <X size={15} aria-hidden="true" />
        </button>
      </div>
      {ms !== null && <span ref={bar} aria-hidden="true" className={`absolute inset-x-0 bottom-0 h-0.5 origin-left opacity-70 ${SEVERITY_BAR[toast.severity]}`} />}
    </div>
  )
}
