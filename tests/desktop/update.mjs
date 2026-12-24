// Real update test on Windows: an INSTALLED test build (older version, release profile) is
// offered updates by a local server. Tampered and replayed updates must be refused; the
// genuine signed one must install and start. Run after scripts/build-windows.ps1.
//
// Usage: node tests/desktop/update.mjs <old-setup.exe> <new version> [--live]
//   The old build needs `http://127.0.0.1:47811/latest.json` as its first updater endpoint
//   (see docs/RELEASE.md). --live: no local server, so the GitHub endpoint is used.
import { spawn, execFileSync } from 'node:child_process'
import { createServer } from 'node:http'
import { cpSync, existsSync, readFileSync, rmSync } from 'node:fs'
import { join, resolve } from 'node:path'
import { tmpdir } from 'node:os'

const [oldSetup, newVersion, mode] = process.argv.slice(2)
const root = join(import.meta.dirname, '..', '..')
const publish = join(root, 'target', 'release', 'publish')
const installDir = join(process.env.LOCALAPPDATA, 'pdfstudio-update-test')
const exe = join(installDir, 'pdf-studio.exe')
const data = join(process.env.LOCALAPPDATA, 'app.pdfstudio.desktop', 'database')
const backup = join(tmpdir(), `pdf-studio-db-${process.pid}`)
const sleep = (ms) => new Promise((r) => setTimeout(r, ms))
const ps = (c) =>
  execFileSync('powershell.exe', ['-NoProfile', '-Command', c + '; exit 0'], { encoding: 'utf8' }).trim()
const fileVersion = () => ps(`(Get-Item '${exe}').VersionInfo.ProductVersion`)

const installed = ps(
  "@(Get-ItemProperty HKCU:\\Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\* -ea 0 | ? DisplayName -like 'PDF Studio*').Count",
)
if (installed !== '0') throw new Error('PDF Studio is already installed: uninstall it before this test')

// --- local update server ---------------------------------------------------------------
let variant = 'good'
let server
if (mode !== '--live') {
  const manifest = JSON.parse(readFileSync(join(publish, 'latest.json'), 'utf8'))
  const good = readFileSync(join(publish, `PDF-Studio-Setup-${newVersion}.exe`))
  const bad = Buffer.from(good)
  bad[bad.length >> 1] ^= 1
  server = createServer((req, res) => {
    if (req.url === '/latest.json') {
      const m = structuredClone(manifest)
      m.platforms['windows-x86_64'].url = 'http://127.0.0.1:47811/setup.exe'
      if (variant === 'replay') m.version = '9.9.9'
      res.setHeader('content-type', 'application/json')
      return res.end(JSON.stringify(m))
    }
    res.end(variant === 'tampered' ? bad : good)
  }).listen(47811, '127.0.0.1')
}

// --- webdriver ----------------------------------------------------------------------------
let sid
async function wd(method, path, body) {
  const r = await fetch('http://127.0.0.1:4455' + path, {
    method,
    headers: { 'content-type': 'application/json' },
    body: body ? JSON.stringify(body) : undefined,
  })
  const j = await r.json()
  if (j.value?.error) throw new Error(j.value.error + ': ' + j.value.message)
  return j.value
}
const exec = (script) => wd('POST', `/session/${sid}/execute/sync`, { script, args: [] })
async function until(fn, what, ms = 40000) {
  const end = Date.now() + ms
  while (Date.now() < end) {
    if (await fn()) return
    await sleep(250)
  }
  throw new Error('timeout: ' + what)
}
const has = (id) => exec(`return !!document.querySelector('[data-testid="${id}"]')`)
const click = (id) => exec(`document.querySelector('[data-testid="${id}"]').click()`)
const pageText = () => exec('return document.body.innerText')

