<script setup lang="ts">
import { useI18n } from 'vue-i18n'
import JobProgress from '@/components/common/JobProgress.vue'
import { useJobsStore } from '@/stores/jobs'

const { t } = useI18n()
const jobs = useJobsStore()
</script>

<template>
  <div class="mx-auto max-w-3xl space-y-4 p-6">
    <h1 class="text-xl font-semibold">{{ t('nav.jobs') }}</h1>
    <p v-if="!jobs.list.length" class="text-sm text-muted">{{ t('jobs.noJobs') }}</p>
    <div v-for="j in jobs.list" :key="j.jobId" class="space-y-1">
      <div class="text-sm font-medium">{{ t(`tools.${j.tool}.name`) }}</div>
      <JobProgress :job="j" />
    </div>
  </div>
</template>
