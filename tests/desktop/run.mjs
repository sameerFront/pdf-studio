// Real desktop E2E: drives the actual PDF Studio window (WebView2) through tauri-driver
// + Microsoft Edge WebDriver, using the fixture-scoped test adapter compiled only into
// the `--features e2e` debug build. Outputs are verified independently with QPDF.
//
// Usage: node tests/desktop/run.mjs   (after `bun run tauri build --debug --no-bundle --features e2e`)
import { spawn, execFileSync } from 'node:child_process'
import { mkdirSync, rmSync, writeFileSync, existsSync, readFileSync, readdirSync } from 'node:fs'
import { join } from 'node:path'
import { homedir } from 'node:os'

const root = join(import.meta.dirname, '..', '..')
const app = join(root, 'target', 'debug', 'pdf-studio.exe')
const edgeDriver = join(root, 'tests', 'desktop', 'bin', 'msedgedriver.exe')
const tauriDriver = join(homedir(), '.cargo', 'bin', 'tauri-driver.exe')
const qpdf = join(root, 'src-tauri', 'resources', 'engines', 'qpdf', 'qpdf.exe')
const fixtures = join(root, 'tests', 'output', 'desktop')
const shots = join(root, 'docs', 'screenshots')
const W = 'http://127.0.0.1:4444'
const openssl = 'C:/Program Files/Git/usr/bin/openssl.exe'

// ---------- deterministic fixture PDFs (uncompressed, labelled pages) ----------
function labeledPdf(labels) {
  const objs = []
  const n = labels.length
  objs.push('<< /Type /Catalog /Pages 2 0 R >>')
  objs.push(`<< /Type /Pages /Kids [${labels.map((_, i) => `${4 + i * 2} 0 R`).join(' ')}] /Count ${n} >>`)
  objs.push('<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>')
  labels.forEach((l, i) => {
    objs.push(
      `<< /Type /Page /Parent 2 0 R /MediaBox [0 0 595 842] /Resources << /Font << /F1 3 0 R >> >> /Contents ${5 + i * 2} 0 R >>`,
    )
    const s = `BT /F1 36 Tf 72 698 Td (${l}) Tj ET`
    objs.push(`<< /Length ${s.length} >>\nstream\n${s}\nendstream`)
  })
  let out = '%PDF-1.7\n'
  const offs = []
  objs.forEach((o, i) => {
    offs.push(out.length)
    out += `${i + 1} 0 obj\n${o}\nendobj\n`
  })
  const xref = out.length
  out += `xref\n0 ${objs.length + 1}\n0000000000 65535 f \n${offs.map((o) => String(o).padStart(10, '0') + ' 00000 n \n').join('')}`
  out += `trailer\n<< /Size ${objs.length + 1} /Root 1 0 R >>\nstartxref\n${xref}\n%%EOF\n`
  return Buffer.from(out, 'latin1')
}

// ---------- minimal W3C WebDriver client ----------
let sid = null
async function wd(method, path, body) {
  const r = await fetch(`${W}${path}`, {
    method,
    headers: { 'content-type': 'application/json' },
    body: body ? JSON.stringify(body) : undefined,
  })
  const j = await r.json()
  if (j.value && j.value.error) throw new Error(`${path}: ${j.value.error} ${j.value.message}`)
  return j.value
}
const ELEM = 'element-6066-11e4-a52e-4f735466cecc'
const find = async (css) => {
  const v = await wd('POST', `/session/${sid}/element`, { using: 'css selector', value: css })
  const id = v?.[ELEM] ?? v?.ELEMENT ?? (v && Object.values(v)[0])
  if (!id) throw new Error('element not found: ' + css + ' -> ' + JSON.stringify(v))
  return id
}
const click = async (css) => wd('POST', `/session/${sid}/element/${await find(css)}/click`, {})
const type = async (css, text) => wd('POST', `/session/${sid}/element/${await find(css)}/value`, { text })
const exec = (script, args = []) => wd('POST', `/session/${sid}/execute/sync`, { script, args })
const execAsync = (script, args = []) => wd('POST', `/session/${sid}/execute/async`, { script, args })
const invoke = (cmd, args) =>
  execAsync(
    'const [c,a,done]=arguments; window.__TAURI_INTERNALS__.invoke(c,a).then(r=>done({ok:r}),e=>done({err:e}))',
    [cmd, args],
  )
async function waitFor(fn, label, timeout = 20000) {
  const t0 = Date.now()
  for (;;) {
    try {
      const v = await fn()
      if (v) return v
    } catch {
      /* retry */
    }
    if (Date.now() - t0 > timeout) throw new Error(`timeout: ${label}`)
    await new Promise((r) => setTimeout(r, 200))
  }
}
async function screenshot(name) {
  const b64 = await wd('GET', `/session/${sid}/screenshot`)
  mkdirSync(shots, { recursive: true })
  writeFileSync(join(shots, name), Buffer.from(b64, 'base64'))
}
const navigate = (path) =>
  exec(
    `window.history.pushState({}, '', ${JSON.stringify(path)}); window.dispatchEvent(new PopStateEvent('popstate'))`,
  )

