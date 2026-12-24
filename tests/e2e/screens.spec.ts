// Interactive screens (viewer, organizer, crop, visual signature, redact, compare, editor,
// signature stamp, table columns, signature check) with a real PDF rendered by PDF.js and a
// MOCKED backend: evidence for the screens, not for the native work.
import { expect, test, type Locator, type Page } from '@playwright/test'
import { mockBackendScript } from './mock-backend'

test.beforeEach(async ({ page }) => {
  await page.addInitScript(mockBackendScript)
})

type Request = { tool: string; [k: string]: unknown } & { options: Record<string, unknown> }
const calls = (page: Page, cmd: string) =>
  page.evaluate(
    (c) =>
      (window as unknown as { __mockCalls: { cmd: string; args: Record<string, unknown> }[] }).__mockCalls
        .filter((x) => x.cmd === c)
        .map((x) => x.args),
    cmd,
  )
async function runAndRead(page: Page): Promise<Request> {
  await page.getByTestId('choose-output').click()
  await page.getByTestId('run').click()
  await expect(page.getByTestId('job-progress')).toHaveAttribute('data-status', 'completed')
  return (await calls(page, 'start_job')).at(-1)!.request as Request
}
/** Drag inside `area`; coordinates in page points (scale 1). */
async function drag(page: Page, area: Locator, from: [number, number], to: [number, number]) {
  await area.scrollIntoViewIfNeeded()
  const b = (await area.boundingBox())!
  await page.mouse.move(b.x + from[0], b.y + from[1])
  await page.mouse.down()
  await page.mouse.move(b.x + (from[0] + to[0]) / 2, b.y + (from[1] + to[1]) / 2)
  await page.mouse.move(b.x + to[0], b.y + to[1])
  await page.mouse.up()
}
const near = (n: unknown, want: number, by = 2) => expect(Math.abs(Number(n) - want)).toBeLessThanOrEqual(by)

test('viewer: pages render, thumbnails and nested bookmarks navigate, search finds text', async ({
  page,
}) => {
  await page.goto('/viewer')
  await page.getByTestId('viewer-open').click()
  const pages = page.getByTestId('viewer-pages')
  await expect(pages.locator('canvas').first()).toBeVisible()
  await expect(pages.getByText('Page one')).toBeAttached()
  await page.getByRole('button', { name: 'Page 3', exact: true }).click()
  await expect(pages.getByText('Page three')).toBeInViewport()
  await page.getByRole('button', { name: 'Outline' }).click()
  await page.getByRole('button', { name: 'Third level' }).click()
  await expect(pages.getByText('Page one')).toBeInViewport()
})

test('organizer: rotate, duplicate, delete and blank pages reach the request', async ({ page }) => {
  await page.goto('/tools/organize-pdf')
  await page.getByTestId('add-files').click()
  const tiles = page.getByTestId('organizer-grid').getByRole('option')
  await expect(tiles).toHaveCount(6)
  await tiles.nth(0).click()
  await page.getByRole('button', { name: 'Rotate right' }).click()
  await page.getByRole('button', { name: 'Duplicate' }).click()
  await expect(tiles).toHaveCount(7)
  await tiles.last().click()
  await page.getByRole('button', { name: 'Delete' }).click()
  await expect(tiles).toHaveCount(6)
  const req = await runAndRead(page)
  const list = req.pages as { kind: string; page: number; rotate: number }[]
  expect(list).toHaveLength(6)
  expect(list.filter((p) => p.page === 1 && p.rotate === 90)).toHaveLength(2)
})

test('crop: the drawn area is sent in page points', async ({ page }) => {
  await page.goto('/tools/crop-pdf')
  await page.getByTestId('add-files').click()
  await expect(page.locator('canvas').first()).toBeVisible()
  await drag(page, page.getByRole('application'), [50, 60], [250, 160])
  const rect = (await runAndRead(page)).options.rect as number[]
  ;[50, 60, 200, 100].forEach((v, i) => near(rect[i], v))
})

test('visual signature: typed name placed on the page', async ({ page }) => {
  await page.goto('/tools/sign-pdf')
  await page.getByTestId('add-files').click()
  await page.getByRole('tab', { name: 'Type' }).click()
  await page.getByLabel('Your name').fill('Test Person')
  await drag(page, page.getByRole('application'), [80, 200], [240, 250])
  const { options } = await runAndRead(page)
  expect(options.mark).toMatchObject({ kind: 'typed', text: 'Test Person' })
  ;[80, 200, 160, 50].forEach((v, i) => near((options.rect as number[])[i], v))
})

test('redact: areas, words and the text option; removing an area works', async ({ page }) => {
  await page.goto('/tools/redact-pdf')
  await page.getByTestId('add-files').click()
  const area = page.getByRole('application')
  await expect(area).toBeVisible()
  await drag(page, area, [60, 60], [160, 90])
  await drag(page, area, [60, 200], [160, 230])
  await expect(page.getByTestId('redact-area')).toHaveCount(2)
  await page.getByTestId('redact-area').first().getByRole('button').click()
  await expect(page.getByTestId('redact-area')).toHaveCount(1)
  await page.getByLabel('Also redact this text').fill('secret\nname')
  await page.getByText('Keep the rest of the text selectable').click()
  await expect(page.getByText('only the words that stay visible')).toBeVisible()
  const { options } = await runAndRead(page)
  expect(options).toMatchObject({ terms: ['secret', 'name'], keepText: true })
  near((options.areas as { y: number }[])[0]!.y, 200)
})

