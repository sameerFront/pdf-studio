import { defineStore } from 'pinia'
import { computed, ref } from 'vue'
import { api, toAppError } from '@/services/api'
import type { JobEvent, JobRequest } from '@/types/contracts'

/** Live job projections for this session. Events are applied by sequence number so late
 *  or duplicate events never move a job backwards. */
export const useJobsStore = defineStore('jobs', () => {
  const jobs = ref<Record<string, JobEvent>>({})
  const order = ref<string[]>([])
  const cancelRequested = ref<Record<string, boolean>>({})

  function apply(e: JobEvent) {
    const cur = jobs.value[e.jobId]
    if (cur && cur.sequence >= e.sequence) return
    jobs.value[e.jobId] = e
    if (!order.value.includes(e.jobId)) order.value.unshift(e.jobId)
  }

  async function start(request: JobRequest): Promise<string> {
    const id = await api.startJob(request, apply)
    // Recover from any events missed before the first message arrived.
    try {
      apply(await api.getJob(id))
    } catch (e) {
      console.warn(toAppError(e).code)
    }
    return id
  }

  async function cancel(id: string) {
    cancelRequested.value[id] = true
    await api.cancelJob(id)
  }

  const list = computed(() => order.value.map((id) => jobs.value[id]).filter((j): j is JobEvent => !!j))
  const active = computed(() =>
    list.value.filter((j) => !['completed', 'failed', 'cancelled'].includes(j.status)),
  )

  return { jobs, list, active, cancelRequested, apply, start, cancel }
})
