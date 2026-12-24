import { computed, ref } from 'vue'
import { toast } from 'vue-sonner'
import { useI18n } from 'vue-i18n'
import { api, toAppError } from '@/services/api'
import { useJobsStore } from '@/stores/jobs'
import { outputName, type ToolDefinition } from '@/tools/registry'
import type { FileRef, JobRequest } from '@/types/contracts'

/** Output selection + job start/retry shared by every tool screen. */
export function useToolRun(tool: () => ToolDefinition | undefined) {
  const { t } = useI18n()
  const jobs = useJobsStore()
  const output = ref<FileRef | null>(null)
  const jobId = ref<string | null>(null)
  const lastRequest = ref<JobRequest | null>(null)
  const starting = ref(false)
  const job = computed(() => (jobId.value ? (jobs.jobs[jobId.value] ?? null) : null))
  const running = computed(
    () => !!job.value && !['completed', 'failed', 'cancelled'].includes(job.value.status),
  )

  async function chooseOutput(input?: FileRef, ext?: string) {
    const def = tool()
    if (!def) return
    try {
      const r =
        def.output.kind === 'folder'
          ? await api.selectOutputFolder()
          : await api.selectOutputFile(outputName(def, input), ext ?? def.output.ext)
      if (r) output.value = r
    } catch (e) {
      toast.error(t(toAppError(e).messageKey))
    }
  }

  async function run(request: JobRequest) {
    starting.value = true
    try {
      lastRequest.value = request
      jobId.value = await jobs.start(request)
    } catch (e) {
      toast.error(t(toAppError(e).messageKey))
    } finally {
      starting.value = false
    }
  }

  async function retry() {
    if (lastRequest.value) await run(lastRequest.value)
  }

  function reset() {
    jobId.value = null
  }

  return { output, job, jobId, running, starting, chooseOutput, run, retry, reset }
}
