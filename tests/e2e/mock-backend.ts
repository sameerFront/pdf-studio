// MOCKED native backend for browser E2E tests. This verifies UI flows and presentation
// only; it is NOT evidence of native integration (see docs/TEST_REPORT.md). The mock
// implements window.__TAURI_INTERNALS__ the way @tauri-apps/api expects it.
export const mockBackendScript = `
(() => {
  const callbacks = {};
  let nextId = 1;
  const files = [];
  let fileSeq = 0;
  const mkFile = (name, kind = 'read') => ({ id: 'grant-' + (++fileSeq), displayName: name, sizeBytes: 12345, extension: name.split('.').pop().toLowerCase(), kind, folderHint: 'Documents' });
  window.__mockCalls = [];
  const tools = ['merge-pdf','split-pdf','organize-pdf','remove-pages','extract-pages','rotate-pdf','duplicate-pages','reverse-pages','insert-pages','images-to-pdf','text-to-pdf','extract-images','compress-pdf','repair-pdf','protect-pdf','unlock-pdf','pdf-permissions','edit-metadata','remove-metadata','watermark-pdf','page-numbers','header-footer','crop-pdf','sign-pdf','edit-pdf','fill-pdf-form','pdf-to-images','pdf-to-text','flatten-pdf','redact-pdf','compare-pdf','html-to-pdf'];
  const blocked = { 'ocr-pdf': 'availability.tesseractMissing', 'word-to-pdf': 'availability.libreofficeMissing' };
  let settings = { language: 'en', theme: 'light', collisionPolicy: 'rename', historyEnabled: false, recentEnabled: false, concurrency: 2, ocrLanguages: 'eng+ara', ocrDpi: 300, defaultOutputFolder: null, tesseractPath: null, libreofficePath: null, reducedMotion: false, updateCheck: 'off', ...(window.__mockSettings || {}) };
  let tessInstalled = false;
  const handlers = {
    get_settings: () => settings,
    update_settings: (a) => (settings = a.settings),
    tool_availability: () => [...tools.map((id) => ({ id, available: true, reasonKey: null })), ...Object.entries(blocked).map(([id, r]) => ({ id, available: false, reasonKey: r }))],
    list_favorites: () => [],
    set_favorites: (a) => a.ids,
    select_input_files: (a) => (a.kind === 'pdf' ? (a.multiple ? [mkFile('B.pdf'), mkFile('A.pdf')] : [mkFile('Report.pdf')]) : [mkFile('photo.png')]),
    get_pdf_info: () => ({ pageCount: 3, encryption: 'notEncrypted', pdfVersion: '1.7', hasSignatures: false, hasAcroform: false, hasXfa: false, hasAttachments: false, hasJavascript: false, metadata: { title: null, author: null, subject: null, keywords: null, creator: null, producer: null, creationDate: null, modDate: null, hasXmp: false } }),
    get_pdf_thumbnail: () => { throw { code: 'ENGINE_MISSING', messageKey: 'errors.engineMissing', retryable: false }; },
    select_output_file: (a) => mkFile(a.defaultName + '.' + a.extension, 'outputFile'),
    select_output_folder: () => mkFile('Out', 'outputFolder'),
    list_engines: () => [{ id: 'qpdf', name: 'QPDF', version: '12.4.2', status: 'available', bundled: true, license: 'Apache-2.0', detail: null, location: 'C:/app/qpdf.exe' }, tessInstalled ? { id: 'tesseract', name: 'Tesseract OCR', version: '5.4.0', status: 'available', bundled: false, license: 'Apache-2.0', detail: 'languages: ara, eng', location: 'C:/Users/u/AppData/Local/Programs/Tesseract-OCR/tesseract.exe' } : { id: 'tesseract', name: 'Tesseract OCR', version: null, status: 'missing', bundled: false, license: 'Apache-2.0', detail: 'Install Tesseract', location: null }],
    engine_install_plans: () => [{ engine: 'tesseract', version: '5.4.0', installable: !tessInstalled, removable: tessInstalled, items: [{ name: 'tesseract-ocr-w64-setup-5.4.0.20240606.exe', host: 'github.com', bytes: 50175248, license: 'Apache-2.0' }, { name: 'ara.traineddata', host: 'raw.githubusercontent.com', bytes: 1432056, license: 'Apache-2.0' }], downloadBytes: 51607304, diskBytes: 400000000, mayPrompt: true, target: 'C:/Users/u/AppData/Local/Programs/Tesseract-OCR' }],
    install_engine: (a) => new Promise((resolve) => {
      const ch = a.onEvent.id;
      const evs = [{ phase: 'download', item: 'tesseract-ocr-w64-setup-5.4.0.20240606.exe', done: 25087624, total: 50175248 }, { phase: 'install', item: 'tesseract-ocr-w64-setup-5.4.0.20240606.exe', done: 0, total: 0 }];
      evs.forEach((ev, i) => setTimeout(() => callbacks[ch] && callbacks[ch]({ index: i, message: ev }), 100 * (i + 1)));
      setTimeout(() => { tessInstalled = true; resolve(null); }, 400);
    }),
    remove_engine: () => { tessInstalled = false; return null; },
    list_recent_files: () => [],
    list_history: () => [],
    get_app_info: () => ({ name: 'PDF Studio', version: '0.1.0', platform: 'windows', arch: 'x86_64', dataLocation: 'C:/data' }),
    check_update: () => ({ version: '9.9.9', currentVersion: '0.1.0', notes: 'New things' }),
    install_update: (a) => new Promise((_, reject) => {
      const ch = a.onEvent.id;
      setTimeout(() => callbacks[ch] && callbacks[ch]({ index: 0, message: { phase: 'download', done: 5242880, total: 10485760 } }), 50);
      window.__cancelUpdate = () => reject({ code: 'CANCELLED', messageKey: 'errors.cancelled', retryable: false });
    }),
    cancel_update: () => { window.__cancelUpdate(); return null; },
    get_job: (a) => window.__jobs[a.id],
    cancel_job: () => null,
    'plugin:event|listen': () => nextId++,
    'plugin:event|unlisten': () => null,
    start_job: (a) => {
      const id = 'job-' + (nextId++);
      const ch = a.onEvent.id;
      const base = { jobId: id, tool: a.request.tool, progress: null, messageKey: '', completedUnits: null, totalUnits: null, outputs: [], warnings: [], error: null, report: null, retryable: false };
      const seq = [
        { ...base, sequence: 1, status: 'queued' },
        { ...base, sequence: 2, status: 'running', progress: 0.5, completedUnits: 1, totalUnits: 2 },
        { ...base, sequence: 3, status: 'verifying', progress: 0.95 },
        { ...base, sequence: 4, status: 'completed', progress: 1, outputs: [{ index: 0, name: 'B-merged.pdf', sizeBytes: 2048, folderHint: 'Documents' }] },
      ];
      window.__jobs = window.__jobs || {};
      seq.forEach((ev, i) => setTimeout(() => { window.__jobs[id] = ev; callbacks[ch] && callbacks[ch]({ index: i, message: ev }); }, 50 * (i + 1)));
      return id;
    },
  };
  window.__TAURI_INTERNALS__ = {
    metadata: { currentWindow: { label: 'main' }, currentWebview: { windowLabel: 'main', label: 'main' } },
    transformCallback: (cb) => { const id = nextId++; callbacks[id] = cb; return id; },
    unregisterCallback: (id) => { delete callbacks[id]; },
    invoke: async (cmd, args) => {
      window.__mockCalls.push({ cmd, args: JSON.parse(JSON.stringify(args ?? {}, (k, v) => (v && typeof v === 'object' && 'id' in v && v.constructor && v.constructor.name === 'Channel' ? '__CHANNEL__' : v))) });
      const h = handlers[cmd];
      if (!h) return null;
      return h(args ?? {});
    },
  };
})();
`
