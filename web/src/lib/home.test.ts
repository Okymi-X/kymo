import { describe, expect, it } from 'vitest'
import { scoreboardPath } from './home'

describe('scoreboardPath', () => {
  it('sends visitors to the public page and players to their own', () => {
    expect(scoreboardPath('jeopardy', 'cup', false)).toBe('/s/cup')
    expect(scoreboardPath('jeopardy', 'cup', true)).toBe('/e/cup?view=scoreboard')
    expect(scoreboardPath('tournament', 'cup', true)).toBe('/t/cup')
    expect(scoreboardPath('tournament', 'a b', false)).toBe('/s/a%20b')
  })
})
