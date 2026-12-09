import { expect, test } from '@playwright/test'
import { PASSWORD } from './constants.js'

const PLAYER_PASSWORD = 'a long player password'

test('the answer format of a DFIR question is edited by the organizer and shown to the player in the answer box', async ({ page, browser, request }) => {
  test.setTimeout(90_000)
  const login = await request.post('/api/v1/auth/login', { data: { password: PASSWORD } })
  const headers = { authorization: `Bearer ${((await login.json()) as { token: string }).token}` }
  const made = await request.post('/api/v1/admin/events', { headers, data: { name: 'Format Cup', kind: 'jeopardy', mode: 'solo' } })
  const event = (await made.json()) as { id: number; slug: string }
  await request.post(`/api/v1/admin/events/${event.id}/state`, { headers, data: { state: 'registration_open' } })
  const reg = await request.post('/api/v1/auth/register', { data: { username: 'format_player', password: PLAYER_PASSWORD } })
  const { token } = (await reg.json()) as { token: string }
  const joined = await request.post(`/api/v1/events/${event.slug}/register`, { headers: { authorization: `Bearer ${token}` } })
  expect(joined.status(), await joined.text()).toBeLessThan(300)
  await request.post(`/api/v1/admin/events/${event.id}/state`, { headers, data: { state: 'live' } })
  const cat = (await (await request.post(`/api/v1/admin/events/${event.id}/categories`, { headers, data: { name: 'Forensics' } })).json()) as { id: number }
  const ch = (await (
    await request.post(`/api/v1/admin/events/${event.id}/challenges`, {
      headers,
      data: { category_id: cat.id, title: 'Timeline', kind: 'dfir', scoring: { kind: 'static', points: 20 } },
    })
  ).json()) as { id: number }

  const saved = await request.put(`/api/v1/admin/challenges/${ch.id}/items`, {
    headers,
    data: {
      items: [
        { question: 'When did it run?', answer: { kind: 'static', value: '2026-11-12 09:14:41' }, points: 10, answer_format: 'YYYY-MM-DD HH:MM:SS' },
        { question: 'Who ran it?', answer: { kind: 'static', value: 'mallory' }, points: 10 },
      ],
    },
  })
  expect(saved.status(), await saved.text()).toBe(200)
  const published = await request.post(`/api/v1/admin/challenges/${ch.id}/publish`, { headers })
  expect(published.status(), await published.text()).toBeLessThan(300)

  // A format is a line of plain text: a long one is refused with a reason.
  const refused = await request.put(`/api/v1/admin/challenges/${ch.id}/items`, {
    headers,
    data: { items: [{ question: 'When?', answer: { kind: 'static', value: 'x' }, points: 20, answer_format: 'x'.repeat(101) }] },
  })
  expect(refused.status()).toBe(400)

  // The player sees it as the placeholder of that question's box, and the default on the other.
  const player = await (await browser.newContext()).newPage()
  await player.goto('/signin')
  await player.getByLabel('Username').fill('format_player')
  await player.getByLabel(/^Password/).fill(PLAYER_PASSWORD)
  await player.getByRole('button', { name: 'Sign in' }).click()
  await expect(player.getByRole('heading', { name: 'Events' })).toBeVisible()
  await player.goto(`/e/${event.slug}`)
  await player.getByText('Timeline').first().click()
  const first = player.getByLabel(/^Answer to question 1/)
  await expect(first).toHaveAttribute('placeholder', 'YYYY-MM-DD HH:MM:SS')
  await expect(first).toHaveAccessibleName(/format: YYYY-MM-DD HH:MM:SS/)
  await expect(player.getByLabel('Answer to question 2')).toHaveAttribute('placeholder', 'Your answer')

  // The organizer's questions form shows the saved format and can change it.
  await page.goto('/organizer/login')
  await page.getByRole('radio', { name: 'Password' }).click()
  await page.getByLabel('Organizer password').fill(PASSWORD)
  await page.getByRole('button', { name: 'Sign in' }).click()
  await expect(page.getByRole('heading', { name: 'Organizer', exact: true })).toBeVisible()
  await page.goto(`/organizer/events/${event.id}`)
  await page.getByRole('tab', { name: 'Challenges' }).click()
  await page.getByRole('button', { name: 'Timeline' }).click()
  const formats = page.getByLabel('Answer format')
  await expect(formats).toHaveCount(2)
  await expect(formats.nth(0)).toHaveValue('YYYY-MM-DD HH:MM:SS')
  await expect(formats.nth(1)).toHaveValue('')
  await formats.nth(1).fill('account name, lower case')
  await page.getByRole('button', { name: 'Save questions' }).click()
  await expect(page.getByRole('button', { name: 'Save questions' })).toBeDisabled()
  const after = await request.get(`/api/v1/admin/challenges/${ch.id}/items`, { headers })
  const items = (await after.json()) as { answer_format: string }[]
  expect(items.map((i) => i.answer_format)).toEqual(['YYYY-MM-DD HH:MM:SS', 'account name, lower case'])
})
