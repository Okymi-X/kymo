import { describe, expect, it } from 'vitest'
import {
  EMPTY_TOASTS,
  closeToast,
  filterNotices,
  groupNotices,
  isMuted,
  nextLastShown,
  parseSse,
  refreshKeysFor,
  politeness,
  pushToast,
  readLastShown,
  replayable,
  shouldToast,
  toastOf,
  isBannerNotice,
  writeLastShown,
  type KeyValue,
  type Notice,
  type Severity,
} from './notices'

function notice(id: number, over: Partial<Notice> = {}): Notice {
  return {
    id,
    kind: 'rules_changed',
    severity: 'info',
    title: `Notice ${id}`,
    body: '',
    action: '',
    link: null,
    event_id: null,
    data: {},
    persist: id > 0,
    created_at: 1_700_000_000 + id,
    read_at: null,
    expires_at: null,
    ...over,
  }
}

function memory(): KeyValue {
  const map = new Map<string, string>()
  return { getItem: (k) => map.get(k) ?? null, setItem: (k, v) => void map.set(k, v) }
}

describe('toast replay guard', () => {
  it('a refresh does not replay toasts already shown', () => {
    const kv = memory()
    const inbox = [notice(3), notice(1), notice(2)]
    // First load: every unread notice toasts, oldest first, and the mark moves to the newest.
    const first = replayable(inbox, readLastShown(7, kv), false)
    expect(first.map((n) => n.id)).toEqual([1, 2, 3])
    writeLastShown(7, nextLastShown(readLastShown(7, kv), first), kv)
    // Refresh: the same unread inbox toasts nothing.
    expect(replayable(inbox, readLastShown(7, kv), false)).toEqual([])
    // A newer notice still toasts after the refresh.
    expect(replayable([...inbox, notice(4)], readLastShown(7, kv), false).map((n) => n.id)).toEqual([4])
  })
  it('keeps one mark per account and never moves it back', () => {
    const kv = memory()
    writeLastShown(1, 9, kv)
    writeLastShown(1, 4, kv)
    expect(readLastShown(1, kv)).toBe(9)
    expect(readLastShown(2, kv)).toBe(0)
  })
  it('survives storage that throws', () => {
    const broken: KeyValue = {
      getItem: () => {
        throw new Error('blocked')
      },
      setItem: () => {
        throw new Error('blocked')
      },
    }
    expect(readLastShown(1, broken)).toBe(0)
    expect(() => writeLastShown(1, 5, broken)).not.toThrow()
  })
  it('skips read notices, toasts live-only ones and leaves the mark alone for them', () => {
    expect(shouldToast(notice(5, { read_at: 1 }), 0, false)).toBe(false)
    expect(shouldToast(notice(-3), 100, false)).toBe(true)
    expect(nextLastShown(10, [notice(-3)])).toBe(10)
  })
})

describe('muting', () => {
  it('mutes info only, never warnings or errors', () => {
    const muted = (s: Severity) => isMuted(s, true)
    expect(muted('info')).toBe(true)
    expect(muted('success')).toBe(false)
    expect(muted('warning')).toBe(false)
    expect(muted('error')).toBe(false)
    expect(shouldToast(notice(1), 0, true)).toBe(false)
    expect(shouldToast(notice(2, { severity: 'error' }), 0, true)).toBe(true)
  })
  it('announces warnings and errors assertively', () => {
    expect(politeness('info')).toBe('polite')
    expect(politeness('success')).toBe('polite')
    expect(politeness('warning')).toBe('assertive')
    expect(politeness('error')).toBe('assertive')
  })
})

