import { CircleCheck, CircleX, Info, TriangleAlert } from 'lucide-react'
import { SEVERITY_LABEL, SEVERITY_TONE, type Severity } from '../../lib/notices'

/** A different shape per severity, so it never rests on colour alone. Decorative: the label or
 *  the surrounding text says the severity in words. */
export function SeverityIcon({ severity, size = 16 }: { severity: Severity; size?: number }) {
  const Icon = { info: Info, success: CircleCheck, warning: TriangleAlert, error: CircleX }[severity]
  return <Icon size={size} aria-hidden="true" />
}

/** Icon and word together, for lists. */
export function SeverityTag({ severity }: { severity: Severity }) {
  return (
    <span className={`inline-flex items-center gap-1 text-xs font-medium ${SEVERITY_TONE[severity]}`}>
      <SeverityIcon severity={severity} size={14} />
      {SEVERITY_LABEL[severity]}
    </span>
  )
}
