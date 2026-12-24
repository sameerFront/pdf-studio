// IPC contract types. These mirror the Rust DTOs (serde camelCase) in
// src-tauri/src/{grants,jobs,tools,storage,commands}.rs and crates/pdf-engine.
// tests/contracts/*.json are deserialized by Rust tests and type-checked here.

export type GrantKind = 'read' | 'outputFile' | 'outputFolder'

export interface FileRef {
  id: string
  displayName: string
  sizeBytes: number
  extension: string
  kind: GrantKind
  folderHint: string
}

export interface AppError {
  code: string
  messageKey: string
  retryable: boolean
  detail?: string | null
}

export type JobStatus =
  | 'created'
  | 'validating'
  | 'queued'
  | 'running'
  | 'verifying'
  | 'committing'
  | 'completed'
  | 'failed'
  | 'cancelled'

export interface OutputInfo {
  index: number
  name: string
  sizeBytes: number
  folderHint: string
}

export interface JobEvent {
  jobId: string
  tool: string
  sequence: number
  status: JobStatus
  progress: number | null
  messageKey: string
  completedUnits: number | null
  totalUnits: number | null
  outputs: OutputInfo[]
  warnings: string[]
  error: AppError | null
  report: Record<string, unknown> | null
  retryable: boolean
}

export interface InputRef {
  fileId: string
  password?: string
  pages?: string
}

export type Position =
  { kind: 'start' } | { kind: 'end' } | { kind: 'after'; page: number } | { kind: 'afterEach' }

export type SplitMode =
  { mode: 'everyPage' } | { mode: 'interval'; size: number } | { mode: 'ranges'; ranges: string[] }

export type OrganizedPage =
  | { kind: 'source'; input: number; page: number; rotate: number }
  | { kind: 'blank'; widthPt: number; heightPt: number }

export type Placement =
  | 'top-left'
  | 'top-center'
  | 'top-right'
  | 'middle-left'
  | 'center'
  | 'middle-right'
  | 'bottom-left'
  | 'bottom-center'
  | 'bottom-right'

export type Rgb = [number, number, number]

export type ImageSrc = { kind: 'file'; fileId: string } | { kind: 'data'; base64: string }

export type Shape =
  | { shape: 'rect'; x: number; y: number; width: number; height: number }
  | { shape: 'ellipse'; x: number; y: number; width: number; height: number }
  | { shape: 'line'; x1: number; y1: number; x2: number; y2: number }
  | { shape: 'ink'; points: [number, number][] }

export type EditItem =
  | {
      type: 'text'
      page: number
      x: number
      y: number
      text: string
      size: number
      color: Rgb
      opacity?: number
      rotation?: number
      width?: number | null
      align?: 'left' | 'center' | 'right'
    }
  | {
      type: 'image'
      page: number
      x: number
      y: number
      width: number
      height: number
      image: number
      opacity?: number
      rotation?: number
    }
  | ({
      type: 'shape'
      page: number
      stroke: Rgb | null
      fill: Rgb | null
      strokeWidth?: number
      opacity?: number
    } & Shape)
  | {
      type: 'highlight'
      page: number
      x: number
      y: number
      width: number
      height: number
      color: Rgb
      opacity?: number
    }
  | { type: 'note'; page: number; x: number; y: number; text: string; color: Rgb }

export interface FieldValue {
  name: string
  text?: string
  checked?: boolean
}

export type ImageTextFormat = 'txt' | 'docx' | 'pdf' | 'xlsx' | 'html'

