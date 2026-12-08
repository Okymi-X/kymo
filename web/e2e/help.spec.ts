import { expect, test, type APIRequestContext, type Browser, type Page } from '@playwright/test'
import { PASSWORD } from './constants.js'

const PLAYER_PASSWORD = 'a long player password'

async function account(request: APIRequestContext, name: string, role?: string): Promise<{ token: string; id: number }> {
  const res = await request.post('/api/v1/auth/register', { data: { username: name, password: PLAYER_PASSWORD } })
  expect(res.status(), await res.text()).toBe(201)
  const body = await res.json()
  if (role) {
    const login = await request.post('/api/v1/auth/login', { data: { password: PASSWORD } })
    const admin = (await login.json()).token as string
    const set = await request.put(`/api/v1/admin/users/${body.user.id}`, { headers: { authorization: `Bearer ${admin}` }, data: { role } })
    expect(set.status(), await set.text()).toBe(200)
  }
  return { token: body.token as string, id: body.user.id as number }
}

async function signedIn(browser: Browser, name: string): Promise<Page> {
  const page = await (await browser.newContext()).newPage()
  await page.goto('/signin')
  await page.getByLabel('Username').fill(name)
  await page.getByLabel(/^Password/).fill(PLAYER_PASSWORD)
  await page.getByRole('button', { name: 'Sign in' }).click()
  await expect(page.getByRole('heading', { name: 'Events' })).toBeVisible()
  return page
}

const drawer = (page: Page, name: string) => page.getByRole('complementary', { name, exact: true })

test('a player reports a problem, two organizers share the inbox, and it ends in history', async ({ browser, request }) => {
  test.setTimeout(150_000)
  await account(request, 'ada_help')
  await account(request, 'omar_help', 'monitor')
  await account(request, 'lea_help', 'monitor')
  const player = await signedIn(browser, 'ada_help')
  const omar = await signedIn(browser, 'omar_help')
  const lea = await signedIn(browser, 'lea_help')
  // Other notices are in the bell already (an organizer was made a monitor): the reports must add none.
  const bell = (page: Page) => page.getByRole('link', { name: /^Notifications/ }).getAttribute('aria-label')
  const omarBell = await bell(omar)
  const adaBell = await bell(player)

  // The drawer is on the right of every page, closed until it is asked for.
  await expect(player.getByRole('button', { name: 'Help', exact: true })).toBeVisible()
  await player.getByRole('button', { name: 'Help', exact: true }).click()
  const mine = drawer(player, 'Help')
  await expect(mine.getByText('No open reports')).toBeVisible()
  await mine.getByRole('button', { name: 'Report a problem' }).click()
  await mine.getByLabel('In a few words').fill('My instance will not start')
  await mine.getByLabel('What do you see?').fill('Start gives an error about the lab server.')
  await mine.getByRole('button', { name: 'Send report' }).click()
  await expect(mine.getByRole('heading', { name: 'My instance will not start' })).toBeVisible()
  await expect(mine.getByText('Start gives an error about the lab server.')).toBeVisible()

  // The drawer stays where it is when the player goes to another page.
  await player.getByRole('link', { name: 'Ladder' }).first().click()
  await expect(drawer(player, 'Help')).toBeVisible()
  await expect(mine.getByRole('heading', { name: 'My instance will not start' })).toBeVisible()

  // An organizer sees the count on the handle without opening anything.
  await expect(omar.getByRole('button', { name: /Help inbox, 1 waiting/ })).toBeVisible({ timeout: 20_000 })
  // The number is on the Help icon; the bell counts nothing for it.
  expect(await bell(omar)).toBe(omarBell)
  await omar.getByRole('button', { name: /Help inbox/ }).click()
  const inbox = drawer(omar, 'Help inbox')
  await inbox.getByRole('button', { name: /ada_help/ }).click()
  await expect(inbox.getByText('Unassigned')).toBeVisible()
  await inbox.getByRole('button', { name: 'Take it' }).click()
  await expect(inbox.getByText('You have this')).toBeVisible()

  // A private note never reaches the player.
  await inbox.getByLabel('Staff only', { exact: true }).check()
  await inbox.getByLabel('Staff only note').fill('secret note: lab one is overloaded')
  await inbox.getByRole('button', { name: 'Add note' }).click()
  await expect(inbox.getByText('secret note: lab one is overloaded')).toBeVisible()
  await expect(inbox.getByText('Staff only').first()).toBeVisible()
  await inbox.getByLabel('Staff only', { exact: true }).uncheck()

  // The second organizer sees who has it, and is asked before answering over them.
  await lea.getByRole('button', { name: /Help inbox/ }).click()
  const second = drawer(lea, 'Help inbox')
  await second.getByRole('radio', { name: /^All/ }).click()
  await second.getByRole('button', { name: /ada_help/ }).click()
  await expect(second.getByText('Taken by omar_help')).toBeVisible()
  await expect(second.getByRole('button', { name: 'Take it' })).toHaveCount(0)
  await second.getByLabel('Reply to the player').fill('The lab server was restarted. Try again now.')
  await second.getByRole('button', { name: 'Send reply' }).click()
  await expect(second.getByRole('alert').filter({ hasText: 'omar_help has this report' })).toBeVisible()
  await second.getByRole('button', { name: 'Answer anyway' }).click()
  await second.getByRole('button', { name: 'Send reply' }).click()
  await expect(second.getByText('The lab server was restarted. Try again now.')).toBeVisible()

  // The player reads the answer; the private note is nowhere on their page.
  await expect(mine.getByText('The lab server was restarted. Try again now.')).toBeVisible({ timeout: 20_000 })
  await expect(player.getByRole('button', { name: /^Help/ })).toBeVisible()
  expect(await bell(player)).toBe(adaBell)
  await expect(player.locator('body')).not.toContainText('secret note')
  await expect(player.locator('body')).not.toContainText('omar_help')
  await expect(player.locator('body')).not.toContainText('lea_help')

  // The player answers; the owner is told and the report waits for staff again.
  await mine.getByLabel('Your reply').fill('It works now, thank you.')
  await mine.getByRole('button', { name: 'Send', exact: true }).click()
  await expect(inbox.getByText('It works now, thank you.')).toBeVisible({ timeout: 20_000 })

  // Resolving takes it out of the active list and into history, for both sides.
  await inbox.getByRole('button', { name: 'Resolve', exact: true }).click()
  await inbox.getByLabel(/One line for the record/).fill('Lab host restarted')
  await inbox.getByRole('button', { name: 'Resolve this report' }).click()
  await expect(inbox.getByText(/Resolved/).first()).toBeVisible()
  await expect(mine.getByText('This report is resolved and kept in your history.')).toBeVisible({ timeout: 20_000 })
  await mine.getByRole('button', { name: 'Back to my reports' }).click()
  await expect(mine.getByText('No open reports')).toBeVisible()
  await mine.getByRole('radio', { name: 'History' }).click()
  await expect(mine.getByRole('button', { name: /My instance will not start/ })).toBeVisible()

  // Escape closes the drawer and the handle comes back.
  await mine.press('Escape')
  await expect(player.getByRole('button', { name: 'Help', exact: true })).toBeVisible()
  await expect(player.getByRole('complementary', { name: 'Help', exact: true })).toBeHidden()
})

