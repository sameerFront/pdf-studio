// Tool registry: one definition per tool, used by routing, search, dashboard,
// favorites and the generic tool workspace. Availability is NOT defined here: it comes
// from the backend (`tool_availability`).
import type { InputKind } from '@/services/api'
import type {
  FileRef,
  ImageTextFormat,
  InputRef,
  JobRequest,
  ManualTable,
  Placement,
  Rgb,
  SignatureStamp,
} from '@/types/contracts'

export type ToolCategory = 'organize' | 'convert' | 'optimize' | 'edit' | 'security' | 'ocr'

export type FieldValue = string | number | boolean
export type Values = Record<string, FieldValue>

export interface SelectOption {
  value: string
  labelKey: string
}

export type Field =
  | { kind: 'pages'; key: string; labelKey: string; default: string; hintKey?: string; required?: boolean }
  | {
      kind: 'select'
      key: string
      labelKey: string
      options: SelectOption[]
      default: string
      hintKey?: string
    }
  | {
      kind: 'number'
      key: string
      labelKey: string
      min: number
      max: number
      step?: number
      default: number
    }
  | {
      kind: 'text'
      key: string
      labelKey: string
      default: string
      placeholderKey?: string
      maxLength?: number
      required?: boolean
    }
  | { kind: 'textarea'; key: string; labelKey: string; default: string; placeholderKey?: string }
  | { kind: 'checkbox'; key: string; labelKey: string; default: boolean }
  | { kind: 'color'; key: string; labelKey: string; default: string }
  | {
      kind: 'password'
      key: string
      labelKey: string
      confirm?: boolean
      optional?: boolean
      /** Minimum length when a value is entered (default 4). */
      minLength?: number
    }
  | { kind: 'image'; key: string; labelKey: string }
  | { kind: 'pdf'; key: string; labelKey: string }
  | { kind: 'certificate'; key: string; labelKey: string }
  | { kind: 'permissions'; key: string; labelKey: string }
  | { kind: 'placement'; key: string; labelKey: string; default: Placement }

export type FieldWithCondition = Field & { visibleIf?: (v: Values) => boolean }

export type ToolView =
  | 'generic'
  | 'organizer'
  | 'editor'
  | 'sign'
  | 'redact'
  | 'crop'
  | 'form'
  | 'compare'
  | 'viewer'
  | 'verify'
  | 'remove'
  | 'textedit'

/** Result of the optional page panel of a tool. */
export interface PanelData {
  stamp?: SignatureStamp
  tables?: ManualTable[]
  manualPages?: number[]
  /** Why the tool cannot run yet. */
  blocked?: string
}

/** Public RFC 3161 services offered for signatures. */
export const TIMESTAMP_SERVICES: Record<string, string> = {
  digicert: 'http://timestamp.digicert.com',
  sectigo: 'http://timestamp.sectigo.com',
}

export interface BuildContext {
  panel?: PanelData
  values: Values
  inputs: { file: FileRef; password?: string; pages?: string }[]
  extra: Record<string, FileRef | undefined>
  output: string
}

export interface ToolDefinition {
  id: string
  category: ToolCategory
  icon: string
  accepts: InputKind
  multipleInputs: boolean
  minInputs: number
  output: { kind: 'file' | 'folder'; ext: 'pdf' | 'txt' | 'docx' | 'xlsx' | 'pptx'; suffix: string }
  /** Field whose value is the file type, when the user chooses it. */
  formatField?: string
  priority: 'P0' | 'P1' | 'P2'
  requiredEngines: readonly string[]
  view: ToolView
  fields: FieldWithCondition[]
  /** Interactive page panel below the file list. */
  panel?: 'stamp' | 'tables'
  /** Per-input page ranges (merge). */
  perInputPages?: boolean
  /** Warn before running: destructive or signature-invalidating changes. */
  warningKey?: string
  build?: (c: BuildContext) => JobRequest
}

export function hexToRgb(hex: string): Rgb {
  const m = /^#?([0-9a-f]{2})([0-9a-f]{2})([0-9a-f]{2})$/i.exec(hex.trim())
  if (!m) return [0, 0, 0]
  return [parseInt(m[1]!, 16) / 255, parseInt(m[2]!, 16) / 255, parseInt(m[3]!, 16) / 255]
}

const str = (v: Values, k: string) => String(v[k] ?? '')
const num = (v: Values, k: string) => Number(v[k] ?? 0)
const bool = (v: Values, k: string) => Boolean(v[k])

function first(c: BuildContext): InputRef {
  const i = c.inputs[0]
  if (!i) throw new Error('no input')
  return { fileId: i.file.id, password: i.password || undefined }
}

const pagesField = (def = ''): Field => ({
  kind: 'pages',
  key: 'pages',
  labelKey: 'fields.pages',
  default: def,
  hintKey: 'fields.pagesHint',
})

const placementOptions: Placement[] = [
  'top-left',
  'top-center',
  'top-right',
  'middle-left',
  'center',
  'middle-right',
  'bottom-left',
  'bottom-center',
  'bottom-right',
]
export { placementOptions }

const pdfFile = { kind: 'file' as const, ext: 'pdf' as const }
const P = (suffix: string) => ({ ...pdfFile, suffix })

