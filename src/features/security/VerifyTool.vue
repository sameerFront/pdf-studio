<script setup lang="ts">
import { computed, ref, watch } from 'vue'
import { useI18n } from 'vue-i18n'
import { toast } from 'vue-sonner'
import { ShieldCheck } from '@lucide/vue'
import Button from '@/components/ui/Button.vue'
import Badge from '@/components/ui/Badge.vue'
import Checkbox from '@/components/ui/Checkbox.vue'
import FileList from '@/components/common/FileList.vue'
import { useInputs } from '@/composables/useInputs'
import { useDropTarget } from '@/stores/drop'
import { api, toAppError } from '@/services/api'
import type { SignatureReport, VerifyReport } from '@/types/contracts'
import type { ToolDefinition } from '@/tools/registry'

const props = defineProps<{ tool: ToolDefinition; available: boolean }>()
const { t, te, locale } = useI18n()
const input = useInputs('pdf', false)
useDropTarget((f) => void input.add(f))
const report = ref<VerifyReport | null>(null)
const busy = ref(false)
const online = ref(false)
const item = computed(() => input.items.value[0])
const ready = computed(() => props.available && !!item.value && !item.value.errorKey && !busy.value)

type Tone = 'success' | 'warning' | 'danger' | 'neutral' | 'primary'
const overallTone: Record<SignatureReport['overall'], Tone> = {
  valid: 'success',
  intactUnverifiedIdentity: 'warning',
  invalid: 'danger',
  unsupported: 'neutral',
}
const integrityTone: Record<SignatureReport['integrity'], Tone> = {
  intact: 'success',
  modified: 'danger',
  badSignature: 'danger',
  malformed: 'danger',
  unsupported: 'neutral',
}
const chainTone: Record<SignatureReport['chain'], Tone> = {
  trusted: 'success',
  untrusted: 'warning',
  incomplete: 'warning',
  invalid: 'danger',
  notChecked: 'neutral',
}
const validityTone: Record<SignatureReport['validity'], Tone> = {
  valid: 'success',
  expired: 'warning',
  notYetValid: 'warning',
  notChecked: 'neutral',
}

const timestampTone: Record<SignatureReport['timestamp'], Tone> = {
  none: 'neutral',
  trusted: 'success',
  untrusted: 'warning',
  invalid: 'danger',
}
const revocationTone: Record<SignatureReport['revocation'], Tone> = {
  notChecked: 'neutral',
  good: 'success',
  revoked: 'danger',
  unavailable: 'warning',
}

function when(iso: string | null): string {
  if (!iso) return t('signatures.unknown')
  return new Intl.DateTimeFormat(locale.value === 'ar' ? 'ar' : 'en', {
    dateStyle: 'long',
    timeStyle: 'short',
  }).format(new Date(iso))
}

async function verify() {
  const it = item.value
  if (!it) return
  busy.value = true
  report.value = null
  try {
    report.value = await api.verifySignatures(it.file.id, it.password, online.value)
  } catch (e) {
    toast.error(t(toAppError(e).messageKey))
  } finally {
    busy.value = false
  }
}
watch(
  () => item.value?.file.id,
  () => (report.value = null),
)
</script>

