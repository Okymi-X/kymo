import { LifeBuoy } from 'lucide-react'
import { useHelp } from './helpContext'
import { useHelpBadge } from './useHelpBadge'

/** The help icon in the header, beside the bell. Its number is the reports waiting (organizers) or the answers not
 *  read yet (players): the bell does not count them. */
export function HelpButton() {
  const help = useHelp()
  const { mode, count, label } = useHelpBadge()
  if (!mode) return null
  const shown = count > 99 ? '99+' : String(count)
  return (
    <button
      type="button"
      aria-label={label}
      aria-expanded={help.open}
      onClick={() => (help.open ? help.hide() : help.show())}
      className={`relative flex size-9 items-center justify-center rounded-control transition-colors hover:bg-line/50 hover:text-ink ${count > 0 ? 'text-ink' : 'text-muted'}`}
    >
      <LifeBuoy size={18} aria-hidden="true" />
      {count > 0 && (
        <span aria-hidden="true" className="absolute -right-0.5 -top-0.5 flex h-4 min-w-4 items-center justify-center rounded-full bg-accent px-1 text-[10px] font-semibold leading-none text-bg">
          {shown}
        </span>
      )}
    </button>
  )
}