export const TOOLS: ToolDefinition[] = [
  // ───────────── Organize
  {
    id: 'merge-pdf',
    category: 'organize',
    icon: 'Combine',
    accepts: 'pdf',
    multipleInputs: true,
    minInputs: 2,
    output: P('merged'),
    priority: 'P0',
    requiredEngines: ['qpdf'],
    view: 'generic',
    perInputPages: true,
    fields: [],
    build: (c) => ({
      tool: 'merge-pdf',
      inputs: c.inputs.map((i) => ({
        fileId: i.file.id,
        password: i.password || undefined,
        pages: i.pages || undefined,
      })),
      output: c.output,
    }),
  },
  {
    id: 'split-pdf',
    category: 'organize',
    icon: 'Scissors',
    accepts: 'pdf',
    multipleInputs: false,
    minInputs: 1,
    output: { kind: 'folder', ext: 'pdf', suffix: 'part' },
    priority: 'P0',
    requiredEngines: ['qpdf'],
    view: 'generic',
    fields: [
      {
        kind: 'select',
        key: 'mode',
        labelKey: 'fields.splitMode',
        default: 'interval',
        options: [
          { value: 'everyPage', labelKey: 'fields.splitEveryPage' },
          { value: 'interval', labelKey: 'fields.splitInterval' },
          { value: 'ranges', labelKey: 'fields.splitRanges' },
        ],
      },
      {
        kind: 'number',
        key: 'size',
        labelKey: 'fields.pagesPerFile',
        min: 1,
        max: 10000,
        default: 2,
        visibleIf: (v) => v.mode === 'interval',
      },
      {
        kind: 'text',
        key: 'ranges',
        labelKey: 'fields.rangesList',
        default: '1-3; 4-',
        placeholderKey: 'fields.rangesListHint',
        visibleIf: (v) => v.mode === 'ranges',
      },
    ],
    build: (c) => {
      const mode = str(c.values, 'mode')
      return {
        tool: 'split-pdf',
        input: first(c),
        mode:
          mode === 'everyPage'
            ? { mode: 'everyPage' }
            : mode === 'ranges'
              ? {
                  mode: 'ranges',
                  ranges: str(c.values, 'ranges')
                    .split(';')
                    .map((s) => s.trim())
                    .filter(Boolean),
                }
              : { mode: 'interval', size: num(c.values, 'size') },
        output: c.output,
      }
    },
  },
  {
    id: 'organize-pdf',
    category: 'organize',
    icon: 'LayoutGrid',
    accepts: 'pdf',
    multipleInputs: true,
    minInputs: 1,
    output: P('organized'),
    priority: 'P0',
    requiredEngines: ['qpdf', 'pdfium'],
    view: 'organizer',
    fields: [],
  },
  {
    id: 'remove-pages',
    category: 'organize',
    icon: 'FileMinus',
    accepts: 'pdf',
    multipleInputs: false,
    minInputs: 1,
    output: P('pages-removed'),
    priority: 'P0',
    requiredEngines: ['qpdf'],
    view: 'remove',
    fields: [{ ...pagesField(), labelKey: 'fields.pagesToRemove', required: true } as Field],
    build: (c) => ({
      tool: 'remove-pages',
      input: first(c),
      pages: str(c.values, 'pages'),
      output: c.output,
    }),
  },
  {
    id: 'extract-pages',
    category: 'organize',
    icon: 'FileOutput',
    accepts: 'pdf',
    multipleInputs: false,
    minInputs: 1,
    output: P('extracted'),
    priority: 'P0',
    requiredEngines: ['qpdf'],
    view: 'generic',
    fields: [
      { ...pagesField(), labelKey: 'fields.pagesToExtract', required: true } as Field,
      { kind: 'checkbox', key: 'separate', labelKey: 'fields.separateFiles', default: false },
    ],
    build: (c) => ({
      tool: 'extract-pages',
      input: first(c),
      pages: str(c.values, 'pages'),
      separate: bool(c.values, 'separate'),
      output: c.output,
    }),
  },
  {
    id: 'rotate-pdf',
    category: 'organize',
    icon: 'RotateCw',
    accepts: 'pdf',
    multipleInputs: false,
    minInputs: 1,
    output: P('rotated'),
    priority: 'P0',
    requiredEngines: ['qpdf'],
    view: 'generic',
    fields: [
      pagesField(),
      {
        kind: 'select',
        key: 'degrees',
        labelKey: 'fields.rotation',
        default: '90',
        options: [
          { value: '90', labelKey: 'fields.rotate90' },
          { value: '180', labelKey: 'fields.rotate180' },
          { value: '270', labelKey: 'fields.rotate270' },
        ],
      },
    ],
    build: (c) => ({
      tool: 'rotate-pdf',
      input: first(c),
      pages: str(c.values, 'pages'),
      degrees: Number(c.values.degrees) as 90 | 180 | 270,
      output: c.output,
    }),
  },
  {
    id: 'duplicate-pages',
    category: 'organize',
    icon: 'Copy',
    accepts: 'pdf',
    multipleInputs: false,
    minInputs: 1,
    output: P('duplicated'),
    priority: 'P0',
    requiredEngines: ['qpdf'],
    view: 'generic',
    fields: [
      { ...pagesField(), labelKey: 'fields.pagesToDuplicate', required: true } as Field,
      { kind: 'number', key: 'copies', labelKey: 'fields.copies', min: 1, max: 100, default: 1 },
      {
        kind: 'select',
        key: 'position',
        labelKey: 'fields.position',
        default: 'afterEach',
        options: [
          { value: 'afterEach', labelKey: 'fields.posAfterEach' },
          { value: 'end', labelKey: 'fields.posEnd' },
          { value: 'start', labelKey: 'fields.posStart' },
          { value: 'after', labelKey: 'fields.posAfterPage' },
        ],
      },
      {
        kind: 'number',
        key: 'afterPage',
        labelKey: 'fields.afterPage',
        min: 1,
        max: 100000,
        default: 1,
        visibleIf: (v) => v.position === 'after',
      },
    ],
    build: (c) => ({
      tool: 'duplicate-pages',
      input: first(c),
      pages: str(c.values, 'pages'),
      copies: num(c.values, 'copies'),
      position: positionOf(c.values),
      output: c.output,
    }),
  },
  {
    id: 'reverse-pages',
    category: 'organize',
    icon: 'ArrowDownUp',
    accepts: 'pdf',
    multipleInputs: false,
    minInputs: 1,
    output: P('reversed'),
    priority: 'P0',
    requiredEngines: ['qpdf'],
    view: 'generic',
    fields: [{ ...pagesField(), labelKey: 'fields.pagesToReverse' } as Field],
    build: (c) => ({
      tool: 'reverse-pages',
      input: first(c),
      pages: str(c.values, 'pages'),
      output: c.output,
    }),
  },
  {
    id: 'insert-pages',
    category: 'organize',
    icon: 'FilePlus',
    accepts: 'pdf',
    multipleInputs: false,
    minInputs: 1,
    output: P('inserted'),
    priority: 'P0',
    requiredEngines: ['qpdf'],
    view: 'generic',
    fields: [
      {
        kind: 'select',
        key: 'source',
        labelKey: 'fields.insertWhat',
        default: 'blank',
        options: [
          { value: 'blank', labelKey: 'fields.blankPages' },
          { value: 'document', labelKey: 'fields.pagesFromPdf' },
        ],
      },
      {
        kind: 'number',
        key: 'count',
        labelKey: 'fields.blankCount',
        min: 1,
        max: 1000,
        default: 1,
        visibleIf: (v) => v.source === 'blank',
      },
      {
        kind: 'select',
        key: 'size',
        labelKey: 'fields.pageSize',
        default: 'a4',
        options: [
          { value: 'a4', labelKey: 'fields.sizeA4' },
          { value: 'letter', labelKey: 'fields.sizeLetter' },
          { value: 'a4l', labelKey: 'fields.sizeA4Landscape' },
          { value: 'letterl', labelKey: 'fields.sizeLetterLandscape' },
        ],
        visibleIf: (v) => v.source === 'blank',
      },
      { kind: 'pdf', key: 'other', labelKey: 'fields.otherPdf', visibleIf: (v) => v.source === 'document' },
      {
        kind: 'pages',
        key: 'otherPages',
        labelKey: 'fields.otherPages',
        default: '',
        visibleIf: (v) => v.source === 'document',
      },
      {
        kind: 'select',
        key: 'position',
        labelKey: 'fields.position',
        default: 'end',
        options: [
          { value: 'end', labelKey: 'fields.posEnd' },
          { value: 'start', labelKey: 'fields.posStart' },
          { value: 'after', labelKey: 'fields.posAfterPage' },
        ],
      },
      {
        kind: 'number',
        key: 'afterPage',
        labelKey: 'fields.afterPage',
        min: 1,
        max: 100000,
        default: 1,
        visibleIf: (v) => v.position === 'after',
      },
    ],
    build: (c) => {
      const sizes: Record<string, [number, number]> = {
        a4: [595.28, 841.89],
        letter: [612, 792],
        a4l: [841.89, 595.28],
        letterl: [792, 612],
      }
      const [w, h] = sizes[str(c.values, 'size')] ?? [595.28, 841.89]
      const other = c.extra.other
      return {
        tool: 'insert-pages',
        input: first(c),
        insert:
          c.values.source === 'document'
            ? {
                kind: 'document',
                input: { fileId: other?.id ?? '', pages: str(c.values, 'otherPages') || undefined },
              }
            : { kind: 'blank', count: num(c.values, 'count'), widthPt: w, heightPt: h },
        position: positionOf(c.values),
        output: c.output,
      }
    },
  },
  // ───────────── Convert to PDF
  ...(['word', 'excel', 'powerpoint'] as const).map((k): ToolDefinition => ({
    id: `${k}-to-pdf`,
    category: 'convert',
    icon: k === 'word' ? 'FileText' : k === 'excel' ? 'Sheet' : 'Presentation',
    accepts: k,
    multipleInputs: false,
    minInputs: 1,
    output: P(''),
    priority: 'P1',
    requiredEngines: ['libreoffice'],
    view: 'generic',
    fields: [],
    build: (c) => ({ tool: 'office-to-pdf', input: first(c), output: c.output }),
  })),
  {
    id: 'images-to-pdf',
    category: 'convert',
    icon: 'Images',
    accepts: 'images',
    multipleInputs: true,
    minInputs: 1,
    output: P('images'),
    priority: 'P0',
    requiredEngines: ['qpdf'],
    view: 'generic',
    fields: [
      {
        kind: 'select',
        key: 'pageSize',
        labelKey: 'fields.pageSize',
        default: 'a4',
        options: [
          { value: 'a4', labelKey: 'fields.sizeA4' },
          { value: 'letter', labelKey: 'fields.sizeLetter' },
          { value: 'image', labelKey: 'fields.sizeImage' },
        ],
      },
      {
        kind: 'select',
        key: 'orientation',
        labelKey: 'fields.orientation',
        default: 'auto',
        options: [
          { value: 'auto', labelKey: 'fields.orientAuto' },
          { value: 'portrait', labelKey: 'fields.orientPortrait' },
          { value: 'landscape', labelKey: 'fields.orientLandscape' },
        ],
      },
      { kind: 'number', key: 'margin', labelKey: 'fields.marginPt', min: 0, max: 200, default: 20 },
      {
        kind: 'select',
        key: 'fit',
        labelKey: 'fields.fit',
        default: 'contain',
        options: [
          { value: 'contain', labelKey: 'fields.fitContain' },
          { value: 'cover', labelKey: 'fields.fitCover' },
        ],
      },
    ],
    build: (c) => {
      const ps = str(c.values, 'pageSize')
      return {
        tool: 'images-to-pdf',
        images: c.inputs.map((i) => i.file.id),
        options: {
          pageSize:
            ps === 'letter' ? { kind: 'letter' } : ps === 'image' ? { kind: 'image' } : { kind: 'a4' },
          orientation: str(c.values, 'orientation') as 'auto' | 'portrait' | 'landscape',
          marginPt: num(c.values, 'margin'),
          fit: str(c.values, 'fit') as 'contain' | 'cover',
        },
        output: c.output,
      }
    },
  },
  {
    id: 'html-to-pdf',
    category: 'convert',
    icon: 'Code',
    accepts: 'html',
    multipleInputs: false,
    minInputs: 0,
    output: P(''),
    priority: 'P1',
    requiredEngines: ['html-renderer'],
    view: 'generic',
    fields: [
      {
        kind: 'textarea',
        key: 'html',
        labelKey: 'fields.pasteHtml',
        default: '',
        placeholderKey: 'fields.pasteHtmlHint',
      },
      {
        kind: 'select',
        key: 'paper',
        labelKey: 'fields.pageSize',
        default: 'a4',
        options: [
          { value: 'a4', labelKey: 'fields.sizeA4' },
          { value: 'letter', labelKey: 'fields.sizeLetter' },
        ],
      },
      { kind: 'checkbox', key: 'landscape', labelKey: 'fields.landscape', default: false },
      { kind: 'number', key: 'margin', labelKey: 'fields.marginMm', min: 0, max: 50, default: 10 },
    ],
    build: (c) => {
      const letter = c.values.paper === 'letter'
      const html = str(c.values, 'html')
      const i = c.inputs[0]
      return {
        tool: 'html-to-pdf',
        input: html.trim() ? null : i ? { fileId: i.file.id } : null,
        html: html.trim() ? html : null,
        options: {
          pageWidthMm: letter ? 215.9 : 210,
          pageHeightMm: letter ? 279.4 : 297,
          marginMm: num(c.values, 'margin'),
          landscape: bool(c.values, 'landscape'),
        },
        output: c.output,
      }
    },
  },
  {
    id: 'text-to-pdf',
    category: 'convert',
    icon: 'Type',
    accepts: 'text',
    multipleInputs: false,
    minInputs: 1,
    output: P(''),
    priority: 'P0',
    requiredEngines: ['qpdf'],
    view: 'generic',
    fields: [
      {
        kind: 'select',
        key: 'paper',
        labelKey: 'fields.pageSize',
        default: 'a4',
        options: [
          { value: 'a4', labelKey: 'fields.sizeA4' },
          { value: 'letter', labelKey: 'fields.sizeLetter' },
        ],
      },
      { kind: 'number', key: 'fontSize', labelKey: 'fields.fontSize', min: 4, max: 72, default: 11 },
      { kind: 'number', key: 'margin', labelKey: 'fields.marginPt', min: 18, max: 144, default: 56 },
    ],
    build: (c) => {
      const letter = c.values.paper === 'letter'
      return {
        tool: 'text-to-pdf',
        input: first(c),
        options: {
          pageWidthPt: letter ? 612 : 595.28,
          pageHeightPt: letter ? 792 : 841.89,
          marginPt: num(c.values, 'margin'),
          fontSize: num(c.values, 'fontSize'),
          lineSpacing: 1.3,
        },
        output: c.output,
      }
    },
  },
  // ───────────── Convert from PDF
  {
    id: 'pdf-to-images',
    category: 'convert',
    icon: 'Image',
    accepts: 'pdf',
    multipleInputs: false,
    minInputs: 1,
    output: { kind: 'folder', ext: 'pdf', suffix: '' },
    priority: 'P0',
    requiredEngines: ['pdfium'],
    view: 'generic',
    fields: [
      pagesField(),
      {
        kind: 'select',
        key: 'format',
        labelKey: 'fields.imageFormat',
        default: 'png',
        options: [
          { value: 'png', labelKey: 'fields.fmtPng' },
          { value: 'jpeg', labelKey: 'fields.fmtJpeg' },
          { value: 'webp', labelKey: 'fields.fmtWebp' },
          { value: 'tiff', labelKey: 'fields.fmtTiff' },
        ],
      },
      { kind: 'number', key: 'dpi', labelKey: 'fields.dpi', min: 36, max: 600, default: 150 },
      {
        kind: 'number',
        key: 'quality',
        labelKey: 'fields.jpegQuality',
        min: 10,
        max: 100,
        default: 90,
        visibleIf: (v) => v.format === 'jpeg',
      },
      {
        kind: 'checkbox',
        key: 'transparent',
        labelKey: 'fields.transparent',
        default: false,
        visibleIf: (v) => v.format !== 'jpeg',
      },
    ],
    build: (c) => ({
      tool: 'pdf-to-images',
      input: first(c),
      options: {
        format: str(c.values, 'format') as 'png' | 'jpeg' | 'webp' | 'tiff',
        dpi: num(c.values, 'dpi'),
        jpegQuality: num(c.values, 'quality'),
        transparent: c.values.format !== 'jpeg' && bool(c.values, 'transparent'),
        pages: str(c.values, 'pages'),
      },
      output: c.output,
    }),
  },
  {
    id: 'pdf-to-text',
    category: 'convert',
    icon: 'FileType',
    accepts: 'pdf',
    multipleInputs: false,
    minInputs: 1,
    output: { kind: 'file', ext: 'txt', suffix: '' },
    priority: 'P0',
    requiredEngines: ['pdfium'],
    view: 'generic',
    fields: [
      pagesField(),
      { kind: 'text', key: 'separator', labelKey: 'fields.pageSeparator', default: '----- Page {n} -----' },
    ],
    build: (c) => ({
      tool: 'pdf-to-text',
      input: first(c),
      options: { pages: str(c.values, 'pages'), separator: `\n\n${str(c.values, 'separator')}\n\n` },
      output: c.output,
    }),
  },
  {
    id: 'extract-images',
    category: 'convert',
    icon: 'ImageDown',
    accepts: 'pdf',
    multipleInputs: false,
    minInputs: 1,
    output: { kind: 'folder', ext: 'pdf', suffix: '' },
    priority: 'P0',
    requiredEngines: ['qpdf'],
    view: 'generic',
    fields: [pagesField()],
    build: (c) => ({
      tool: 'extract-images',
      input: first(c),
      pages: str(c.values, 'pages'),
      output: c.output,
    }),
  },
  {
    id: 'pdf-to-word',
    category: 'convert',
    icon: 'FileText',
    accepts: 'pdf',
    multipleInputs: false,
    minInputs: 1,
    output: { kind: 'file', ext: 'docx', suffix: '' },
    priority: 'P2',
    requiredEngines: ['pdfium'],
    view: 'generic',
    warningKey: 'warnings.pdfToOffice',
    fields: [
      pagesField(),
      { kind: 'checkbox', key: 'includeImages', labelKey: 'fields.includeImages', default: true },
    ],
    build: (c) => ({
      tool: 'pdf-to-word',
      input: first(c),
      options: { pages: str(c.values, 'pages'), includeImages: bool(c.values, 'includeImages') },
      output: c.output,
    }),
  },
  {
    id: 'pdf-to-excel',
    category: 'convert',
    icon: 'Sheet',
    accepts: 'pdf',
    multipleInputs: false,
    minInputs: 1,
    output: { kind: 'file', ext: 'xlsx', suffix: '' },
    priority: 'P2',
    requiredEngines: ['pdfium'],
    view: 'generic',
    warningKey: 'warnings.pdfToExcel',
    panel: 'tables',
    fields: [
      pagesField(),
      {
        kind: 'select',
        key: 'content',
        labelKey: 'fields.excelContent',
        options: [
          { value: 'tables', labelKey: 'fields.excelTables' },
          { value: 'tablesAndText', labelKey: 'fields.excelTablesAndText' },
        ],
        default: 'tables',
      },
      {
        kind: 'select',
        key: 'sheets',
        labelKey: 'fields.sheetMode',
        options: [
          { value: 'perTable', labelKey: 'fields.sheetPerTable' },
          { value: 'perPage', labelKey: 'fields.sheetPerPage' },
        ],
        default: 'perTable',
      },
    ],
    build: (c) => ({
      tool: 'pdf-to-excel',
      input: first(c),
      options: {
        pages: str(c.values, 'pages'),
        content: str(c.values, 'content') === 'tablesAndText' ? 'tablesAndText' : 'tables',
        sheets: str(c.values, 'sheets') === 'perPage' ? 'perPage' : 'perTable',
        tables: c.panel?.tables ?? [],
        manualPages: c.panel?.manualPages ?? [],
      },
      output: c.output,
    }),
  },
  {
    id: 'pdf-to-powerpoint',
    category: 'convert',
    icon: 'Presentation',
    accepts: 'pdf',
    multipleInputs: false,
    minInputs: 1,
    output: { kind: 'file', ext: 'pptx', suffix: '' },
    priority: 'P2',
    requiredEngines: ['pdfium'],
    view: 'generic',
    warningKey: 'warnings.pdfToOffice',
    fields: [
      pagesField(),
      {
        kind: 'select',
        key: 'mode',
        labelKey: 'fields.pptMode',
        options: [
          { value: 'editable', labelKey: 'fields.pptEditable' },
          { value: 'imageOnly', labelKey: 'fields.pptImageOnly' },
        ],
        default: 'editable',
      },
    ],
    build: (c) => ({
      tool: 'pdf-to-powerpoint',
      input: first(c),
      options: {
        pages: str(c.values, 'pages'),
        mode: str(c.values, 'mode') === 'imageOnly' ? 'imageOnly' : 'editable',
      },
      output: c.output,
    }),
  },
  // ───────────── Optimize
  {
    id: 'compress-pdf',
    category: 'optimize',
    icon: 'Shrink',
    accepts: 'pdf',
    multipleInputs: false,
    minInputs: 1,
    output: P('compressed'),
    priority: 'P0',
    requiredEngines: ['qpdf'],
    view: 'generic',
    fields: [
      {
        kind: 'select',
        key: 'level',
        labelKey: 'fields.compression',
        default: 'lossless',
        options: [
          { value: 'lossless', labelKey: 'fields.compLossless' },
          { value: 'balanced', labelKey: 'fields.compBalanced' },
          { value: 'strong', labelKey: 'fields.compStrong' },
          { value: 'maximum', labelKey: 'fields.compMaximum' },
        ],
      },
    ],
    build: (c) => ({
      tool: 'compress-pdf',
      input: first(c),
      level: str(c.values, 'level') as 'lossless',
      output: c.output,
    }),
  },
  {
    id: 'repair-pdf',
    category: 'optimize',
    icon: 'Wrench',
    accepts: 'pdf',
    multipleInputs: false,
    minInputs: 1,
    output: P('repaired'),
    priority: 'P1',
    requiredEngines: ['qpdf'],
    view: 'generic',
    fields: [],
    build: (c) => ({ tool: 'repair-pdf', input: first(c), output: c.output }),
  },
  {
    id: 'flatten-pdf',
    category: 'optimize',
    icon: 'Layers',
    accepts: 'pdf',
    multipleInputs: false,
    minInputs: 1,
    output: P('flattened'),
    priority: 'P1',
    requiredEngines: ['pdfium'],
    view: 'generic',
    warningKey: 'warnings.flatten',
    fields: [],
    build: (c) => ({ tool: 'flatten-pdf', input: first(c), output: c.output }),
  },
  {
    id: 'pdf-to-pdfa',
    category: 'optimize',
    icon: 'Archive',
    accepts: 'pdf',
    multipleInputs: false,
    minInputs: 1,
    output: P('pdfa'),
    priority: 'P1',
    requiredEngines: ['verapdf'],
    view: 'generic',
    warningKey: 'warnings.pdfa',
    fields: [],
    build: (c) => ({ tool: 'pdf-to-pdfa', input: first(c), output: c.output }),
  },
  // ───────────── Edit
  {
    id: 'edit-pdf',
    category: 'edit',
    icon: 'PenLine',
    accepts: 'pdf',
    multipleInputs: false,
    minInputs: 1,
    output: P('edited'),
    priority: 'P0',
    requiredEngines: ['qpdf', 'pdfium'],
    view: 'editor',
    fields: [],
  },
  {
    id: 'watermark-pdf',
    category: 'edit',
    icon: 'Stamp',
    accepts: 'pdf',
    multipleInputs: false,
    minInputs: 1,
    output: P('watermarked'),
    priority: 'P0',
    requiredEngines: ['qpdf'],
    view: 'generic',
    fields: [
      {
        kind: 'select',
        key: 'kind',
        labelKey: 'fields.watermarkType',
        default: 'text',
        options: [
          { value: 'text', labelKey: 'fields.wmText' },
          { value: 'image', labelKey: 'fields.wmImage' },
        ],
      },
      {
        kind: 'text',
        key: 'text',
        labelKey: 'fields.text',
        default: 'CONFIDENTIAL',
        visibleIf: (v) => v.kind === 'text',
      },
      {
        kind: 'number',
        key: 'size',
        labelKey: 'fields.fontSize',
        min: 6,
        max: 300,
        default: 60,
        visibleIf: (v) => v.kind === 'text',
      },
      {
        kind: 'color',
        key: 'color',
        labelKey: 'fields.color',
        default: '#dc2626',
        visibleIf: (v) => v.kind === 'text',
      },
      { kind: 'image', key: 'image', labelKey: 'fields.image', visibleIf: (v) => v.kind === 'image' },
      {
        kind: 'number',
        key: 'scale',
        labelKey: 'fields.scalePercent',
        min: 5,
        max: 100,
        default: 40,
        visibleIf: (v) => v.kind === 'image',
      },
      { kind: 'number', key: 'opacity', labelKey: 'fields.opacityPercent', min: 5, max: 100, default: 30 },
      { kind: 'number', key: 'angle', labelKey: 'fields.angle', min: -180, max: 180, default: 45 },
      { kind: 'placement', key: 'placement', labelKey: 'fields.placement', default: 'center' },
      pagesField(),
    ],
    build: (c) => ({
      tool: 'watermark-pdf',
      input: first(c),
      options: {
        content:
          c.values.kind === 'image'
            ? { kind: 'image', scale: num(c.values, 'scale') / 100 }
            : {
                kind: 'text',
                text: str(c.values, 'text'),
                size: num(c.values, 'size'),
                color: hexToRgb(str(c.values, 'color')),
              },
        opacity: num(c.values, 'opacity') / 100,
        angle: num(c.values, 'angle'),
        placement: str(c.values, 'placement') as Placement,
        pages: str(c.values, 'pages'),
      },
      image: c.values.kind === 'image' && c.extra.image ? { kind: 'file', fileId: c.extra.image.id } : null,
      output: c.output,
    }),
  },
  {
    id: 'page-numbers',
    category: 'edit',
    icon: 'Hash',
    accepts: 'pdf',
    multipleInputs: false,
    minInputs: 1,
    output: P('numbered'),
    priority: 'P0',
    requiredEngines: ['qpdf'],
    view: 'generic',
    fields: [
      { kind: 'text', key: 'format', labelKey: 'fields.numberFormat', default: '{n} / {total}' },
      { kind: 'number', key: 'start', labelKey: 'fields.startNumber', min: -100000, max: 100000, default: 1 },
      { kind: 'placement', key: 'placement', labelKey: 'fields.placement', default: 'bottom-center' },
      { kind: 'number', key: 'margin', labelKey: 'fields.marginPt', min: 0, max: 200, default: 24 },
      { kind: 'number', key: 'size', labelKey: 'fields.fontSize', min: 4, max: 72, default: 10 },
      { kind: 'color', key: 'color', labelKey: 'fields.color', default: '#000000' },
      pagesField(),
    ],
    build: (c) => ({
      tool: 'page-numbers',
      input: first(c),
      options: {
        format: str(c.values, 'format'),
        start: num(c.values, 'start'),
        placement: str(c.values, 'placement') as Placement,
        margin: num(c.values, 'margin'),
        size: num(c.values, 'size'),
        color: hexToRgb(str(c.values, 'color')),
        pages: str(c.values, 'pages'),
      },
      output: c.output,
    }),
  },
  {
    id: 'crop-pdf',
    category: 'edit',
    icon: 'Crop',
    accepts: 'pdf',
    multipleInputs: false,
    minInputs: 1,
    output: P('cropped'),
    priority: 'P0',
    requiredEngines: ['qpdf', 'pdfium'],
    view: 'crop',
    fields: [],
  },
  {
    id: 'header-footer',
    category: 'edit',
    icon: 'PanelTop',
    accepts: 'pdf',
    multipleInputs: false,
    minInputs: 1,
    output: P('header-footer'),
    priority: 'P1',
    requiredEngines: ['qpdf'],
    view: 'generic',
    fields: [
      {
        kind: 'text',
        key: 'headerLeft',
        labelKey: 'fields.headerLeft',
        default: '',
        placeholderKey: 'fields.variablesHint',
      },
      { kind: 'text', key: 'headerCenter', labelKey: 'fields.headerCenter', default: '' },
      { kind: 'text', key: 'headerRight', labelKey: 'fields.headerRight', default: '{date}' },
      { kind: 'text', key: 'footerLeft', labelKey: 'fields.footerLeft', default: '{file}' },
      { kind: 'text', key: 'footerCenter', labelKey: 'fields.footerCenter', default: '' },
      { kind: 'text', key: 'footerRight', labelKey: 'fields.footerRight', default: '{page} / {total}' },
      { kind: 'number', key: 'margin', labelKey: 'fields.marginPt', min: 0, max: 200, default: 24 },
      { kind: 'number', key: 'size', labelKey: 'fields.fontSize', min: 4, max: 48, default: 9 },
      { kind: 'color', key: 'color', labelKey: 'fields.color', default: '#334155' },
      pagesField(),
    ],
    build: (c) => ({
      tool: 'header-footer',
      input: first(c),
      options: {
        headerLeft: str(c.values, 'headerLeft'),
        headerCenter: str(c.values, 'headerCenter'),
        headerRight: str(c.values, 'headerRight'),
        footerLeft: str(c.values, 'footerLeft'),
        footerCenter: str(c.values, 'footerCenter'),
        footerRight: str(c.values, 'footerRight'),
        margin: num(c.values, 'margin'),
        size: num(c.values, 'size'),
        color: hexToRgb(str(c.values, 'color')),
        pages: str(c.values, 'pages'),
      },
      output: c.output,
    }),
  },
  {
    id: 'edit-metadata',
    category: 'edit',
    icon: 'Tags',
    accepts: 'pdf',
    multipleInputs: false,
    minInputs: 1,
    output: P('metadata'),
    priority: 'P0',
    requiredEngines: ['qpdf'],
    view: 'generic',
    fields: (['title', 'author', 'subject', 'keywords', 'creator', 'producer'] as const).map((k): Field => ({
      kind: 'text',
      key: k,
      labelKey: `fields.meta.${k}`,
      default: '',
      maxLength: 4096,
    })),
    build: (c) => ({
      tool: 'edit-metadata',
      input: first(c),
      metadata: Object.fromEntries(
        (['title', 'author', 'subject', 'keywords', 'creator', 'producer'] as const).map((k) => [
          k,
          str(c.values, k),
        ]),
      ),
      output: c.output,
    }),
  },
  {
    id: 'sign-pdf',
    category: 'edit',
    icon: 'Signature',
    accepts: 'pdf',
    multipleInputs: false,
    minInputs: 1,
    output: P('signed'),
    priority: 'P1',
    requiredEngines: ['qpdf', 'pdfium'],
    view: 'sign',
    warningKey: 'warnings.visualSignature',
    fields: [],
  },
  {
    id: 'redact-pdf',
    category: 'edit',
    icon: 'EyeOff',
    accepts: 'pdf',
    multipleInputs: false,
    minInputs: 1,
    output: P('redacted'),
    priority: 'P1',
    requiredEngines: ['pdfium'],
    view: 'redact',
    warningKey: 'warnings.redact',
    fields: [],
  },
  {
    id: 'compare-pdf',
    category: 'edit',
    icon: 'GitCompare',
    accepts: 'pdf',
    multipleInputs: false,
    minInputs: 0,
    output: P(''),
    priority: 'P1',
    requiredEngines: ['pdfium'],
    view: 'compare',
    fields: [],
  },
  {
    id: 'fill-pdf-form',
    category: 'edit',
    icon: 'ClipboardList',
    accepts: 'pdf',
    multipleInputs: false,
    minInputs: 1,
    output: P('filled'),
    priority: 'P1',
    requiredEngines: ['qpdf'],
    view: 'form',
    fields: [],
  },
  {
    id: 'edit-original-text',
    category: 'edit',
    icon: 'TextCursorInput',
    accepts: 'pdf',
    multipleInputs: false,
    minInputs: 1,
    output: P('edited'),
    priority: 'P2',
    requiredEngines: ['pdfium'],
    view: 'textedit',
    fields: [],
  },
  // ───────────── Security
  {
    id: 'protect-pdf',
    category: 'security',
    icon: 'Lock',
    accepts: 'pdf',
    multipleInputs: false,
    minInputs: 1,
    output: P('protected'),
    priority: 'P0',
    requiredEngines: ['qpdf'],
    view: 'generic',
    fields: [
      { kind: 'password', key: 'userPassword', labelKey: 'fields.openPassword', confirm: true },
      { kind: 'password', key: 'ownerPassword', labelKey: 'fields.ownerPasswordOptional', optional: true },
      { kind: 'permissions', key: 'allow', labelKey: 'fields.allowedActions' },
    ],
    build: (c) => ({
      tool: 'protect-pdf',
      input: first(c),
      userPassword: str(c.values, 'userPassword'),
      ownerPassword: str(c.values, 'ownerPassword') || undefined,
      allow: permissionsOf(c.values),
      output: c.output,
    }),
  },
  {
    id: 'unlock-pdf',
    category: 'security',
    icon: 'LockOpen',
    accepts: 'pdf',
    multipleInputs: false,
    minInputs: 1,
    output: P('unlocked'),
    priority: 'P0',
    requiredEngines: ['qpdf'],
    view: 'generic',
    fields: [],
    build: (c) => ({ tool: 'unlock-pdf', input: first(c), output: c.output }),
  },
  {
    id: 'pdf-permissions',
    category: 'security',
    icon: 'ShieldCheck',
    accepts: 'pdf',
    multipleInputs: false,
    minInputs: 1,
    output: P('restricted'),
    priority: 'P0',
    requiredEngines: ['qpdf'],
    view: 'generic',
    warningKey: 'warnings.permissions',
    fields: [
      { kind: 'password', key: 'ownerPassword', labelKey: 'fields.ownerPassword', confirm: true },
      { kind: 'permissions', key: 'allow', labelKey: 'fields.allowedActions' },
    ],
    build: (c) => ({
      tool: 'pdf-permissions',
      input: first(c),
      ownerPassword: str(c.values, 'ownerPassword'),
      allow: permissionsOf(c.values),
      output: c.output,
    }),
  },
  {
    id: 'remove-metadata',
    category: 'security',
    icon: 'Eraser',
    accepts: 'pdf',
    multipleInputs: false,
    minInputs: 1,
    output: P('clean'),
    priority: 'P0',
    requiredEngines: ['qpdf'],
    view: 'generic',
    fields: [
      { kind: 'checkbox', key: 'info', labelKey: 'fields.rmInfo', default: true },
      { kind: 'checkbox', key: 'xmp', labelKey: 'fields.rmXmp', default: true },
      { kind: 'checkbox', key: 'attachments', labelKey: 'fields.rmAttachments', default: false },
      { kind: 'checkbox', key: 'annotationAuthors', labelKey: 'fields.rmAuthors', default: true },
    ],
    build: (c) => ({
      tool: 'remove-metadata',
      input: first(c),
      options: {
        info: bool(c.values, 'info'),
        xmp: bool(c.values, 'xmp'),
        attachments: bool(c.values, 'attachments'),
        annotationAuthors: bool(c.values, 'annotationAuthors'),
      },
      output: c.output,
    }),
  },
  {
    id: 'digital-signature',
    category: 'security',
    icon: 'BadgeCheck',
    accepts: 'pdf',
    multipleInputs: false,
    minInputs: 1,
    output: P('signed'),
    priority: 'P2',
    requiredEngines: [],
    view: 'generic',
    warningKey: 'warnings.digitalSignature',
    panel: 'stamp',
    fields: [
      { kind: 'certificate', key: 'certificate', labelKey: 'fields.certificate' },
      {
        kind: 'password',
        key: 'certPassword',
        labelKey: 'fields.certificatePassword',
        optional: true,
        minLength: 0,
      },
      { kind: 'text', key: 'reason', labelKey: 'fields.signReason', default: '', maxLength: 200 },
      { kind: 'text', key: 'location', labelKey: 'fields.signLocation', default: '', maxLength: 200 },
      { kind: 'text', key: 'contactInfo', labelKey: 'fields.signContact', default: '', maxLength: 200 },
      {
        kind: 'select',
        key: 'timestamp',
        labelKey: 'fields.timestamp',
        options: [
          { value: 'none', labelKey: 'fields.timestampNone' },
          { value: 'digicert', labelKey: 'fields.timestampDigicert' },
          { value: 'sectigo', labelKey: 'fields.timestampSectigo' },
          { value: 'custom', labelKey: 'fields.timestampCustom' },
        ],
        default: 'none',
        hintKey: 'fields.timestampHint',
      },
      {
        kind: 'text',
        key: 'timestampUrl',
        labelKey: 'fields.timestampUrl',
        default: '',
        maxLength: 300,
        required: true,
        visibleIf: (v) => v.timestamp === 'custom',
      },
    ],
    build: (c) => {
      const cert = c.extra.certificate
      if (!cert) throw new Error('no certificate')
      const service = str(c.values, 'timestamp')
      return {
        tool: 'digital-signature',
        input: first(c),
        certificate: cert.id,
        certificatePassword: str(c.values, 'certPassword'),
        options: {
          reason: str(c.values, 'reason').trim(),
          location: str(c.values, 'location').trim(),
          contactInfo: str(c.values, 'contactInfo').trim(),
          stamp: c.panel?.stamp ?? null,
          timestampUrl:
            service === 'custom'
              ? str(c.values, 'timestampUrl').trim()
              : (TIMESTAMP_SERVICES[service] ?? null),
        },
        output: c.output,
      }
    },
  },
  {
    id: 'verify-signature',
    category: 'security',
    icon: 'ScanSearch',
    accepts: 'pdf',
    multipleInputs: false,
    minInputs: 1,
    output: P(''),
    priority: 'P2',
    requiredEngines: [],
    view: 'verify',
    fields: [],
  },
  // ───────────── OCR
  {
    id: 'ocr-pdf',
    category: 'ocr',
    icon: 'ScanText',
    accepts: 'pdf',
    multipleInputs: false,
    minInputs: 1,
    output: P('searchable'),
    priority: 'P1',
    requiredEngines: ['tesseract'],
    view: 'generic',
    fields: [
      { kind: 'text', key: 'languages', labelKey: 'fields.ocrLanguages', default: 'eng+ara' },
      { kind: 'number', key: 'dpi', labelKey: 'fields.dpi', min: 150, max: 600, default: 300 },
      pagesField(),
      { kind: 'checkbox', key: 'skipText', labelKey: 'fields.skipTextPages', default: true },
    ],
    build: (c) => ({ tool: 'ocr-pdf', input: first(c), options: ocrOf(c.values), output: c.output }),
  },
  {
    id: 'image-to-text',
    category: 'ocr',
    icon: 'FileScan',
    accepts: 'images',
    multipleInputs: true,
    minInputs: 1,
    output: { kind: 'file', ext: 'txt', suffix: 'text' },
    priority: 'P1',
    requiredEngines: ['tesseract'],
    view: 'generic',
    formatField: 'format',
    fields: [
      {
        kind: 'select',
        key: 'format',
        labelKey: 'fields.saveAs',
        options: ['docx', 'pdf', 'xlsx', 'html', 'txt'].map((f) => ({
          value: f,
          labelKey: `fields.textFormats.${f}`,
        })),
        default: 'txt',
      },
      { kind: 'text', key: 'languages', labelKey: 'fields.ocrLanguages', default: 'eng+ara' },
    ],
    build: (c) => ({
      tool: 'image-to-text',
      format: str(c.values, 'format') as ImageTextFormat,
      images: c.inputs.map((i) => i.file.id),
      languages: str(c.values, 'languages'),
      output: c.output,
    }),
  },
  {
    id: 'scanned-pdf-to-text',
    category: 'ocr',
    icon: 'ScanLine',
    accepts: 'pdf',
    multipleInputs: false,
    minInputs: 1,
    output: { kind: 'file', ext: 'txt', suffix: 'ocr' },
    priority: 'P1',
    requiredEngines: ['tesseract'],
    view: 'generic',
    fields: [
      { kind: 'text', key: 'languages', labelKey: 'fields.ocrLanguages', default: 'eng+ara' },
      { kind: 'number', key: 'dpi', labelKey: 'fields.dpi', min: 150, max: 600, default: 300 },
      pagesField(),
    ],
    build: (c) => ({
      tool: 'scanned-pdf-to-text',
      input: first(c),
      options: { ...ocrOf(c.values), skipTextPages: false },
      output: c.output,
    }),
  },
]

