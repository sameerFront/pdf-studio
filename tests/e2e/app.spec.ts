// Browser E2E against the Vite dev server with a MOCKED Tauri backend (presentation and
// UI-flow evidence only; native integration is covered by Rust pipeline tests and the
// desktop smoke test).
import { expect, test } from '@playwright/test'
import { mockBackendScript } from './mock-backend'

test.beforeEach(async ({ page }) => {
  await page.addInitScript(mockBackendScript)
})

test('home shows tools and bilingual search works', async ({ page }) => {
  await page.goto('/')
  await expect(page.getByRole('heading', { name: 'PDF Studio' })).toBeVisible()
  await page.getByTestId('home-search').fill('merge')
  await expect(page.getByTestId('search-results').getByText('Merge PDF')).toBeVisible()
  await page.getByTestId('home-search').fill('ضغط')
  await expect(page.getByTestId('search-results').getByText('Compress PDF')).toBeVisible()
})

test('merge flow: inputs, output, progress and result', async ({ page }) => {
  await page.goto('/tools/merge-pdf')
  await expect(page.getByRole('heading', { name: 'Merge PDF' })).toBeVisible()
  await expect(page.getByTestId('run')).toBeDisabled()
  await page.getByTestId('add-files').click()
  await expect(page.getByTestId('input-0')).toContainText('B.pdf')
  await expect(page.getByTestId('input-1')).toContainText('A.pdf')
  // reorder with keyboard-accessible buttons: move A above B
  await page.getByTestId('input-1').getByRole('button', { name: 'Move up' }).click()
  await expect(page.getByTestId('input-0')).toContainText('A.pdf')
  await page.getByTestId('choose-output').click()
  await expect(page.getByTestId('choose-output')).toContainText('A-merged.pdf')
  await page.getByTestId('run').click()
  await expect(page.getByTestId('job-progress')).toHaveAttribute('data-status', 'completed')
  await expect(page.getByTestId('job-progress')).toContainText('B-merged.pdf')
  const req = await page.evaluate(
    () =>
      (
        window as unknown as {
          __mockCalls: { cmd: string; args: { request?: { tool: string; inputs: { fileId: string }[] } } }[]
        }
      ).__mockCalls.find((c) => c.cmd === 'start_job')?.args.request,
  )
  expect(req?.tool).toBe('merge-pdf')
  expect(req?.inputs.length).toBe(2)
})

test('unavailable tools are disabled with a reason', async ({ page }) => {
  await page.goto('/tools/ocr-pdf')
  await expect(page.getByTestId('unavailable')).toContainText('Tesseract')
  await expect(page.getByTestId('run')).toBeDisabled()
})

test('Arabic UI switches to RTL', async ({ page }) => {
  await page.goto('/settings')
  await page.getByTestId('language-select').selectOption('ar')
  await expect(page.locator('html')).toHaveAttribute('dir', 'rtl')
  await expect(page.locator('html')).toHaveAttribute('lang', 'ar')
  await expect(page.getByRole('heading', { name: 'الإعدادات' })).toBeVisible()
  // navigate in-app (a reload would reset the mock backend's in-memory settings)
  await page.getByRole('link', { name: 'كل الأدوات' }).click()
  await page.locator('[data-tool=merge-pdf] a').click()
  await expect(page.getByRole('heading', { name: 'دمج PDF' })).toBeVisible()
  await expect(page.locator('html')).toHaveAttribute('dir', 'rtl')
})

test('dark theme applies semantic tokens', async ({ page }) => {
  await page.goto('/settings')
  await page.getByTestId('theme-select').selectOption('dark')
  await expect(page.locator('html')).toHaveClass(/dark/)
  const bg = await page.evaluate(() => getComputedStyle(document.body).backgroundColor)
  expect(bg).toBe('rgb(15, 23, 42)')
})

test('protect tool validates passwords before enabling run', async ({ page }) => {
  await page.goto('/tools/protect-pdf')
  await page.getByTestId('add-files').click()
  await page.getByTestId('choose-output').click()
  await page.locator('#protect-pdf-userPassword').fill('abc')
  await expect(page.getByText('Use at least 4 characters.').first()).toBeVisible()
  await page.locator('#protect-pdf-userPassword').fill('abcd1234')
  await page.locator('#protect-pdf-userPassword-confirm').fill('abcd123x')
  await expect(page.getByText('The passwords do not match.').first()).toBeVisible()
  await expect(page.getByTestId('run')).toBeDisabled()
  await page.locator('#protect-pdf-userPassword-confirm').fill('abcd1234')
  await expect(page.getByTestId('run')).toBeEnabled()
})

test('keyboard: skip link and sidebar navigation', async ({ page }) => {
  await page.goto('/')
  await page.keyboard.press('Tab')
  await expect(page.getByText('Skip to content')).toBeFocused()
  await page.getByRole('link', { name: 'Engines' }).click()
  await expect(page.locator('[data-engine="qpdf"]')).toContainText('12.4.2')
})

test('engines: install button confirms the plan, shows progress, then offers remove', async ({ page }) => {
  await page.goto('/')
  await page.getByRole('link', { name: 'Engines' }).click()
  const row = page.locator('[data-engine="tesseract"]')
  await expect(row).toContainText('Not installed')
  await page.getByTestId('install-tesseract').click()
  const dlg = page.getByTestId('install-confirm')
  await expect(dlg).toContainText('github.com')
  await expect(dlg).toContainText('47.9 MB')
  await expect(dlg).toContainText('SHA-256')
  await page.getByTestId('install-start').click()
  await expect(page.getByTestId('install-progress')).toBeVisible()
  await expect(row).toContainText('Available')
  await expect(page.getByTestId('remove-tesseract')).toBeVisible()
  const calls = await page.evaluate(
    () => (window as unknown as { __mockCalls: { cmd: string; args: { engine?: string } }[] }).__mockCalls,
  )
  expect(calls.find((c) => c.cmd === 'install_engine')?.args.engine).toBe('tesseract')
  await page.getByTestId('remove-tesseract').click()
  await page.getByTestId('remove-confirm').click()
  await expect(page.getByTestId('install-tesseract')).toBeVisible()
})

test('updates: nothing is contacted before consent; then the update is offered and can be cancelled', async ({
  page,
}) => {
  await page.addInitScript(() => {
    ;(window as unknown as { __mockSettings: object }).__mockSettings = { updateCheck: 'ask' }
  })
  await page.addInitScript(mockBackendScript)
  const calls = () =>
    page.evaluate(() =>
      (window as unknown as { __mockCalls: { cmd: string }[] }).__mockCalls.map((c) => c.cmd),
    )
  await page.goto('/')
  await expect(page.getByTestId('update-consent')).toBeVisible()
  expect(await calls()).not.toContain('check_update')
  await page.getByTestId('update-consent-yes').click()
  const banner = page.getByTestId('update-banner')
  await expect(banner).toContainText('9.9.9')
  await page.getByTestId('update-install').click()
  await expect(page.getByTestId('update-progress')).toContainText('10')
  await page.getByTestId('update-cancel').click()
  await expect(page.getByTestId('update-install')).toBeVisible()
  await page.getByRole('button', { name: 'Later' }).click()
  await expect(banner).toBeHidden()
})
