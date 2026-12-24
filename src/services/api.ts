// Typed Tauri gateway. The only module that calls `invoke`.
import { Channel, invoke } from '@tauri-apps/api/core'
import { listen, type UnlistenFn } from '@tauri-apps/api/event'
import type {
  AppError,
  AppInfo,
  CompareReport,
  DetectedTable,
  ManualTable,
  PageRuns,
  VerifyReport,
  DocumentInfo,
  EngineInfo,
  InstallPlan,
  InstallProgress,
  FileRef,
  FormInfo,
  HistoryEntry,
  JobEvent,
  JobRequest,
  RecentFile,
  Settings,
  ToolAvailability,
  UpdateInfo,
  UpdateProgress,
} from '@/types/contracts'

export type InputKind = 'pdf' | 'images' | 'text' | 'word' | 'excel' | 'powerpoint' | 'html' | 'certificate'

export function isAppError(e: unknown): e is AppError {
  return typeof e === 'object' && e !== null && 'code' in e && 'messageKey' in e
}

export function toAppError(e: unknown): AppError {
  if (isAppError(e)) return e
  return { code: 'INTERNAL_ERROR', messageKey: 'errors.internal', retryable: false, detail: String(e) }
}

export const api = {
  selectInputFiles: (kind: InputKind, multiple: boolean) =>
    invoke<FileRef[]>('select_input_files', { kind, multiple }),
  selectOutputFile: (defaultName: string, extension: string) =>
    invoke<FileRef | null>('select_output_file', { defaultName, extension }),
  selectOutputFolder: () => invoke<FileRef | null>('select_output_folder'),
  releaseFileGrant: (id: string) => invoke<void>('release_file_grant', { id }),
  refreshFileGrant: (id: string) => invoke<FileRef>('refresh_file_grant', { id }),
  getPdfInfo: (fileId: string, password?: string) =>
    invoke<DocumentInfo>('get_pdf_info', { fileId, password }),
  async getPdfThumbnail(fileId: string, page: number, maxPx: number, password?: string): Promise<Blob> {
    const buf = await invoke<ArrayBuffer>('get_pdf_thumbnail', { fileId, page, maxPx, password })
    return new Blob([buf], { type: 'image/png' })
  },
  async readGrantedFile(fileId: string): Promise<Uint8Array<ArrayBuffer>> {
    const buf = await invoke<ArrayBuffer>('read_granted_file', { fileId })
    return new Uint8Array(buf)
  },
  getFormFields: (fileId: string, password?: string) =>
    invoke<FormInfo>('get_form_fields', { fileId, password }),
  listTextRuns: (fileId: string, page: number, password?: string) =>
    invoke<PageRuns>('list_text_runs', { fileId, page, password }),
  listTables: (fileId: string, page: number, password: string | undefined, manual: ManualTable[] | null) =>
    invoke<DetectedTable[]>('list_tables', { fileId, page, password, manual }),
  verifySignatures: (fileId: string, password: string | undefined, checkRevocation: boolean) =>
    invoke<VerifyReport>('verify_signatures', { fileId, password, checkRevocation }),
  comparePdfs: (a: { fileId: string; password?: string }, b: { fileId: string; password?: string }) =>
    invoke<CompareReport>('compare_pdfs', { a, b }),
  async startJob(request: JobRequest, onEvent: (e: JobEvent) => void): Promise<string> {
    const channel = new Channel<JobEvent>()
    channel.onmessage = onEvent
    return invoke<string>('start_job', { request, onEvent: channel })
  },
  getJob: (id: string) => invoke<JobEvent>('get_job', { id }),
  listJobs: () => invoke<JobEvent[]>('list_jobs'),
  cancelJob: (id: string) => invoke<void>('cancel_job', { id }),
  getRetryRequest: (id: string) => invoke<JobRequest>('get_retry_request', { id }),
  openResult: (jobId: string, index: number) => invoke<void>('open_result', { jobId, index }),
  revealResult: (jobId: string, index: number) => invoke<void>('reveal_result', { jobId, index }),
  grantResult: (jobId: string, index: number) => invoke<FileRef>('grant_result', { jobId, index }),
  listEngines: () => invoke<EngineInfo[]>('list_engines'),
  toolAvailability: () => invoke<ToolAvailability[]>('tool_availability'),
  chooseEnginePath: (engine: 'tesseract' | 'libreoffice') =>
    invoke<boolean>('choose_engine_path', { engine }),
  engineInstallPlans: () => invoke<InstallPlan[]>('engine_install_plans'),
  async installEngine(
    engine: InstallPlan['engine'],
    onProgress: (p: InstallProgress) => void,
  ): Promise<void> {
    const channel = new Channel<InstallProgress>()
    channel.onmessage = onProgress
    return invoke<void>('install_engine', { engine, onEvent: channel })
  },
  cancelEngineInstall: () => invoke<void>('cancel_engine_install'),
  removeEngine: (engine: InstallPlan['engine']) => invoke<void>('remove_engine', { engine }),
  getSettings: () => invoke<Settings>('get_settings'),
  updateSettings: (settings: Settings) => invoke<Settings>('update_settings', { settings }),
  chooseDefaultOutputFolder: (clear: boolean) => invoke<Settings>('choose_default_output_folder', { clear }),
  clearCache: () => invoke<number>('clear_cache'),
  listHistory: () => invoke<HistoryEntry[]>('list_history'),
  clearHistory: () => invoke<void>('clear_history'),
  openHistoryOutput: (jobId: string, index: number, reveal: boolean) =>
    invoke<void>('open_history_output', { jobId, index, reveal }),
  listRecentFiles: () => invoke<RecentFile[]>('list_recent_files'),
  openRecentFile: (index: number) => invoke<FileRef>('open_recent_file', { index }),
  clearRecentFiles: () => invoke<void>('clear_recent_files'),
  listFavorites: () => invoke<string[]>('list_favorites'),
  setFavorites: (ids: string[]) => invoke<string[]>('set_favorites', { ids }),
  checkUpdate: () => invoke<UpdateInfo | null>('check_update'),
  async installUpdate(onProgress: (p: UpdateProgress) => void): Promise<void> {
    const channel = new Channel<UpdateProgress>()
    channel.onmessage = onProgress
    return invoke<void>('install_update', { onEvent: channel })
  },
  cancelUpdate: () => invoke<void>('cancel_update'),
  getAppInfo: () => invoke<AppInfo>('get_app_info'),
  onFilesDropped: (cb: (files: FileRef[]) => void): Promise<UnlistenFn> =>
    listen<FileRef[]>('files-dropped', (e) => cb(e.payload)),
}

export function isTauri(): boolean {
  return typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window
}