function ocrOf(v: Values) {
  return {
    languages: str(v, 'languages'),
    dpi: num(v, 'dpi'),
    pages: str(v, 'pages'),
    skipTextPages: v.skipText === undefined ? true : bool(v, 'skipText'),
  }
}

export const PERMISSIONS = ['print', 'modify', 'extract', 'annotate', 'fillForms', 'assemble'] as const

function permissionsOf(v: Values): string[] {
  return PERMISSIONS.filter((p) => bool(v, `allow.${p}`))
}

function positionOf(v: Values) {
  const p = str(v, 'position')
  if (p === 'after') return { kind: 'after' as const, page: num(v, 'afterPage') }
  if (p === 'start') return { kind: 'start' as const }
  if (p === 'afterEach') return { kind: 'afterEach' as const }
  return { kind: 'end' as const }
}

export const CATEGORIES: ToolCategory[] = ['organize', 'convert', 'optimize', 'edit', 'security', 'ocr']

export function getTool(id: string): ToolDefinition | undefined {
  return TOOLS.find((t) => t.id === id)
}

export function defaultValues(tool: ToolDefinition): Values {
  const v: Values = {}
  for (const f of tool.fields) {
    if ('default' in f) v[f.key] = f.default
    if (f.kind === 'permissions')
      for (const p of PERMISSIONS) v[`allow.${p}`] = p === 'print' || p === 'fillForms'
    if (f.kind === 'password') v[f.key] = ''
  }
  return v
}

/** Default output name: "<input stem>-<suffix>.<ext>". */
/** File type of the result: fixed, or chosen by the user. */
export function outputExt(tool: ToolDefinition, values: Values): string {
  return tool.formatField ? str(values, tool.formatField) : tool.output.ext
}

export function outputName(tool: ToolDefinition, input?: FileRef): string {
  const stem = input ? input.displayName.replace(/\.[^.]+$/, '') : tool.id
  return tool.output.suffix ? `${stem}-${tool.output.suffix}` : stem
}

export const POPULAR = [
  'merge-pdf',
  'split-pdf',
  'compress-pdf',
  'organize-pdf',
  'images-to-pdf',
  'pdf-to-images',
  'protect-pdf',
  'edit-pdf',
]
