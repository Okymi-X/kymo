import { TONE_BAR, loadTone } from '../../lib/labPool'

/** A projected load as a bar and a number, with the number also given to screen readers. */
export function LoadMeter({ percent, threshold, label }: { percent: number; threshold?: number; label: string }) {
  return (
    <span className="flex items-center gap-2">
      <span
        role="meter"
        aria-label={label}
        aria-valuemin={0}
        aria-valuemax={100}
        aria-valuenow={percent}
        className="h-2 w-24 overflow-hidden rounded-full bg-line"
      >
        <span className={`block h-full ${TONE_BAR[loadTone(percent, threshold)]}`} style={{ width: `${percent}%` }} />
      </span>
      <span className="w-10 text-right font-mono text-xs tabular-nums">{percent}%</span>
    </span>
  )
}
