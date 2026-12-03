import { Info } from 'lucide-react'
import { useEffect, useId, useRef, useState } from 'react'
import type { ReactNode } from 'react'

const WIDTH = 288
const GAP = 8

/**
 * A small info icon with a short explanation. It opens on hover, focus or click and closes on
 * Escape, a click elsewhere or scrolling, and it stays inside the screen. Use it for what an
 * organizer needs to know once, not for what the label already says.
 */
export function InfoTip({ children, label = 'More information' }: { children: ReactNode; label?: string }) {
  const id = useId()
  const button = useRef<HTMLButtonElement>(null)
  const [open, setOpen] = useState(false)
  const [pinned, setPinned] = useState(false)
  const [at, setAt] = useState({ top: 0, left: 0 })

  const show = () => {
    const rect = button.current?.getBoundingClientRect()
    if (!rect) return
    const width = Math.min(WIDTH, window.innerWidth - 2 * GAP)
    const left = Math.max(GAP, Math.min(rect.left + rect.width / 2 - width / 2, window.innerWidth - width - GAP))
    setAt({ top: rect.bottom + GAP, left })
    setOpen(true)
  }
  const hide = () => {
    setOpen(false)
    setPinned(false)
  }

  useEffect(() => {
    if (!open) return
    const close = () => {
      setOpen(false)
      setPinned(false)
    }
    const key = (e: KeyboardEvent) => {
      if (e.key === 'Escape') {
        e.stopPropagation()
        close()
      }
    }
    const away = (e: PointerEvent) => {
      if (!button.current?.contains(e.target as Node)) close()
    }
    window.addEventListener('keydown', key, true)
    window.addEventListener('pointerdown', away)
    window.addEventListener('scroll', close, true)
    window.addEventListener('resize', close)
    return () => {
      window.removeEventListener('keydown', key, true)
      window.removeEventListener('pointerdown', away)
      window.removeEventListener('scroll', close, true)
      window.removeEventListener('resize', close)
    }
  }, [open])

  return (
    <span className="inline-flex align-middle">
      <button
        ref={button}
        type="button"
        aria-label={label}
        aria-expanded={open}
        aria-describedby={open ? id : undefined}
        onClick={() => (pinned ? hide() : (show(), setPinned(true)))}
        onMouseEnter={() => !pinned && show()}
        onMouseLeave={() => !pinned && setOpen(false)}
        onFocus={() => !pinned && show()}
        onBlur={() => !pinned && setOpen(false)}
        className="inline-flex size-5 items-center justify-center rounded-full text-muted transition-colors hover:text-ink focus-visible:text-ink focus-visible:outline-none focus-visible:ring-[3px] focus-visible:ring-accent/25"
      >
        <Info size={14} aria-hidden="true" />
      </button>
      {open && (
        <span
          id={id}
          role="tooltip"
          style={{ top: at.top, left: at.left, width: Math.min(WIDTH, window.innerWidth - 2 * GAP) }}
          className="fixed z-[100] rounded-card border border-line bg-surface p-3 text-left text-xs font-normal normal-case leading-relaxed tracking-normal text-ink shadow-lg"
        >
          {children}
        </span>
      )}
    </span>
  )
}