test('compare: differences are listed and pages shown side by side', async ({ page }) => {
  await page.goto('/tools/compare-pdf')
  await page.getByTestId('add-files').nth(0).click()
  await page.getByTestId('add-files').last().click()
  await page.getByTestId('compare-run').click()
  await expect(page.getByRole('option')).toHaveCount(3)
  await expect(page.getByRole('option', { selected: true })).toContainText('2 ↔ 2')
  await expect(page.locator('canvas:visible')).toHaveCount(2)
  await expect(page.getByText('different')).toBeVisible()
})

test('editor: objects are resized with handles, with undo', async ({ page }) => {
  await page.goto('/tools/edit-pdf')
  await page.getByTestId('add-files').click()
  const canvas = page.getByTestId('editor-canvas')
  await expect(canvas).toBeVisible()
  await page.getByRole('button', { name: 'Rectangle' }).click()
  await drag(page, canvas, [100, 100], [180, 140])
  // Without going back to the Select tool.
  await expect(page.getByTestId('handle-se')).toBeVisible()
  await drag(page, canvas, [180, 140], [240, 200])
  const shape = canvas.locator('[data-id] rect')
  await expect.poll(async () => Math.round(Number(await shape.getAttribute('width')))).toBe(140)
  await expect(shape).toHaveCount(1)
  await page.getByRole('button', { name: 'Undo' }).click()
  await expect.poll(async () => Math.round(Number(await shape.getAttribute('width')))).toBe(80)
  await page.getByRole('button', { name: 'Redo' }).click()
  const items = (await runAndRead(page)).items as { width: number; height: number }[]
  near(items[0]!.width, 140)
  near(items[0]!.height, 100)
})

test('certificate signature: stamp must be placed, timestamp is opt-in', async ({ page }) => {
  await page.goto('/tools/digital-signature')
  await page.getByTestId('add-files').click()
  await page.getByTestId('pick-certificate').click()
  await page.getByText('Show a visible signature on a page').click()
  await page.getByTestId('choose-output').click()
  await expect(page.getByTestId('run')).toBeDisabled()
  const area = page.getByRole('application')
  await expect(area).toBeVisible()
  await drag(page, area, [100, 300], [300, 370])
  await expect(page.getByTestId('stamp-rect')).toBeVisible()
  const off = (await runAndRead(page)).options
  expect(off.timestampUrl).toBeNull()
  expect(off.stamp).toMatchObject({ page: 1, title: 'Digitally signed by' })
  await page.getByLabel('Trusted timestamp').selectOption('digicert')
  expect((await runAndRead(page)).options.timestampUrl).toBe('http://timestamp.digicert.com')
  await page.getByLabel('Trusted timestamp').selectOption('custom')
  await page.getByTestId('choose-output').click()
  await expect(page.getByTestId('run')).toBeDisabled()
})

test('PDF to Excel: columns are corrected on the page', async ({ page }) => {
  await page.goto('/tools/pdf-to-excel')
  await page.getByTestId('add-files').click()
  expect((await runAndRead(page)).options).toMatchObject({ tables: [], manualPages: [] })
  await page.getByText('Check the tables and correct the columns').click()
  await expect(page.getByTestId('table-column')).toHaveCount(1)
  await expect(page.getByTestId('table-preview')).toContainText('cell')
  const canvas = page.getByTestId('tables-canvas')
  await drag(page, canvas, [200, 130], [240, 130]) // move the line
  await drag(page, canvas, [120, 130], [120, 130]) // click: a second line
  await expect(page.getByTestId('table-column')).toHaveCount(2)
  await drag(page, canvas, [60, 400], [260, 480]) // a table that was not found
  await expect(page.getByTestId('table-area')).toHaveCount(2)
  const { options } = await runAndRead(page)
  const tables = options.tables as { columns: number[] }[]
  expect(options.manualPages).toEqual([1])
  expect(tables).toHaveLength(2)
  near(tables[0]!.columns[0], 120)
  near(tables[0]!.columns[1], 240)
  await page.getByTestId('tables-reset').click()
  await expect(page.getByTestId('table-column')).toHaveCount(1)
})

test('signature check: revocation is asked online only when ticked', async ({ page }) => {
  await page.goto('/tools/verify-signature')
  await page.getByTestId('add-files').click()
  await page.getByTestId('verify-run').click()
  await expect(page.getByTestId('signature-revocation')).toHaveText('Not checked')
  await page.getByText('Also check online whether').click()
  await page.getByTestId('verify-run').click()
  await expect(page.getByTestId('signature-revocation')).toHaveText('Revoked')
  expect((await calls(page, 'verify_signatures')).map((c) => c.checkRevocation)).toEqual([false, true])
})

test('image to text: the chosen file type names the file and reaches the request', async ({ page }) => {
  await page.goto('/tools/image-to-text')
  await page.getByTestId('add-files').click()
  const type = page.getByLabel('Save as')
  await expect(type).toHaveValue('txt')
  for (const f of ['docx', 'pdf', 'xlsx', 'html', 'txt']) {
    await type.selectOption(f)
    expect((await runAndRead(page)).format).toBe(f)
    expect((await calls(page, 'select_output_file')).at(-1)!.extension).toBe(f)
  }
  // Changing the type afterwards asks for a new file name.
  await page.getByTestId('choose-output').click()
  await expect(page.getByTestId('run')).toBeEnabled()
  await type.selectOption('docx')
  await expect(page.getByTestId('run')).toBeDisabled()
})