export type JobRequest =
  | { tool: 'merge-pdf'; inputs: InputRef[]; output: string }
  | { tool: 'split-pdf'; input: InputRef; mode: SplitMode; output: string }
  | { tool: 'organize-pdf'; inputs: InputRef[]; pages: OrganizedPage[]; output: string }
  | { tool: 'remove-pages'; input: InputRef; pages: string; output: string }
  | { tool: 'extract-pages'; input: InputRef; pages: string; separate: boolean; output: string }
  | { tool: 'rotate-pdf'; input: InputRef; pages: string; degrees: 90 | 180 | 270; output: string }
  | {
      tool: 'duplicate-pages'
      input: InputRef
      pages: string
      copies: number
      position: Position
      output: string
    }
  | { tool: 'reverse-pages'; input: InputRef; pages: string; output: string }
  | {
      tool: 'insert-pages'
      input: InputRef
      insert:
        | { kind: 'blank'; count: number; widthPt: number; heightPt: number }
        | { kind: 'document'; input: InputRef }
      position: Position
      output: string
    }
  | {
      tool: 'images-to-pdf'
      images: string[]
      options: {
        pageSize:
          | { kind: 'image' }
          | { kind: 'a4' }
          | { kind: 'letter' }
          | { kind: 'custom'; widthPt: number; heightPt: number }
        orientation: 'auto' | 'portrait' | 'landscape'
        marginPt: number
        fit: 'contain' | 'cover'
      }
      output: string
    }
  | {
      tool: 'text-to-pdf'
      input: InputRef
      options: {
        pageWidthPt: number
        pageHeightPt: number
        marginPt: number
        fontSize: number
        lineSpacing: number
      }
      output: string
    }
  | {
      tool: 'pdf-to-images'
      input: InputRef
      options: {
        format: 'png' | 'jpeg' | 'webp' | 'tiff'
        dpi: number
        jpegQuality: number
        transparent: boolean
        pages: string
      }
      output: string
    }
  | { tool: 'pdf-to-text'; input: InputRef; options: { pages: string; separator: string }; output: string }
  | { tool: 'extract-images'; input: InputRef; pages: string; output: string }
  | {
      tool: 'compress-pdf'
      input: InputRef
      level: 'lossless' | 'balanced' | 'strong' | 'maximum'
      output: string
    }
  | { tool: 'repair-pdf'; input: InputRef; output: string }
  | { tool: 'flatten-pdf'; input: InputRef; output: string }
  | {
      tool: 'protect-pdf'
      input: InputRef
      userPassword: string
      ownerPassword?: string
      allow: string[]
      output: string
    }
  | { tool: 'unlock-pdf'; input: InputRef; output: string }
  | { tool: 'pdf-permissions'; input: InputRef; ownerPassword: string; allow: string[]; output: string }
  | {
      tool: 'edit-metadata'
      input: InputRef
      metadata: Partial<Record<'title' | 'author' | 'subject' | 'keywords' | 'creator' | 'producer', string>>
      output: string
    }
  | {
      tool: 'remove-metadata'
      input: InputRef
      options: { info: boolean; xmp: boolean; attachments: boolean; annotationAuthors: boolean }
      output: string
    }
  | {
      tool: 'watermark-pdf'
      input: InputRef
      options: {
        content: { kind: 'text'; text: string; size: number; color: Rgb } | { kind: 'image'; scale: number }
        opacity: number
        angle: number
        placement: Placement
        pages: string
      }
      image: ImageSrc | null
      output: string
    }
  | {
      tool: 'page-numbers'
      input: InputRef
      options: {
        format: string
        start: number
        placement: Placement
        margin: number
        size: number
        color: Rgb
        pages: string
      }
      output: string
    }
  | {
      tool: 'header-footer'
      input: InputRef
      options: {
        headerLeft: string
        headerCenter: string
        headerRight: string
        footerLeft: string
        footerCenter: string
        footerRight: string
        margin: number
        size: number
        color: Rgb
        pages: string
      }
      output: string
    }
  | {
      tool: 'crop-pdf'
      input: InputRef
      options: { rect: [number, number, number, number] | null; pages: string }
      output: string
    }
  | {
      tool: 'sign-pdf'
      input: InputRef
      options: {
        mark: { kind: 'image' } | { kind: 'typed'; text: string; color: Rgb }
        page: number
        rect: [number, number, number, number]
      }
      image: ImageSrc | null
      output: string
    }
  | { tool: 'edit-pdf'; input: InputRef; items: EditItem[]; images: ImageSrc[]; output: string }
  | { tool: 'fill-pdf-form'; input: InputRef; values: FieldValue[]; flatten: boolean; output: string }
  | {
      tool: 'redact-pdf'
      input: InputRef
      options: {
        areas: { page: number; x: number; y: number; width: number; height: number }[]
        terms: string[]
        dpi: number
        keepText: boolean
      }
      output: string
    }
  | { tool: 'ocr-pdf'; input: InputRef; options: OcrOptions; output: string }
  | { tool: 'scanned-pdf-to-text'; input: InputRef; options: OcrOptions; output: string }
  | {
      tool: 'image-to-text'
      images: string[]
      languages: string
      format: ImageTextFormat
      output: string
    }
  | { tool: 'office-to-pdf'; input: InputRef; output: string }
  | {
      tool: 'html-to-pdf'
      input: InputRef | null
      html: string | null
      options: { pageWidthMm: number; pageHeightMm: number; marginMm: number; landscape: boolean }
      output: string
    }
  | { tool: 'pdf-to-pdfa'; input: InputRef; output: string }
  | { tool: 'edit-original-text'; input: InputRef; edits: TextEdit[]; output: string }
  | {
      tool: 'pdf-to-word'
      input: InputRef
      options: { pages: string; includeImages: boolean }
      output: string
    }
  | {
      tool: 'pdf-to-excel'
      input: InputRef
      options: {
        pages: string
        content: 'tables' | 'tablesAndText'
        sheets: 'perPage' | 'perTable'
        tables: ManualTable[]
        manualPages: number[]
      }
      output: string
    }
  | {
      tool: 'pdf-to-powerpoint'
      input: InputRef
      options: { pages: string; mode: 'editable' | 'imageOnly' }
      output: string
    }
  | {
      tool: 'digital-signature'
      input: InputRef
      /** Read grant for a .pfx/.p12 certificate file. */
      certificate: string
      certificatePassword: string
      options: {
        reason: string
        location: string
        contactInfo: string
        stamp: SignatureStamp | null
        timestampUrl: string | null
      }
      output: string
    }