describe('toast queue', () => {
  it('shows three, queues the rest and promotes on close', () => {
    let s = EMPTY_TOASTS
    for (const id of [1, 2, 3, 4, 5]) s = pushToast(s, toastOf(notice(id)))
    expect(s.visible.map((t) => t.key)).toEqual(['n1', 'n2', 'n3'])
    expect(s.queued.map((t) => t.key)).toEqual(['n4', 'n5'])
    s = closeToast(s, 'n2')
    expect(s.visible.map((t) => t.key)).toEqual(['n1', 'n3', 'n4'])
    expect(s.queued.map((t) => t.key)).toEqual(['n5'])
  })
  it('ignores duplicates and drops the toast of a replaced notice', () => {
    let s = pushToast(EMPTY_TOASTS, toastOf(notice(1)))
    s = pushToast(s, toastOf(notice(1)))
    expect(s.visible).toHaveLength(1)
    s = pushToast(s, toastOf(notice(2)), 1)
    expect(s.visible.map((t) => t.key)).toEqual(['n2'])
  })
  it('offers an action only with a link and a label', () => {
    expect(toastOf(notice(1, { link: '/e/x', action: 'Open event' })).action).toEqual({ label: 'Open event', href: '/e/x' })
    expect(toastOf(notice(1, { link: null, action: 'Open' })).action).toBeUndefined()
  })
})

describe('parseSse', () => {
  it('splits messages, keeps the remainder and skips keep-alives', () => {
    const { messages, rest } = parseSse(':keep\n\nid: 4\nevent: notice\ndata: {"a":1}\n\nid: 5\nevent: no')
    expect(messages).toEqual([{ id: '4', event: 'notice', data: '{"a":1}' }])
    expect(rest).toBe('id: 5\nevent: no')
    const next = parseSse(rest + 'tice\ndata: x\ndata: y\r\n\r\n')
    expect(next.messages).toEqual([{ id: '5', event: 'notice', data: 'x\ny' }])
    expect(next.rest).toBe('')
  })
})

describe('inbox views', () => {
  it('filters by severity and event', () => {
    const list = [notice(1, { severity: 'error', event_id: 2 }), notice(2, { event_id: 3 }), notice(3)]
    expect(filterNotices(list, { severity: 'error', eventId: 'all' }).map((n) => n.id)).toEqual([1])
    expect(filterNotices(list, { severity: 'all', eventId: 3 }).map((n) => n.id)).toEqual([2])
  })
  it('puts unread first, then read ones by day', () => {
    const now = new Date(2026, 10, 28, 12).getTime()
    const at = (daysAgo: number) => Math.floor(now / 1000) - daysAgo * 86_400
    const list = [
      notice(1, { created_at: at(0), read_at: at(0) }),
      notice(2, { created_at: at(1), read_at: at(1) }),
      notice(3, { created_at: at(5) }),
      notice(4, { created_at: at(1), read_at: at(1) }),
    ]
    const groups = groupNotices(list, now)
    expect(groups.map((g) => g.label)).toEqual(['Unread', 'Today', 'Yesterday'])
    expect(groups[0].items.map((n) => n.id)).toEqual([3])
    expect(groups[2].items.map((n) => n.id)).toEqual([4, 2])
  })
})

describe('sticky toasts', () => {
  it('keeps important organizer messages and round notices on screen; news closes on its own', () => {
    expect(toastOf(notice(1, { kind: 'announcement', severity: 'warning' })).sticky).toBe(true)
    expect(toastOf(notice(4, { kind: 'announcement', severity: 'info' })).sticky).toBeUndefined()
    expect(toastOf(notice(2, { kind: 'round_started', severity: 'warning' })).sticky).toBe(true)
    expect(toastOf(notice(3)).sticky).toBeUndefined()
  })
})

describe('banner notices', () => {
  it('knows which notices the banner already shows', () => {
    expect(isBannerNotice(notice(1, { kind: 'event_paused' }))).toBe(true)
    expect(isBannerNotice(notice(2, { kind: 'announcement', data: { banner: true } }))).toBe(true)
    expect(isBannerNotice(notice(3, { kind: 'announcement', data: {} }))).toBe(false)
  })
})

describe('refreshKeysFor', () => {
  it('refreshes the board when a challenge is released or retired', () => {
    expect(refreshKeysFor({ kind: 'challenge_released' })).toContain('challenges')
    expect(refreshKeysFor({ kind: 'challenge_retired' })).toContain('challenges')
  })
  it('asks again for the permissions when a role changes', () => {
    expect(refreshKeysFor({ kind: 'account_role_changed' })).toContain('permissions')
  })
  it('leaves a plain announcement alone', () => {
    expect(refreshKeysFor({ kind: 'announcement' })).toEqual([])
  })
})
