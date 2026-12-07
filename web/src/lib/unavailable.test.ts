import { describe, expect, it } from 'vitest'
import { ApiError } from '../api/client'
import { describeUnavailable } from './unavailable'

describe('describeUnavailable', () => {
  it('says the lab server is not responding when the lab host did not answer', () => {
    const d = describeUnavailable(new ApiError(503, 'the lab host Dakar did not answer: timed out'))
    expect(d?.title).toBe('Lab server not responding')
    expect(d?.detail).toContain('Dakar')
  })

  it('keeps the lab host name and the network error out of what the player reads', () => {
    const d = describeUnavailable(
      new ApiError(503, 'the lab host Saint Louis - Lab 1 did not answer: the container platform is unavailable: cannot connect to the lab host (No route to host (os error 113))'),
    )
    expect(d?.title).toBe('Lab server not responding')
    expect(`${d?.title} ${d?.body}`).not.toMatch(/Saint Louis|os error|route to host/i)
  })

  it('says instances are not on yet when the platform has none set up', () => {
    expect(describeUnavailable(new ApiError(503, 'instances are not enabled on this server'))?.title).toBe('Instances are not available yet')
  })

  it('treats a network failure with no status as the server not responding', () => {
    expect(describeUnavailable(new TypeError('Failed to fetch'))?.title).toBe('Lab server not responding')
  })

  it('leaves errors about the player alone', () => {
    expect(describeUnavailable(new ApiError(403, 'your role cannot start instances'))).toBeNull()
    expect(describeUnavailable(new ApiError(404, 'not found'))).toBeNull()
  })

  it('has a calm fallback for any other server error', () => {
    expect(describeUnavailable(new ApiError(500, 'Something went wrong on the server.'))?.title).toBe('The platform is having trouble')
  })
})
