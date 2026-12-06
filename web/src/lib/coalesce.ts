/** Turns a burst of "something changed" signals into one refresh. The first signal starts a
 *  timer of a random length between `min` and `max`; signals that arrive while it runs add
 *  nothing; when it fires, `run` is called once. The random length keeps hundreds of open pages
 *  from asking the server at the same second. `cancel` drops a waiting refresh, for a page that
 *  has just refreshed by itself and so already holds what the refresh would fetch. */
export interface Coalescer {
  request: () => void
  cancel: () => void
  pending: () => boolean
}

export interface CoalesceOptions {
  minMs: number
  maxMs: number
  random?: () => number
  setTimer?: (fn: () => void, ms: number) => unknown
  clearTimer?: (handle: unknown) => void
}

export function createCoalescer(run: () => void, options: CoalesceOptions): Coalescer {
  const random = options.random ?? Math.random
  const setTimer = options.setTimer ?? ((fn, ms) => setTimeout(fn, ms))
  const clearTimer = options.clearTimer ?? ((handle) => clearTimeout(handle as ReturnType<typeof setTimeout>))
  let handle: unknown = null
  let waiting = false
  const span = Math.max(0, options.maxMs - options.minMs)
  return {
    request() {
      if (waiting) return
      waiting = true
      handle = setTimer(() => {
        waiting = false
        handle = null
        run()
      }, options.minMs + random() * span)
    },
    cancel() {
      if (!waiting) return
      clearTimer(handle)
      waiting = false
      handle = null
    },
    pending: () => waiting,
  }
}