// ---------- run ----------
const results = []
async function step(name, fn) {
  const t0 = Date.now()
  try {
    await fn()
    results.push({ name, ok: true, ms: Date.now() - t0 })
    console.log(`PASS ${name}`)
  } catch (e) {
    results.push({ name, ok: false, ms: Date.now() - t0, error: String(e) })
    console.log(`FAIL ${name}: ${e}`)
  }
}

for (const p of [app, edgeDriver, tauriDriver, qpdf]) if (!existsSync(p)) throw new Error(`missing ${p}`)
rmSync(fixtures, { recursive: true, force: true })
mkdirSync(fixtures, { recursive: true })
writeFileSync(join(fixtures, 'A.pdf'), labeledPdf(['A1', 'A2']))
writeFileSync(join(fixtures, 'B.pdf'), labeledPdf(['B1']))
writeFileSync(join(fixtures, 'Five.pdf'), labeledPdf(['P1', 'P2', 'P3', 'P4', 'P5']))
writeFileSync(
  join(fixtures, 'letter.rtf'),
  String.raw`{\rtf1\ansi{\fonttbl\f0\fswiss Helvetica;}\f0\pard Desktop Word fixture.\par}`,
)
// Self-signed test signer (PKCS#12) for the certificate-signature step.
if (existsSync(openssl)) {
  const o = (args) =>
    execFileSync(openssl, args, {
      cwd: fixtures,
      env: { ...process.env, MSYS_NO_PATHCONV: '1' },
      stdio: 'pipe',
    })
  o([
    'req',
    '-x509',
    '-newkey',
    'rsa:2048',
    '-nodes',
    '-keyout',
    'signer.key',
    '-out',
    'signer.pem',
    '-days',
    '30',
    '-subj',
    '/CN=Desktop E2E Signer',
  ])
  o([
    'pkcs12',
    '-export',
    '-inkey',
    'signer.key',
    '-in',
    'signer.pem',
    '-out',
    'signer.pfx',
    '-passout',
    'pass:e2e-cert-pw',
  ])
}
const hashA = execFileSync('certutil', ['-hashfile', join(fixtures, 'A.pdf'), 'SHA256'])
  .toString()
  .split('\n')[1]
  .trim()