let failed = false
if (existsSync(data)) {
  // Start with fresh settings; the person's own are restored at the end.
  cpSync(data, backup, { recursive: true })
  rmSync(data, { recursive: true })
}
// Explicit folder: the installer otherwise reuses the folder of an earlier installation.
// Backslashes matter: the installer would read "/Rust" in a path as its /R (run) option.
execFileSync(resolve(oldSetup), ['/S', `/D=${installDir}`], { windowsVerbatimArguments: true })
const driver = spawn(join(root, 'tests', 'desktop', 'bin', 'msedgedriver.exe'), ['--port=4455'], {
  stdio: 'ignore',
})
try {
  const before = fileVersion()
  await sleep(1500)
  const caps = {
    capabilities: {
      alwaysMatch: {
        browserName: 'webview2',
        'ms:edgeChromium': true,
        'ms:edgeOptions': { binary: exe, args: [] },
      },
    },
  }
  for (let i = 0; !sid; i++) {
    try {
      sid = (await wd('POST', '/session', caps)).sessionId
    } catch (e) {
      console.log(`attach attempt ${i + 1}: ${e.message.split('\n')[0]}`)
      if (i === 2) throw e
      await sleep(3000)
    }
  }
  await until(() => has('update-consent'), 'consent question')
  if (await has('update-banner')) throw new Error('checked for updates before consent')
  console.log(`PASS ${before} installed; app asks before contacting anything`)
  await click('update-consent-yes')
  await until(() => has('update-banner'), 'update offered')
  if (server) {
    for (const v of ['tampered', 'replay']) {
      variant = v
      await exec(`[...document.querySelectorAll('nav a')].find((a) => a.textContent.trim() === 'Settings').click()`)
      await until(() => has('update-check'), 'settings page')
      await click('update-check')
      const shown = v === 'replay' ? '9.9.9' : newVersion
      await until(async () => (await pageText()).includes(shown), v + ' offered')
      await exec(`document.querySelectorAll('[data-sonner-toast] [data-close-button]').forEach((b) => b.click())`)
      await sleep(800)
      await click('update-install')
      await until(async () => (await pageText()).includes('signature is not valid'), v + ' refused')
      if (fileVersion() !== before) throw new Error(v + ' update changed the installation')
      console.log(`PASS ${v} update refused, ${before} untouched`)
      await sleep(500)
    }
    variant = 'good'
    await click('update-check')
    await until(async () => !(await pageText()).includes('9.9.9'), 'good update offered')
  }
  if (!(await pageText()).includes(newVersion)) throw new Error('expected version not offered')
  await click('update-install')
  await until(() => fileVersion() === newVersion, 'new version installed', 120000)
  await until(
    () => ps(`@(Get-Process pdf-studio -ea 0 | ? Path -eq '${exe}').Count`) !== '0',
    'app restarted by the installer',
  )
  const entries = ps(
    `@(Get-ItemProperty HKCU:\\Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\* -ea 0 | ? DisplayName -like 'PDF Studio*').DisplayVersion -join ','`,
  )
  if (entries !== newVersion) throw new Error('uninstall entries: ' + entries)
  console.log(`PASS genuine update ${before} -> ${newVersion} installed and restarted`)
} catch (e) {
  failed = true
  console.log('FAIL ' + e.message)
  if (sid) console.log(await pageText().catch(() => '(no page)'))
} finally {
  server?.close()
  driver.kill()
  ps(`Get-Process pdf-studio -ea 0 | ? Path -eq '${exe}' | Stop-Process -Force`)
  await sleep(1500)
  if (existsSync(join(installDir, 'uninstall.exe'))) execFileSync(join(installDir, 'uninstall.exe'), ['/S'])
  await sleep(4000)
  // The installer remembers its folder: do not leave the test folder behind.
  ps(`Remove-Item 'HKCU:\\Software\\pdfstudio\\PDF Studio' -Recurse -ea 0`)
  if (existsSync(backup)) {
    // give the person's own settings back
    rmSync(data, { recursive: true, force: true })
    cpSync(backup, data, { recursive: true })
    rmSync(backup, { recursive: true, force: true })
  }
}
process.exit(failed ? 1 : 0)
