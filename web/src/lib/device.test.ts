import { beforeEach, describe, expect, it, vi } from 'vitest'

// The unit tests run without a browser: a small in-memory storage stands in.
const store = new Map<string, string>()
vi.stubGlobal('localStorage', {
  getItem: (k: string) => store.get(k) ?? null,
  setItem: (k: string, v: string) => void store.set(k, v),
  clear: () => store.clear(),
})

describe('deviceId', () => {
  beforeEach(() => {
    vi.resetModules()
    store.clear()
  })

  it('makes an id the server accepts and keeps it', async () => {
    const { deviceId } = await import('./device')
    const id = deviceId()
    expect(id).toMatch(/^[A-Za-z0-9_-]{16,64}$/)
    expect(deviceId()).toBe(id)
    vi.resetModules()
    const again = await import('./device')
    expect(again.deviceId()).toBe(id)
  })

  it('replaces a stored value the server would refuse', async () => {
    localStorage.setItem('kymo-device', 'bad value\n')
    const { deviceId } = await import('./device')
    expect(deviceId()).not.toBe('bad value\n')
    expect(localStorage.getItem('kymo-device')).toBe(deviceId())
  })
})