const driver = spawn(tauriDriver, ['--port', '4444', '--native-driver', edgeDriver], {
  env: { ...process.env, PDFSTUDIO_E2E_FIXTURES: fixtures },
  stdio: 'ignore',
})
try {
  await waitFor(async () => (await fetch(`${W}/status`)).ok, 'tauri-driver')
  const s = await wd('POST', '/session', {
    capabilities: { alwaysMatch: { 'tauri:options': { application: app } } },
  })
  sid = s.sessionId
  await waitFor(() => exec('return document.querySelector("h1") !== null'), 'app loaded')
  // No update question in the way (and no network access) during these tests.
  const settings = (await invoke('get_settings', {})).ok
  if (settings.updateCheck === 'ask') {
    if (!(await exec('return !!document.querySelector("[data-testid=update-consent]")')))
      throw new Error('update question missing')
    await exec('document.querySelector("[data-testid=update-consent-no]").click()')
    await waitFor(
      () => exec('return !document.querySelector("[data-testid=update-consent]")'),
      'update question answered',
    )
  }

  await step('app window boots with real backend (engines + availability via IPC)', async () => {
    const r = await invoke('tool_availability', {})
    const merge = r.ok.find((t) => t.id === 'merge-pdf')
    if (!merge?.available) throw new Error('merge-pdf not available: ' + JSON.stringify(merge))
    const ocr = r.ok.find((t) => t.id === 'ocr-pdf')
    const off = r.ok.filter((t) => !t.available)
    if (off.length)
      throw new Error(
        'tools unexpectedly disabled on this machine: ' + off.map((t) => `${t.id}:${t.reasonKey}`).join(', '),
      )
    globalThis.ocrAvailable = ocr.available
    const eng = await invoke('list_engines', {})
    const q = eng.ok.find((e) => e.id === 'qpdf')
    if (q.status !== 'available' || q.version !== '12.4.2') throw new Error(JSON.stringify(q))
    await screenshot('home-en.png')
  })

  await step('merge vertical slice: drop B,A → output → run → B1,A1,A2', async () => {
    await navigate('/tools/merge-pdf')
    await waitFor(() => exec('return !!document.querySelector("[data-testid=add-files]")'), 'merge screen')
    const d = await invoke('e2e_drop_files', { names: ['B.pdf', 'A.pdf'] })
    if (d.err) throw new Error(JSON.stringify(d.err))
    await waitFor(
      () =>
        exec(
          'return document.querySelectorAll("[data-testid^=input-]").length === 2 && !document.body.innerText.includes("Loading")',
        ),
      'inputs listed',
    )
    const names = await exec(
      'return [...document.querySelectorAll("[data-testid^=input-]")].map(e => e.innerText.split("\\n")[0])',
    )
    if (names[0] !== 'B.pdf' || names[1] !== 'A.pdf') throw new Error('order ' + names)
    await invoke('e2e_next_output', { name: 'merged.pdf' })
    await click('[data-testid=choose-output]')
    await waitFor(
      () =>
        exec('return document.querySelector("[data-testid=choose-output]").innerText.includes("merged.pdf")'),
      'output chosen',
    )
    await click('[data-testid=run]')
    await waitFor(
      () =>
        exec(
          'const e=document.querySelector("[data-testid=job-progress]"); return e && e.dataset.status === "completed"',
        ),
      'job completed',
      30000,
    )
    await screenshot('merge-completed-en.png')
    const out = join(fixtures, 'merged.pdf')
    const pages = execFileSync(qpdf, ['--show-npages', out]).toString().trim()
    if (pages !== '3') throw new Error('pages ' + pages)
    const qdf = join(fixtures, 'merged.qdf.pdf')
    execFileSync(qpdf, ['--qdf', '--object-streams=disable', out, qdf])
    const txt = readFileSync(qdf, 'latin1')
    const order = ['(B1)', '(A1)', '(A2)'].map((l) => txt.indexOf(l))
    if (!(order[0] >= 0 && order[0] < order[1] && order[1] < order[2]))
      throw new Error('content order ' + order)
    const hashAfter = execFileSync('certutil', ['-hashfile', join(fixtures, 'A.pdf'), 'SHA256'])
      .toString()
      .split('\n')[1]
      .trim()
    if (hashAfter !== hashA) throw new Error('source modified')
  })

  await step('split to folder via real UI: 5 pages by 2 → 3 files', async () => {
    await navigate('/tools/split-pdf')
    await waitFor(() => exec('return !!document.querySelector("[data-testid=add-files]")'), 'split screen')
    await invoke('e2e_drop_files', { names: ['Five.pdf'] })
    await waitFor(
      () =>
        exec(
          'return document.querySelectorAll("[data-testid^=input-]").length === 1 && document.body.innerText.includes("5 pages")',
        ),
      'input',
    )
    await invoke('e2e_next_folder', { name: 'parts' })
    await click('[data-testid=choose-output]')
    await waitFor(
      () => exec('return document.querySelector("[data-testid=choose-output]").innerText.includes("parts")'),
      'folder chosen',
    )
    await click('[data-testid=run]')
    await waitFor(
      () =>
        exec(
          'const e=document.querySelector("[data-testid=job-progress]"); return e && e.dataset.status === "completed"',
        ),
      'split completed',
      30000,
    )
    const counts = ['Five-1.pdf', 'Five-2.pdf', 'Five-3.pdf'].map((f) =>
      execFileSync(qpdf, ['--show-npages', join(fixtures, 'parts', f)])
        .toString()
        .trim(),
    )
    if (counts.join(',') !== '2,2,1') throw new Error('counts ' + counts)
  })

  await step('protect via real UI: output requires password, AES-256 (checked with QPDF)', async () => {
    await navigate('/tools/protect-pdf')
    await waitFor(() => exec('return !!document.querySelector("[data-testid=add-files]")'), 'protect screen')
    await invoke('e2e_drop_files', { names: ['A.pdf'] })
    await waitFor(
      () => exec('return document.querySelectorAll("[data-testid^=input-]").length === 1'),
      'input',
    )
    await type('#protect-pdf-userPassword', 'e2e-pass-1')
    await type('#protect-pdf-userPassword-confirm', 'e2e-pass-1')
    await invoke('e2e_next_output', { name: 'protected.pdf' })
    await click('[data-testid=choose-output]')
    await waitFor(
      () => exec('return !document.querySelector("[data-testid=run]").disabled'),
      'run enabled',
    ).catch(async (e) => {
      throw new Error(e + ' blockers: ' + (await exec('return document.querySelector("aside").innerText')))
    })
    await click('[data-testid=run]')
    await waitFor(
      () =>
        exec(
          'const e=document.querySelector("[data-testid=job-progress]"); return e && e.dataset.status === "completed"',
        ),
      'protect completed',
      30000,
    )
    const out = join(fixtures, 'protected.pdf')
    let rc = 0
    try {
      execFileSync(qpdf, ['--requires-password', out])
    } catch (e) {
      rc = e.status
    }
    if (rc !== 0) throw new Error('expected password-protected, qpdf rc ' + rc)
    const enc = execFileSync(qpdf, ['--show-encryption', '--password=e2e-pass-1', out]).toString()
    if (!enc.includes('AESv3')) throw new Error('not AES-256')
  })

  await step('Arabic RTL in the real window', async () => {
    await navigate('/settings')
    await waitFor(() => exec('return !!document.querySelector("[data-testid=language-select]")'), 'settings')
    await exec(
      `const s=document.querySelector('[data-testid=language-select]'); s.value='ar'; s.dispatchEvent(new Event('change',{bubbles:true}))`,
    )
    await waitFor(
      () =>
        exec(
          'return document.documentElement.dir === "rtl" && document.body.innerText.includes("الإعدادات")',
        ),
      'rtl',
    )
    await navigate('/')
    await waitFor(() => exec('return document.body.innerText.includes("الأدوات الشائعة")'), 'arabic home')
    await screenshot('home-ar.png')
    const persisted = await invoke('get_settings', {})
    if (persisted.ok.language !== 'ar') throw new Error('language not persisted in SQLite')
    // Switch back through the real control so later steps see the English UI.
    await navigate('/settings')
    await waitFor(
      () => exec('return !!document.querySelector("[data-testid=language-select]")'),
      'settings again',
    )
    await exec(
      `const s=document.querySelector('[data-testid=language-select]'); s.value='en'; s.dispatchEvent(new Event('change',{bubbles:true}))`,
    )
    await waitFor(() => exec('return document.documentElement.dir === "ltr"'), 'ltr again')
  })

  await step(
    'edit original text via real UI: click a line, type, save; old text removed (QPDF)',
    async () => {
      await navigate('/tools/edit-original-text')
      await waitFor(
        () => exec('return !!document.querySelector("[data-testid=add-files]")'),
        'edit-text screen',
      )
      await invoke('e2e_drop_files', { names: ['Five.pdf'] })
      await waitFor(
        () => exec('return !!document.querySelector("[data-testid=run-r0]")'),
        'text runs listed',
        30000,
      )
      await click('[data-testid=run-r0]')
      await waitFor(() => exec('return !!document.querySelector("#text-edit-draft")'), 'editor open')
      await exec(
        `const i=document.querySelector('#text-edit-draft'); i.value='Q9 edited'; i.dispatchEvent(new Event('input',{bubbles:true}))`,
      )
      await click('[data-testid=apply-edit]')
      await waitFor(
        () => exec('return document.querySelectorAll("[data-testid=edit-list] li").length === 1'),
        'edit listed',
      )
      await screenshot('edit-text-en.png')
      await invoke('e2e_next_output', { name: 'edited-text.pdf' })
      await click('[data-testid=choose-output]')
      await waitFor(() => exec('return !document.querySelector("[data-testid=run]").disabled'), 'run enabled')
      await click('[data-testid=run]')
      await waitFor(
        () =>
          exec(
            'const e=document.querySelector("[data-testid=job-progress]"); return e && e.dataset.status === "completed"',
          ),
        'edit completed',
        30000,
      )
      const qdf = join(fixtures, 'edited-text.qdf.pdf')
      execFileSync(qpdf, ['--qdf', '--object-streams=disable', join(fixtures, 'edited-text.pdf'), qdf])
      const txt = readFileSync(qdf, 'latin1')
      const hex = Buffer.from('Q9 edited', 'latin1').toString('hex').toUpperCase()
      if (!txt.toUpperCase().includes(hex) && !txt.includes('(Q9 edited)'))
        throw new Error('new text not in content stream')
      if (txt.includes('(P1)')) throw new Error('old text still present')
      if (!txt.includes('(P2)')) throw new Error('other pages changed')
    },
  )

  await step('Word to PDF via real UI (LibreOffice)', async () => {
    const avail = await invoke('tool_availability', {})
    if (!avail.ok.find((t) => t.id === 'word-to-pdf').available) throw new Error('LibreOffice not available')
    await navigate('/tools/word-to-pdf')
    await waitFor(() => exec('return !!document.querySelector("[data-testid=add-files]")'), 'word screen')
    await invoke('e2e_drop_files', { names: ['letter.rtf'] })
    await waitFor(
      () => exec('return document.querySelectorAll("[data-testid^=input-]").length === 1'),
      'input',
    )
    await invoke('e2e_next_output', { name: 'letter.pdf' })
    await click('[data-testid=choose-output]')
    await waitFor(() => exec('return !document.querySelector("[data-testid=run]").disabled'), 'run enabled')
    await click('[data-testid=run]')
    await waitFor(
      () =>
        exec(
          'const e=document.querySelector("[data-testid=job-progress]"); return e && e.dataset.status === "completed"',
        ),
      'conversion completed',
      120000,
    )
    const qdf = join(fixtures, 'letter.qdf.pdf')
    execFileSync(qpdf, ['--qdf', '--object-streams=disable', join(fixtures, 'letter.pdf'), qdf])
    if (
      execFileSync(qpdf, ['--show-npages', join(fixtures, 'letter.pdf')])
        .toString()
        .trim() !== '1'
    )
      throw new Error('pages')
    await screenshot('word-to-pdf-en.png')
  })

  await step(
    'certificate signature via real UI, independently verified by OpenSSL, then checked in Verify',
    async () => {
      if (!existsSync(join(fixtures, 'signer.pfx'))) throw new Error('openssl missing: no test certificate')
      await navigate('/tools/digital-signature')
      await waitFor(() => exec('return !!document.querySelector("[data-testid=add-files]")'), 'sign screen')
      await invoke('e2e_drop_files', { names: ['A.pdf'] })
      await waitFor(
        () => exec('return document.querySelectorAll("[data-testid^=input-]").length === 1'),
        'input',
      )
      await invoke('e2e_next_input', { name: 'signer.pfx' })
      await click('[data-testid=pick-certificate]')
      await waitFor(
        () =>
          exec(
            'return document.querySelector("[data-testid=certificate-name]").innerText.includes("signer.pfx")',
          ),
        'certificate chosen',
      )
      await type('#digital-signature-certPassword', 'e2e-cert-pw')
      await type('#digital-signature-reason', 'E2E approval')
      await invoke('e2e_next_output', { name: 'signed.pdf' })
      await click('[data-testid=choose-output]')
      await waitFor(
        () => exec('return !document.querySelector("[data-testid=run]").disabled'),
        'run enabled',
      ).catch(async (e) => {
        throw new Error(e + ' blockers: ' + (await exec('return document.querySelector("aside").innerText')))
      })
      await click('[data-testid=run]')
      await waitFor(
        () =>
          exec(
            'const e=document.querySelector("[data-testid=job-progress]"); return e && e.dataset.status === "completed"',
          ),
        'signing completed',
        30000,
      )
      await screenshot('digital-signature-en.png')
      // Independent verification of the produced bytes with OpenSSL.
      const pdf = readFileSync(join(fixtures, 'signed.pdf'))
      const latin = pdf.toString('latin1')
      const br = /\/ByteRange \[(\d+) (\d+) (\d+) (\d+)\s*\]/.exec(latin).slice(1).map(Number)
      const raw = Buffer.from(latin.slice(br[1] + 1, br[2] - 1), 'hex')
      // /Contents is zero-padded: keep exactly the first DER element.
      const lenBytes = raw[1] & 0x80 ? raw[1] & 0x7f : 0
      const bodyLen = lenBytes ? raw.subarray(2, 2 + lenBytes).reduce((n, x) => n * 256 + x, 0) : raw[1]
      writeFileSync(join(fixtures, 'sig.der'), raw.subarray(0, 2 + lenBytes + bodyLen))
      writeFileSync(
        join(fixtures, 'signed-data.bin'),
        Buffer.concat([pdf.subarray(0, br[1]), pdf.subarray(br[2], br[2] + br[3])]),
      )
      execFileSync(
        openssl,
        [
          'cms',
          '-verify',
          '-inform',
          'DER',
          '-in',
          'sig.der',
          '-content',
          'signed-data.bin',
          '-binary',
          '-CAfile',
          'signer.pem',
          '-purpose',
          'any',
          '-out',
          'cms.out',
        ],
        { cwd: fixtures, stdio: 'pipe', env: { ...process.env, MSYS_NO_PATHCONV: '1' } },
      )
      if (
        !readFileSync(join(fixtures, 'signed.pdf'))
          .subarray(0, readFileSync(join(fixtures, 'A.pdf')).length)
          .equals(readFileSync(join(fixtures, 'A.pdf')))
      )
        throw new Error('not an incremental update of the source')
      // The Verify screen reports the (untrusted, self-signed) signature with intact content.
      await navigate('/tools/verify-signature')
      await waitFor(() => exec('return !!document.querySelector("[data-testid=add-files]")'), 'verify screen')
      await invoke('e2e_drop_files', { names: ['signed.pdf'] })
      await waitFor(
        () =>
          exec(
            'return document.querySelectorAll("[data-testid^=input-]").length === 1 && !document.querySelector("[data-testid=verify-run]").disabled',
          ),
        'verify ready',
      )
      await click('[data-testid=verify-run]')
      await waitFor(
        () => exec('return document.querySelectorAll("[data-testid=signature-card]").length === 1'),
        'signature card',
      )
      const card = await exec('return document.querySelector("[data-testid=signature-card]").innerText')
      for (const want of [
        'Desktop E2E Signer',
        'Signer not verified',
        'Unchanged since signing',
        'Not trusted',
        'E2E approval',
        'Not checked',
      ]) {
        if (!card.includes(want)) throw new Error(`verify card lacks "${want}": ${card}`)
      }
      await screenshot('verify-signature-en.png')
    },
  )

  await step('PDF to Word via real UI → LibreOffice reads every page text from the DOCX', async () => {
    await navigate('/tools/pdf-to-word')
    await waitFor(
      () => exec('return !!document.querySelector("[data-testid=add-files]")'),
      'pdf-to-word screen',
    )
    await invoke('e2e_drop_files', { names: ['Five.pdf'] })
    await waitFor(
      () => exec('return document.querySelectorAll("[data-testid^=input-]").length === 1'),
      'input',
    )
    await invoke('e2e_next_output', { name: 'five.docx' })
    await click('[data-testid=choose-output]')
    await waitFor(() => exec('return !document.querySelector("[data-testid=run]").disabled'), 'run enabled')
    await click('[data-testid=run]')
    await waitFor(
      () =>
        exec(
          'const e=document.querySelector("[data-testid=job-progress]"); return e && e.dataset.status === "completed"',
        ),
      'conversion completed',
      60000,
    )
    const summary = await exec('return document.querySelector("[data-testid=reconstruct-report]").innerText')
    if (!/5 paragraph/.test(summary)) throw new Error('report: ' + summary)
    await screenshot('pdf-to-word-en.png')
    const so = 'C:/Program Files/LibreOffice/program/soffice.exe'
    const profile = 'file:///' + join(fixtures, 'lo-profile').replaceAll(String.fromCharCode(92), '/')
    execFileSync(
      so,
      [
        `-env:UserInstallation=${profile}`,
        '--headless',
        '--norestore',
        '--convert-to',
        'txt:Text (encoded):UTF8',
        '--outdir',
        fixtures,
        join(fixtures, 'five.docx'),
      ],
      { stdio: 'pipe' },
    )
    const txt = readFileSync(join(fixtures, 'five.txt'), 'utf8')
    for (const l of ['P1', 'P2', 'P3', 'P4', 'P5'])
      if (!txt.includes(l)) throw new Error(`DOCX text lacks ${l}: ${txt}`)
    if (txt.indexOf('P1') > txt.indexOf('P5')) throw new Error('page order')
  })

  await step(
    'visual page remover: trash icon marks a page with a red X, second click restores it',
    async () => {
      await navigate('/tools/remove-pages')
      await waitFor(() => exec('return !!document.querySelector("[data-testid=add-files]")'), 'remove screen')
      await invoke('e2e_drop_files', { names: ['Five.pdf'] })
      await waitFor(
        () => exec('return document.querySelectorAll("[data-testid=remove-grid] li").length === 5'),
        'all 5 pages shown',
      )
      const marked = (n) =>
        exec(
          `return document.querySelector('[data-testid=page-${n}]').dataset.marked === 'true' && !!document.querySelector('[data-testid=page-${n}] [data-testid=removed-x]')`,
        )
      await click('[data-testid=page-2]')
      if (!(await marked(2))) throw new Error('page 2 not marked with X')
      await click('[data-testid=page-2]')
      if (await marked(2)) throw new Error('second click did not restore page 2')
      await click('[data-testid=page-2]')
      await click('[data-testid=page-4]')
      const range = await exec('return document.querySelector("#remove-pages-range").value')
      if (range !== '2, 4') throw new Error('range text ' + range)
      await waitFor(
        () => exec('return [...document.querySelectorAll("[data-testid=remove-grid] img")].length === 5'),
        'thumbnails rendered',
      )
      await screenshot('remove-pages-en.png')
      await invoke('e2e_next_output', { name: 'removed.pdf' })
      await click('[data-testid=choose-output]')
      await waitFor(() => exec('return !document.querySelector("[data-testid=run]").disabled'), 'run enabled')
      await click('[data-testid=run]')
      await waitFor(
        () =>
          exec(
            'const e=document.querySelector("[data-testid=job-progress]"); return e && e.dataset.status === "completed"',
          ),
        'remove completed',
        30000,
      )
      const out = join(fixtures, 'removed.pdf')
      const qdf = join(fixtures, 'removed.qdf.pdf')
      execFileSync(qpdf, ['--qdf', '--object-streams=disable', out, qdf])
      const txt = readFileSync(qdf, 'latin1')
      const has = (l) => txt.includes(`(${l})`)
      if (!(has('P1') && has('P3') && has('P5') && !has('P2') && !has('P4')))
        throw new Error('wrong pages kept')
    },
  )

  await step('pink and blue themes apply to the real window', async () => {
    const setTheme = async (v) => {
      await navigate('/settings')
      await waitFor(() => exec('return !!document.querySelector("[data-testid=theme-select]")'), 'settings')
      await exec(
        `const s=document.querySelector('[data-testid=theme-select]'); s.value='${v}'; s.dispatchEvent(new Event('change',{bubbles:true}))`,
      )
    }
    await setTheme('pink')
    await waitFor(
      () =>
        exec(
          'return document.documentElement.classList.contains("theme-pink") && getComputedStyle(document.body).backgroundColor === "rgb(253, 242, 248)"',
        ),
      'pink applied',
    )
    await navigate('/')
    await screenshot('theme-pink.png')
    await setTheme('blue')
    await waitFor(
      () =>
        exec(
          'return document.documentElement.classList.contains("theme-blue") && !document.documentElement.classList.contains("theme-pink") && getComputedStyle(document.body).backgroundColor === "rgb(239, 246, 255)"',
        ),
      'blue applied',
    )
    await navigate('/')
    await screenshot('theme-blue.png')
    const saved = await invoke('get_settings', {})
    if (saved.ok.theme !== 'blue') throw new Error('theme not persisted: ' + saved.ok.theme)
    await setTheme('dark')
    await waitFor(
      () =>
        exec(
          'return document.documentElement.classList.contains("dark") && !document.documentElement.classList.contains("theme-blue")',
        ),
      'dark applied',
    )
    await setTheme('system')
  })

  await step('PDF/A-2b via real UI, saved file re-validated by veraPDF outside the app', async () => {
    const avail = await invoke('tool_availability', {})
    if (!avail.ok.find((t) => t.id === 'pdf-to-pdfa').available) throw new Error('veraPDF not detected')
    await navigate('/tools/pdf-to-pdfa')
    await waitFor(() => exec('return !!document.querySelector("[data-testid=add-files]")'), 'pdfa screen')
    await invoke('e2e_drop_files', { names: ['Five.pdf'] })
    await waitFor(
      () => exec('return document.querySelectorAll("[data-testid^=input-]").length === 1'),
      'input',
    )
    await invoke('e2e_next_output', { name: 'five-pdfa.pdf' })
    await click('[data-testid=choose-output]')
    await waitFor(() => exec('return !document.querySelector("[data-testid=run]").disabled'), 'run enabled')
    await click('[data-testid=run]')
    await waitFor(
      () =>
        exec(
          'const e=document.querySelector("[data-testid=job-progress]"); return e && e.dataset.status === "completed"',
        ),
      'pdfa completed',
      180000,
    )
    await screenshot('pdf-to-pdfa-en.png')
    const local = process.env.LOCALAPPDATA
    const temurin = join(local, 'Programs', 'Temurin')
    const jre = readdirSync(temurin)[0]
    const env = {
      ...process.env,
      JAVA_HOME: join(temurin, jre),
      PATH: join(temurin, jre, 'bin') + ';' + process.env.PATH,
    }
    let out = ''
    try {
      out = execFileSync(
        'cmd.exe',
        [
          '/d',
          '/c',
          join(local, 'Programs', 'veraPDF', 'verapdf.bat'),
          '--flavour',
          '2b',
          '--format',
          'json',
          join(fixtures, 'five-pdfa.pdf'),
        ],
        { env, stdio: 'pipe' },
      ).toString()
    } catch (e) {
      out = e.stdout?.toString() ?? ''
    }
    const rep = JSON.parse(out.slice(out.indexOf('{')))
    if (rep.report.jobs[0].validationResult[0].compliant !== true) throw new Error('veraPDF: not compliant')
  })

  await step('redact via real UI: the word is gone, the other text stays selectable', async () => {
    await navigate('/tools/redact-pdf')
    await waitFor(() => exec('return !!document.querySelector("[data-testid=add-files]")'), 'redact screen')
    await invoke('e2e_drop_files', { names: ['Five.pdf'] })
    await waitFor(() => exec('return !!document.querySelector("[role=application]")'), 'page shown')
    await type('#redact-terms', 'P2')
    await exec('document.querySelector("#redact-keep-text").click()')
    await invoke('e2e_next_output', { name: 'redacted.pdf' })
    await click('[data-testid=choose-output]')
    await waitFor(() => exec('return !document.querySelector("[data-testid=run]").disabled'), 'run enabled')
    await click('[data-testid=run]')
    await waitFor(
      () =>
        exec(
          'const e=document.querySelector("[data-testid=job-progress]"); return e && e.dataset.status === "completed"',
        ),
      'redaction completed',
      60000,
    )
    await screenshot('redact-en.png')
    // The saved file, read back by the text screen of the app through the real backend.
    await navigate('/tools/pdf-to-text')
    await waitFor(() => exec('return !!document.querySelector("[data-testid=add-files]")'), 'text screen')
    await invoke('e2e_drop_files', { names: ['redacted.pdf'] })
    await waitFor(
      () => exec('return document.querySelectorAll("[data-testid^=input-]").length === 1'),
      'redacted input',
    )
    await invoke('e2e_next_output', { name: 'redacted.txt' })
    await click('[data-testid=choose-output]')
    await waitFor(() => exec('return !document.querySelector("[data-testid=run]").disabled'), 'run enabled')
    await click('[data-testid=run]')
    const text = await waitFor(
      () => existsSync(join(fixtures, 'redacted.txt')) && readFileSync(join(fixtures, 'redacted.txt'), 'utf8'),
      'text file',
    )
    for (const p of ['P1', 'P3', 'P4', 'P5']) if (!text.includes(p)) throw new Error(`${p} lost: ${text}`)
    if (text.includes('P2')) throw new Error('redacted word still present')
  })

  await step('OCR tool enabled once Tesseract is installed', async () => {
    await navigate('/tools/ocr-pdf')
    await waitFor(() => exec('return !!document.querySelector("[data-testid=add-files]")'), 'ocr screen')
    const unavailable = await exec('return !!document.querySelector("[data-testid=unavailable]")')
    if (unavailable || !globalThis.ocrAvailable) throw new Error('OCR still unavailable')
  })

  await step('image to text saved as Word via real UI: a photo of a table becomes a Word table', async () => {
    const png = join(fixtures, 'table.png').replaceAll('/', '\\')
    const draw = `Add-Type -AssemblyName System.Drawing
$b = New-Object Drawing.Bitmap 1240, 900; $g = [Drawing.Graphics]::FromImage($b); $g.Clear([Drawing.Color]::White)
$f = New-Object Drawing.Font 'Arial', 30; $p = New-Object Drawing.Pen ([Drawing.Color]::Black), 3
$g.DrawString('Office supplies ordered today', $f, [Drawing.Brushes]::Black, 100, 80)
$r = @(@('Item', 'Amount'), @('Paper', '1250'), @('Folders', '320'))
0..2 | % { $i = $_; 0..1 | % { $x = 100 + 400 * $_; $y = 220 + 100 * $i; $g.DrawRectangle($p, $x, $y, 400, 100); $g.DrawString($r[$i][$_], $f, [Drawing.Brushes]::Black, $x + 30, $y + 25) } }
$b.Save('${png}')`
    execFileSync('powershell.exe', ['-NoProfile', '-Command', draw])
    await navigate('/tools/image-to-text')
    await waitFor(() => exec('return !!document.querySelector("[data-testid=add-files]")'), 'image screen')
    await invoke('e2e_drop_files', { names: ['table.png'] })
    await waitFor(() => exec('return document.querySelectorAll("[data-testid^=input-]").length === 1'), 'image')
    await exec(
      'const s=document.querySelector("#image-to-text-format"); s.value="docx"; s.dispatchEvent(new Event("change",{bubbles:true}))',
    )
    await invoke('e2e_next_output', { name: 'table-text.docx' })
    await click('[data-testid=choose-output]')
    await waitFor(() => exec('return !document.querySelector("[data-testid=run]").disabled'), 'run enabled')
    await click('[data-testid=run]')
    await waitFor(
      () =>
        exec(
          'const e=document.querySelector("[data-testid=job-progress]"); return e && e.dataset.status === "completed"',
        ),
      'recognition completed',
      90000,
    )
    await screenshot('image-to-text-en.png')
    const xml = execFileSync('C:/Windows/System32/tar.exe', ['-xOf', join(fixtures, 'table-text.docx'), 'word/document.xml'], {
      encoding: 'utf8',
    })
    for (const w of ['<w:tbl>', 'Office supplies', 'Folders', '1250', '320'])
      if (!xml.includes(w)) throw new Error(`Word file lacks ${w}`)
  })

  await step('engines page: install plans via real IPC; installed engines show no Install button', async () => {
    const r = await invoke('engine_install_plans', {})
    if (r.err) throw new Error(JSON.stringify(r.err))
    const ids = r.ok.map((p) => p.engine).sort().join(',')
    if (ids !== 'libreoffice,tesseract,verapdf') throw new Error('plans: ' + ids)
    const lo = r.ok.find((p) => p.engine === 'libreoffice')
    if (lo.items[0].host !== 'download.documentfoundation.org' || lo.downloadBytes !== 376311808)
      throw new Error(JSON.stringify(lo))
    if (r.ok.some((p) => p.installable)) throw new Error('engines present here must not be installable')
    const bad = await invoke('install_engine', { engine: 'ghostscript', onEvent: '__CHANNEL__:999999' })
    if (bad.err?.messageKey !== 'errors.invalidInput') throw new Error('unknown engine: ' + JSON.stringify(bad))
    const rm = await invoke('remove_engine', { engine: 'tesseract' })
    if (rm.err?.code !== 'INVALID_INPUT') throw new Error('remove of a foreign install: ' + JSON.stringify(rm))
    await navigate('/engines')
    await waitFor(() => exec('return !!document.querySelector("[data-engine=tesseract]")'), 'engines page')
    const buttons = await exec('return document.querySelectorAll("[data-testid^=install-]").length')
    if (buttons !== 0) throw new Error('unexpected Install buttons: ' + buttons)
    await screenshot('engines-en.png')
  })
} finally {
  if (sid) await wd('DELETE', `/session/${sid}`).catch(() => {})
  driver.kill()
}
const passed = results.filter((r) => r.ok).length
console.log(`\nDesktop E2E: ${passed} passed, ${results.length - passed} failed`)
writeFileSync(join(fixtures, 'results.json'), JSON.stringify(results, null, 2))
process.exit(passed === results.length ? 0 : 1)