<template>
  <div class="space-y-4">
    <FileList
      :items="input.items.value"
      :multiple="false"
      is-pdf
      :add-label="t('common.addFile')"
      @add="input.pick()"
      @remove="input.remove"
      @move="input.move"
      @reorder="input.reorder"
      @unlock="(it, pw) => input.unlock(it, pw)"
    />
    <div class="space-y-1">
      <Checkbox id="verify-online" v-model="online" :label="t('signatures.checkOnline')" />
      <p class="text-xs text-muted">{{ t('signatures.checkOnlineHint') }}</p>
    </div>
    <div class="flex items-center gap-3">
      <Button :disabled="!ready" data-testid="verify-run" @click="verify"
        ><ShieldCheck />{{ busy ? t('common.loading') : t('signatures.verify') }}</Button
      >
      <span v-if="report" class="text-sm" data-testid="verify-count">{{
        t('signatures.count', { n: report.signatures.length })
      }}</span>
    </div>
    <p class="text-xs text-muted">{{ t('signatures.limitations') }}</p>

    <p v-if="report && !report.signatures.length" class="rounded-lg border border-border p-4 text-sm">
      {{ t('signatures.none') }}
    </p>

    <article
      v-for="(s, i) in report?.signatures ?? []"
      :key="i"
      class="space-y-3 rounded-lg border border-border bg-surface p-4"
      data-testid="signature-card"
    >
      <header class="flex flex-wrap items-center gap-2">
        <h2 class="text-base font-semibold" dir="auto">
          {{ s.signerName ?? t('signatures.unknownSigner') }}
        </h2>
        <Badge :tone="overallTone[s.overall]" data-testid="signature-overall">{{
          t(`signatures.overall.${s.overall}`)
        }}</Badge>
        <span class="text-xs text-muted"
          >{{ t(`signatures.kind.${s.kind}`) }} · <span class="ltr-isolate">{{ s.fieldName }}</span></span
        >
      </header>
      <p class="text-sm">{{ t(`signatures.overallHelp.${s.overall}`) }}</p>

      <dl class="grid gap-x-6 gap-y-2 text-sm sm:grid-cols-[max-content_1fr]">
        <dt class="text-muted">{{ t('signatures.integrity') }}</dt>
        <dd class="flex flex-wrap items-center gap-2">
          <Badge :tone="integrityTone[s.integrity]">{{
            t(`signatures.integrityStatus.${s.integrity}`)
          }}</Badge>
          <span v-if="s.changesAfterSigning" class="text-xs text-warning">{{
            t('signatures.changesAfter')
          }}</span>
        </dd>
        <dt class="text-muted">{{ t('signatures.chain') }}</dt>
        <dd class="flex flex-wrap items-center gap-2">
          <Badge :tone="chainTone[s.chain]">{{ t(`signatures.chainStatus.${s.chain}`) }}</Badge>
          <span v-if="s.chainSubjects.length" class="text-xs text-muted" dir="auto">{{
            s.chainSubjects.join(' → ')
          }}</span>
        </dd>
        <dt class="text-muted">{{ t('signatures.validity') }}</dt>
        <dd class="flex flex-wrap items-center gap-2">
          <Badge :tone="validityTone[s.validity]">{{ t(`signatures.validityStatus.${s.validity}`) }}</Badge>
          <span v-if="s.signerCertExpiredNow" class="text-xs text-muted">{{
            t('signatures.expiredNow')
          }}</span>
        </dd>
        <dt class="text-muted">{{ t('signatures.time') }}</dt>
        <dd>
          {{ when(s.claimedSigningTime) }}
          <span class="text-xs text-muted">({{ t('signatures.claimed') }})</span>
        </dd>
        <dt class="text-muted">{{ t('signatures.timestamp') }}</dt>
        <dd class="flex flex-wrap items-center gap-2">
          <Badge :tone="timestampTone[s.timestamp]">{{
            t(`signatures.timestampStatus.${s.timestamp}`)
          }}</Badge>
          <span v-if="s.timestampTime" class="text-xs text-muted" dir="auto"
            >{{ when(s.timestampTime) }} · {{ s.timestampAuthority }}</span
          >
        </dd>
        <dt class="text-muted">{{ t('signatures.revocation') }}</dt>
        <dd>
          <Badge :tone="revocationTone[s.revocation]" data-testid="signature-revocation">{{
            t(`signatures.revocationStatus.${s.revocation}`)
          }}</Badge>
        </dd>
        <template v-if="s.reason">
          <dt class="text-muted">{{ t('fields.signReason') }}</dt>
          <dd dir="auto">{{ s.reason }}</dd>
        </template>
        <template v-if="s.location">
          <dt class="text-muted">{{ t('fields.signLocation') }}</dt>
          <dd dir="auto">{{ s.location }}</dd>
        </template>
        <template v-if="s.algorithm">
          <dt class="text-muted">{{ t('signatures.algorithm') }}</dt>
          <dd class="ltr-isolate">{{ s.algorithm }}</dd>
        </template>
        <template v-if="s.issuer">
          <dt class="text-muted">{{ t('signatures.issuer') }}</dt>
          <dd class="ltr-isolate break-all text-xs">{{ s.issuer }}</dd>
        </template>
      </dl>
      <ul v-if="s.problems.length" class="list-disc space-y-1 ps-5 text-sm text-warning">
        <li v-for="p in s.problems" :key="p">
          {{ te(`signatures.problem.${p}`) ? t(`signatures.problem.${p}`) : t('signatures.problem.other') }}
        </li>
      </ul>
    </article>
  </div>
</template>
