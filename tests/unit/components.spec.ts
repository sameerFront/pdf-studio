import { describe, expect, it, vi, beforeEach } from 'vitest'
import { mount, flushPromises } from '@vue/test-utils'
import { createPinia, setActivePinia } from 'pinia'
import { createRouter, createMemoryHistory } from 'vue-router'
import { i18n, applyLocale } from '@/i18n'
import PageRangeInput from '@/components/common/PageRangeInput.vue'
import OptionsForm from '@/features/tools/OptionsForm.vue'
import ToolView from '@/features/tools/ToolView.vue'
import JobProgress from '@/components/common/JobProgress.vue'
import { getTool, defaultValues } from '@/tools/registry'
import { useJobsStore } from '@/stores/jobs'
import { useToolsStore } from '@/stores/tools'
import type { JobEvent } from '@/types/contracts'

// UI tests run in jsdom WITHOUT the native backend (mocked IPC is explicitly not proof
// of native integration; see docs/TEST_REPORT.md).
vi.mock('@tauri-apps/api/core', () => ({
  invoke: vi.fn(async () => null),
  Channel: class {
    onmessage = () => {}
  },
}))
vi.mock('@tauri-apps/api/event', () => ({ listen: vi.fn(async () => () => {}) }))

beforeEach(() => {
  setActivePinia(createPinia())
  applyLocale('en')
})

const plugins = () => [i18n]

describe('PageRangeInput', () => {
  it('shows validation errors', async () => {
    const w = mount(PageRangeInput, {
      props: { id: 'p', label: 'Pages', modelValue: '1-3', required: true },
      global: { plugins: plugins() },
    })
    expect(w.text()).not.toContain('Use page numbers')
    await w.setProps({ modelValue: '1,,x' })
    expect(w.text()).toContain('Use page numbers')
    await w.setProps({ modelValue: '' })
    expect(w.text()).toContain('required')
  })
})

describe('OptionsForm', () => {
  it('validates password confirmation and length', async () => {
    const tool = getTool('protect-pdf')!
    const values = { ...defaultValues(tool), userPassword: 'abc' }
    const w = mount(OptionsForm, {
      props: { fields: tool.fields, toolId: tool.id, values, extra: {} },
      global: { plugins: plugins() },
    })
    const vm = w.vm as unknown as { errors: Record<string, string> }
    expect(vm.errors.userPassword).toBeTruthy()
    await w.setProps({ values: { ...values, userPassword: 'abcd', 'userPassword.confirm': 'abce' } })
    expect(vm.errors['userPassword.confirm']).toBeTruthy()
    await w.setProps({ values: { ...values, userPassword: 'abcd', 'userPassword.confirm': 'abcd' } })
    expect(Object.keys(vm.errors)).toEqual([])
  })
  it('shows conditional fields only when relevant', async () => {
    const tool = getTool('split-pdf')!
    const w = mount(OptionsForm, {
      props: {
        fields: tool.fields,
        toolId: tool.id,
        values: { ...defaultValues(tool), mode: 'everyPage' },
        extra: {},
      },
      global: { plugins: plugins() },
    })
    expect(w.find('#split-pdf-size').exists()).toBe(false)
    await w.setProps({ values: { ...defaultValues(tool), mode: 'interval' } })
    expect(w.find('#split-pdf-size').exists()).toBe(true)
  })
})

describe('ToolView availability', () => {
  it('disables a tool and explains why when the backend reports it unavailable', async () => {
    const router = createRouter({
      history: createMemoryHistory(),
      routes: [
        { path: '/tools/:id', component: ToolView },
        { path: '/:p(.*)*', component: { template: '<div/>' } },
      ],
    })
    router.push('/tools/ocr-pdf')
    await router.isReady()
    const tools = useToolsStore()
    tools.availability = {
      'ocr-pdf': {
        id: 'ocr-pdf',
        available: false,
        reasonKey: 'availability.tesseractMissing',
      },
    }
    tools.loaded = true
    const w = mount(ToolView, { global: { plugins: [...plugins(), router] } })
    await flushPromises()
    expect(w.find('[data-testid="unavailable"]').text()).toContain('Tesseract')
    expect(w.find('[data-testid="run"]').attributes('disabled')).toBeDefined()
  })
  it('renders in Arabic with RTL direction', async () => {
    applyLocale('ar')
    expect(document.documentElement.dir).toBe('rtl')
    const router = createRouter({
      history: createMemoryHistory(),
      routes: [{ path: '/tools/:id', component: ToolView }],
    })
    router.push('/tools/merge-pdf')
    await router.isReady()
    const w = mount(ToolView, { global: { plugins: [...plugins(), router] } })
    await flushPromises()
    expect(w.text()).toContain('دمج PDF')
    const run = w.find('[data-testid="run"]')
    expect(run.attributes('disabled')).toBeDefined()
  })
})

describe('jobs store', () => {
  it('applies events by sequence and never moves backwards', () => {
    const s = useJobsStore()
    const base: JobEvent = {
      jobId: 'j',
      tool: 'merge-pdf',
      sequence: 3,
      status: 'running',
      progress: 0.5,
      messageKey: 'jobs.running',
      completedUnits: 1,
      totalUnits: 2,
      outputs: [],
      warnings: [],
      error: null,
      report: null,
      retryable: false,
    }
    s.apply(base)
    s.apply({ ...base, sequence: 2, status: 'queued' })
    expect(s.jobs.j!.status).toBe('running')
    s.apply({ ...base, sequence: 5, status: 'completed', progress: 1 })
    expect(s.jobs.j!.status).toBe('completed')
    expect(s.active.length).toBe(0)
  })
})

describe('JobProgress', () => {
  it('renders failure details and partial outputs', () => {
    const job: JobEvent = {
      jobId: 'j',
      tool: 'split-pdf',
      sequence: 9,
      status: 'failed',
      progress: null,
      messageKey: 'errors.diskFull',
      completedUnits: null,
      totalUnits: null,
      outputs: [{ index: 0, name: 'a-1.pdf', sizeBytes: 10, folderHint: 'x' }],
      warnings: [],
      error: {
        code: 'DISK_FULL',
        messageKey: 'errors.diskFull',
        retryable: true,
        detail: '1 of 3 files were saved before the error',
      },
      report: null,
      retryable: true,
    }
    const w = mount(JobProgress, {
      props: { job },
      global: {
        plugins: [
          ...plugins(),
          createRouter({
            history: createMemoryHistory(),
            routes: [{ path: '/', component: { template: '<div/>' } }],
          }),
        ],
      },
    })
    expect(w.text()).toContain('There is not enough disk space.')
    expect(w.text()).toContain('a-1.pdf')
    expect(w.text()).toContain('These files were saved before the error')
    expect(w.find('[data-testid="open-result"]').exists()).toBe(false)
  })
})