test('another player cannot open a report by its link, and a visitor has no help drawer', async ({ browser, request }) => {
  const owner = await account(request, 'owner_help')
  await account(request, 'nosy_help')
  const made = await request.post('/api/v1/tickets', {
    headers: { authorization: `Bearer ${owner.token}` },
    data: { category: 'account', subject: 'A private matter', body: 'Only the organizers should read this.' },
  })
  expect(made.status()).toBe(201)
  const { id } = await made.json()

  const nosy = await signedIn(browser, 'nosy_help')
  await nosy.goto(`/events?help=${id}`)
  const box = drawer(nosy, 'Help')
  await expect(box).toBeVisible()
  await expect(box.getByRole('alert')).toContainText('could not be found')
  await expect(nosy.locator('body')).not.toContainText('A private matter')
  await expect(nosy.locator('body')).not.toContainText('Only the organizers should read this')

  // A player is never shown the organizers' inbox, even by asking for it in the address.
  await nosy.goto('/events?inbox=all')
  await expect(nosy.getByRole('complementary', { name: 'Help inbox' })).toHaveCount(0)

  const visitor = await (await browser.newContext()).newPage()
  await visitor.goto('/events')
  await expect(visitor.getByRole('button', { name: /^Help/ })).toHaveCount(0)
  await expect(visitor.getByRole('complementary')).toHaveCount(0)
})