/** Visible signature; rect in display points [x, y, width, height]. */
export interface SignatureStamp {
  page: number
  rect: [number, number, number, number]
  title: string
}

/** Table area in display points with its inner column boundaries. */
export interface ManualTable {
  page: number
  x: number
  y: number
  width: number
  height: number
  columns: number[]
}

export interface DetectedTable {
  x: number
  y: number
  width: number
  height: number
  columns: number[]
  rows: string[][]
}

export interface OcrOptions {
  languages: string
  dpi: number
  pages: string
  skipTextPages: boolean
}

export type EncryptionState = 'notEncrypted' | 'encryptedNoUserPassword' | 'requiresPassword'

export interface DocumentInfo {
  pageCount: number | null
  encryption: EncryptionState
  pdfVersion: string | null
  hasSignatures: boolean
  hasAcroform: boolean
  hasXfa: boolean
  hasAttachments: boolean
  hasJavascript: boolean
  metadata: {
    title: string | null
    author: string | null
    subject: string | null
    keywords: string | null
    creator: string | null
    producer: string | null
    creationDate: string | null
    modDate: string | null
    hasXmp: boolean
  }
}

export interface FieldInfo {
  name: string
  kind: 'text' | 'checkbox' | 'radio' | 'choice' | 'signature' | 'button' | 'unknown'
  value: string | null
  options: string[]
  readOnly: boolean
  multiline: boolean
  page: number | null
}

export interface FormInfo {
  fields: FieldInfo[]
  hasXfa: boolean
}

export interface ComparePair {
  aPage: number | null
  bPage: number | null
  status: 'same' | 'changed' | 'inserted' | 'deleted'
  textSimilarity: number
  visualDifference: number | null
  addedWords: string[]
  removedWords: string[]
}

export type SignatureOverall = 'valid' | 'intactUnverifiedIdentity' | 'invalid' | 'unsupported'
export type SignatureIntegrity = 'intact' | 'modified' | 'badSignature' | 'malformed' | 'unsupported'
export type SignatureChain = 'trusted' | 'untrusted' | 'incomplete' | 'invalid' | 'notChecked'
export type SignatureValidity = 'valid' | 'expired' | 'notYetValid' | 'notChecked'

