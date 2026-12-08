import { describe, expect, it } from 'vitest'
import { ago, categoryLabel, playerState, remaining, sendable, ticketFromSearch, waiting } from './tickets'

const NOW = 1_800_000_000_000

describe('ago and waiting', () => {
  const at = (secondsBefore: number) => NOW / 1000 - secondsBefore
  it('rounds to the unit a person reads', () => {
    expect(ago(at(10), NOW)).toBe('just now')
    expect(ago(at(5 * 60), NOW)).toBe('5 min ago')
    expect(ago(at(3 * 3600), NOW)).toBe('3 h ago')
    expect(ago(at(2 * 86_400), NOW)).toBe('2 d ago')
  })
  it('never reads a time in the future as negative', () => {
    expect(ago(at(-500), NOW)).toBe('just now')
  })
  it('says how long a player has waited', () => {
    expect(waiting(at(5), NOW)).toBe('just now')
    expect(waiting(at(600), NOW)).toBe('waiting 10 min')
  })
})

describe('text limits', () => {
  it('counts characters, not bytes', () => {
    expect(remaining('日本語', 5)).toBe(2)
    expect(remaining('x'.repeat(10), 5)).toBe(0)
  })
  it('needs something besides spaces', () => {
    expect(sendable('   ', 10)).toBe(false)
    expect(sendable(' hi ', 10)).toBe(true)
    expect(sendable('x'.repeat(11), 10)).toBe(false)
  })
})

describe('labels', () => {
  it('names categories and states for people', () => {
    expect(categoryLabel('vpn')).toBe('The VPN')
    expect(categoryLabel('unknown')).toBe('unknown')
    expect(playerState('answered')).toBe('Answered')
  })
})

describe('the address', () => {
  it('opens the drawer on a number or on nothing', () => {
    expect(ticketFromSearch('?help=12', 'help')).toEqual({ open: true, id: 12 })
    expect(ticketFromSearch('?inbox=all', 'inbox')).toEqual({ open: true, id: null })
    expect(ticketFromSearch('?x=1', 'help')).toEqual({ open: false, id: null })
  })
  it('ignores anything that is not a plain number', () => {
    expect(ticketFromSearch('?help=1e9', 'help').id).toBeNull()
    expect(ticketFromSearch('?help=-3', 'help').id).toBeNull()
    expect(ticketFromSearch('?help=99999999999999999999', 'help').id).toBeNull()
  })
})