test('the organizer console has a Help requests page with the same inbox', async ({ browser, request, page }) => {
  test.setTimeout(90_000)
  const asker = await account(request, 'asker_help')
  const made = await request.post('/api/v1/tickets', {
    headers: { authorization: `Bearer ${asker.token}` },
    data: { category: 'vpn', subject: 'VPN will not connect', body: 'The profile downloads but the tunnel never comes up.' },
  })
  expect(made.status()).toBe(201)

  await page.goto('/organizer/login')
  await page.getByRole('radio', { name: 'Password' }).click()
  await page.getByLabel('Organizer password').fill(PASSWORD)
  await page.getByRole('button', { name: 'Sign in' }).click()
  await expect(page.getByRole('heading', { name: 'Organizer', exact: true })).toBeVisible()

  // The menu shows how many are waiting, and the page lists them with the report open beside the list.
  const link = page.getByRole('navigation', { name: 'Organizer' }).getByRole('link', { name: /Help requests/ })
  await expect(link).toBeVisible()
  await expect(link.getByLabel(/waiting/)).toBeVisible()
  await link.click()
  await expect(page.getByRole('heading', { name: 'Help requests' })).toBeVisible()
  await page.getByRole('radio', { name: /^All/ }).click()
  await page.getByRole('button', { name: /asker_help/ }).click()
  await expect(page.getByRole('heading', { name: 'VPN will not connect' })).toBeVisible()
  await expect(page.getByText('The profile downloads but the tunnel never comes up.')).toBeVisible()
  // The floating drawer is the player site's; the console does not show it twice.
  await expect(page.getByRole('complementary')).toHaveCount(0)

  // The organizer password session has no account to take a report with, and says so; it can still answer.
  await page.getByRole('button', { name: 'Take it' }).click()
  await expect(page.getByRole('alert').filter({ hasText: 'your own account' })).toBeVisible()
  await page.getByLabel('Reply to the player').fill('Download the profile again and retry.')
  await page.getByRole('button', { name: 'Send reply' }).click()
  await expect(page.getByText('Download the profile again and retry.')).toBeVisible()

  // The player reads it, and a notice link opens the report on this page.
  const player = await signedIn(browser, 'asker_help')
  await player.getByRole('button', { name: /^Help/ }).click()
  await expect(player.getByRole('complementary', { name: 'Help', exact: true }).getByText('VPN will not connect')).toBeVisible()
  await page.goto(`/organizer/help?open=${(await made.json()).id}`)
  await expect(page.getByRole('heading', { name: 'VPN will not connect' })).toBeVisible()
})

test('a referee handles reports and forwards one they cannot resolve to an admin', async ({ browser, request }) => {
  test.setTimeout(120_000)
  const asker = await account(request, 'asker_fwd')
  await account(request, 'rey_fwd', 'referee')
  await account(request, 'boss_fwd', 'admin')
  const made = await request.post('/api/v1/tickets', {
    headers: { authorization: `Bearer ${asker.token}` },
    data: { category: 'instance', subject: 'Lab will not boot', body: 'The virtual machine stays black.' },
  })
  expect(made.status()).toBe(201)

  // A referee has the inbox, takes the report, and forwards it with a note.
  const rey = await signedIn(browser, 'rey_fwd')
  await rey.getByRole('button', { name: /Help inbox/ }).click()
  const box = drawer(rey, 'Help inbox')
  await box.getByRole('radio', { name: /^All/ }).click()
  await box.getByRole('button', { name: /asker_fwd/ }).click()
  await box.getByRole('button', { name: 'Take it' }).click()
  await expect(box.getByText('You have this')).toBeVisible()
  await box.getByRole('button', { name: 'Forward to admin' }).click()
  await box.getByLabel(/What should the admin know/).fill('The lab host needs a restart')
  await box.getByRole('button', { name: 'Forward this report' }).click()
  await expect(box.getByText(/With the admins, forwarded by rey_fwd/)).toBeVisible()
  // It is read only for them now: no reply box, no take, no resolve.
  await expect(box.getByLabel('Reply to the player')).toHaveCount(0)
  await expect(box.getByRole('button', { name: 'Take it' })).toHaveCount(0)
  await expect(box.getByRole('button', { name: 'Resolve', exact: true })).toHaveCount(0)
  await expect(box.getByText('An admin will answer this report')).toBeVisible()

  // The admin is told on the Help icon and answers; the player only sees the answer.
  const boss = await signedIn(browser, 'boss_fwd')
  // Reports from the other tests may be waiting too, so the number is not pinned.
  await expect(boss.getByRole('button', { name: /Help inbox, \d+ waiting/ })).toBeVisible({ timeout: 20_000 })
  await boss.getByRole('button', { name: /Help inbox/ }).click()
  const adminBox = drawer(boss, 'Help inbox')
  await adminBox.getByRole('radio', { name: /^Admins/ }).click()
  await adminBox.getByRole('button', { name: /asker_fwd/ }).click()
  await expect(adminBox.getByText('The lab host needs a restart')).toBeVisible()
  await adminBox.getByRole('button', { name: 'Take it' }).click()
  await adminBox.getByLabel('Reply to the player').fill('The lab host is restarted. Start it again.')
  await adminBox.getByRole('button', { name: 'Send reply' }).click()
  await expect(adminBox.getByText('The lab host is restarted. Start it again.')).toBeVisible()

  const player = await signedIn(browser, 'asker_fwd')
  await player.getByRole('button', { name: /^Help/ }).click()
  const mine = drawer(player, 'Help')
  await mine.getByRole('button', { name: /Lab will not boot/ }).click()
  await expect(mine.getByText('The lab host is restarted. Start it again.')).toBeVisible()
  await expect(player.locator('body')).not.toContainText('admins')
  await expect(player.locator('body')).not.toContainText('rey_fwd')
})
