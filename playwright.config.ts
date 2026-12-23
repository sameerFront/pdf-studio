import { defineConfig } from '@playwright/test'

// Uses the system Microsoft Edge (Chromium) so no browser download is needed.
export default defineConfig({
  testDir: 'tests/e2e',
  timeout: 30_000,
  retries: 0,
  reporter: [['list']],
  use: {
    baseURL: 'http://localhost:1420',
    channel: 'msedge',
    headless: true,
    viewport: { width: 1280, height: 820 },
  },
  webServer: {
    command:
      'node scripts/copy-pdfjs-assets.mjs && node node_modules/vite/bin/vite.js --port 1420 --strictPort',
    url: 'http://localhost:1420',
    reuseExistingServer: true,
    timeout: 60_000,
  },
})
