import type { UnitLabel } from '../api/platformTypes'

/** The column heading for a board's units. */
export function unitHeading(unit: UnitLabel): string {
  return unit === 'answers' ? 'Answers' : 'Flags'
}

/** "7 flags", "1 answer": a count in words for screen readers and short captions. */
export function unitCount(n: number, unit: UnitLabel): string {
  const word = unit === 'answers' ? 'answer' : 'flag'
  return `${n} ${word}${n === 1 ? '' : 's'}`
}

/** Done never shows above its total or below zero. */
function clamp(done: number, total: number): number {
  return Math.max(0, Math.min(done, total))
}

/** "7/12" from units done and total. */
export function fraction(done: number, total: number): string {
  return `${clamp(done, total)}/${Math.max(0, total)}`
}

/** How full a progress bar is, 0 to 100. Nothing to do reads as empty. */
export function share(done: number, total: number): number {
  if (total <= 0) return 0
  return (clamp(done, total) / total) * 100
}