export interface SignatureReport {
  fieldName: string
  kind: 'approval' | 'certification' | 'documentTimestamp'
  subFilter: string
  signerName: string | null
  signerSubject: string | null
  issuer: string | null
  serial: string | null
  algorithm: string | null
  claimedSigningTime: string | null
  reason: string | null
  location: string | null
  contactInfo: string | null
  overall: SignatureOverall
  integrity: SignatureIntegrity
  coversWholeFile: boolean
  changesAfterSigning: boolean
  chain: SignatureChain
  chainSubjects: string[]
  validity: SignatureValidity
  signerCertExpiredNow: boolean
  timestamp: 'none' | 'trusted' | 'untrusted' | 'invalid'
  timestampTime: string | null
  timestampAuthority: string | null
  revocation: 'notChecked' | 'good' | 'revoked' | 'unavailable'
  embeddedRevocationInfo: boolean
  problems: string[]
}

export interface VerifyReport {
  signatures: SignatureReport[]
  fileSize: number
  trustSource: 'windows' | 'custom'
}

export interface TextRun {
  id: string
  text: string
  x: number
  y: number
  width: number
  height: number
  font: string
  size: number
  editable: boolean
  reason: string | null
  originalFontChars: string
  rtl: boolean
}

export interface PageRuns {
  page: number
  pageCount: number
  width: number
  height: number
  runs: TextRun[]
}

export interface TextEdit {
  page: number
  run: string
  original: string
  text: string
}

export interface ReconstructReport {
  pages: number
  paragraphs: number
  headings: number
  tables: number
  images: number
  sheets: number
  slides: number
  imageOnlyPages: number[]
  ocrPages: number[]
  vectorGraphicsPages: number[]
  rotatedTextPages: number[]
}

export interface CompareReport {
  aPages: number
  bPages: number
  pairs: ComparePair[]
  changed: number
  inserted: number
  deleted: number
}

export interface Settings {
  language: 'en' | 'ar'
  theme: 'light' | 'dark' | 'system' | 'pink' | 'blue'
  collisionPolicy: 'rename' | 'ask'
  historyEnabled: boolean
  recentEnabled: boolean
  concurrency: number
  ocrLanguages: string
  ocrDpi: number
  defaultOutputFolder: string | null
  tesseractPath: string | null
  libreofficePath: string | null
  reducedMotion: boolean
  updateCheck: 'ask' | 'on' | 'off'
}

export interface UpdateInfo {
  version: string
  currentVersion: string
  notes: string
}

export interface UpdateProgress {
  phase: 'download' | 'install'
  done: number
  total: number
}

export type EngineStatus = 'available' | 'missing' | 'incompatible' | 'failed' | 'disabled_by_license'

export interface EngineInfo {
  id: string
  name: string
  version: string | null
  status: EngineStatus
  bundled: boolean
  license: string
  detail: string | null
  location: string | null
}

export interface InstallPlanItem {
  name: string
  host: string
  bytes: number
  license: string
}

export interface InstallPlan {
  engine: 'tesseract' | 'libreoffice' | 'verapdf'
  version: string
  installable: boolean
  removable: boolean
  items: InstallPlanItem[]
  downloadBytes: number
  diskBytes: number
  mayPrompt: boolean
  target: string
}

export interface InstallProgress {
  phase: 'download' | 'verify' | 'extract' | 'install' | 'languages' | 'finish'
  item: string
  done: number
  total: number
}

export interface ToolAvailability {
  id: string
  available: boolean
  reasonKey: string | null
}

export interface HistoryEntry {
  id: string
  toolId: string
  status: string
  errorCode: string | null
  createdAt: string
  durationMs: number | null
  inputs: string[]
  outputs: { name: string; exists: boolean; sizeBytes: number | null }[]
}

export interface RecentFile {
  index: number
  name: string
  folder: string
  exists: boolean
  lastOpenedAt: string
}

export interface AppInfo {
  name: string
  version: string
  platform: string
  arch: string
  dataLocation: string
}
