<script setup lang="ts">
import { nextTick, onBeforeUnmount, onMounted, ref, watch } from 'vue'
import { useI18n } from 'vue-i18n'
import Sortable from 'sortablejs'
import { ArrowDown, ArrowUp, GripVertical, KeyRound, Lock, PenTool, Trash2, Upload } from '@lucide/vue'
import Button from '@/components/ui/Button.vue'
import Badge from '@/components/ui/Badge.vue'
import Input from '@/components/ui/Input.vue'
import PdfThumb from './PdfThumb.vue'
import PasswordDialog from './PasswordDialog.vue'
import type { InputItem } from '@/composables/useInputs'
import { formatBytes } from '@/lib/utils'

const props = defineProps<{
  items: InputItem[]
  multiple: boolean
  isPdf: boolean
  perInputPages?: boolean
  addLabel: string
}>()
const emit = defineEmits<{
  add: []
  remove: [key: string]
  move: [index: number, delta: number]
  reorder: [from: number, to: number]
  unlock: [item: InputItem, password: string]
}>()
const { t } = useI18n()
const listEl = ref<HTMLElement | null>(null)
let sortable: Sortable | null = null
const pwItem = ref<InputItem | null>(null)
const pwOpen = ref(false)
const pwError = ref<string | null>(null)

function setupSortable() {
  sortable?.destroy()
  sortable = null
  if (listEl.value && props.multiple) {
    sortable = Sortable.create(listEl.value, {
      handle: '[data-drag-handle]',
      animation: 120,
      onEnd: (e) => {
        if (e.oldIndex !== undefined && e.newIndex !== undefined && e.oldIndex !== e.newIndex) {
          // Let Vue own the DOM: revert Sortable's move, then reorder the model.
          const el = e.item
          const parent = e.from
          parent.removeChild(el)
          parent.insertBefore(el, parent.children[e.oldIndex] ?? null)
          emit('reorder', e.oldIndex, e.newIndex)
        }
      },
    })
  }
}
onMounted(setupSortable)
watch(
  () => props.items.length,
  () => nextTick(setupSortable),
)
onBeforeUnmount(() => sortable?.destroy())

function askPassword(item: InputItem) {
  pwItem.value = item
  pwError.value = null
  pwOpen.value = true
}
function submitPassword(pw: string) {
  if (pwItem.value) emit('unlock', pwItem.value, pw)
  pwOpen.value = false
}
watch(
  () => props.items.map((i) => i.errorKey),
  () => {
    const it = pwItem.value
    if (it && it.errorKey === 'errors.invalidPassword') {
      pwError.value = t('errors.invalidPassword')
      pwOpen.value = true
    }
  },
)
</script>

<template>
  <div class="space-y-2">
    <ul ref="listEl" class="space-y-2" :aria-label="t('common.addFiles')">
      <li
        v-for="(item, i) in items"
        :key="item.key"
        class="flex items-center gap-3 rounded-lg border border-border bg-surface p-2"
        :data-testid="'input-' + i"
      >
        <button
          v-if="multiple"
          type="button"
          data-drag-handle
          class="cursor-grab text-muted"
          aria-hidden="true"
          tabindex="-1"
        >
          <GripVertical class="size-4" />
        </button>
        <PdfThumb
          v-if="isPdf"
          :file-id="item.file.id"
          :password="item.password"
          :max-px="96"
          class="h-14 w-11 shrink-0 rounded border border-border"
        />
        <div class="min-w-0 flex-1">
          <div class="ltr-isolate truncate text-sm font-medium" :title="item.file.displayName">
            {{ item.file.displayName }}
          </div>
          <div class="flex flex-wrap items-center gap-1.5 text-xs text-muted">
            <span>{{ formatBytes(item.file.sizeBytes, t) }}</span>
            <span v-if="item.info?.pageCount">· {{ item.info.pageCount }} {{ t('common.pages') }}</span>
            <Badge v-if="item.info && item.info.encryption !== 'notEncrypted'" tone="warning"
              ><Lock class="size-3" />{{ t('common.encrypted') }}</Badge
            >
            <Badge v-if="item.info?.hasSignatures" tone="primary"
              ><PenTool class="size-3" />{{ t('common.signed') }}</Badge
            >
            <span v-if="item.loading">{{ t('common.loading') }}</span>
          </div>
          <p v-if="item.errorKey" class="mt-0.5 text-xs text-danger">{{ t(item.errorKey) }}</p>
          <p v-if="item.info?.hasSignatures" class="mt-0.5 text-xs text-warning">
            {{ t('warnings.signed') }}
          </p>
        </div>
        <div v-if="perInputPages" class="w-36">
          <Input
            v-model="item.pages"
            dir="ltr"
            class="ltr-isolate h-8"
            :placeholder="t('fields.pagesHint').split(' ')[0] + ' 1-3'"
            :aria-label="t('fields.pageRangeFor')"
          />
        </div>
        <Button
          v-if="item.errorKey === 'errors.passwordRequired' || item.errorKey === 'errors.invalidPassword'"
          size="sm"
          variant="outline"
          @click="askPassword(item)"
        >
          <KeyRound />{{ t('common.unlock') }}
        </Button>
        <div v-if="multiple" class="flex flex-col">
          <Button
            size="icon-sm"
            variant="ghost"
            :disabled="i === 0"
            :aria-label="t('common.moveUp')"
            @click="emit('move', i, -1)"
            ><ArrowUp
          /></Button>
          <Button
            size="icon-sm"
            variant="ghost"
            :disabled="i === items.length - 1"
            :aria-label="t('common.moveDown')"
            @click="emit('move', i, 1)"
            ><ArrowDown
          /></Button>
        </div>
        <Button
          size="icon-sm"
          variant="ghost"
          :aria-label="t('common.remove')"
          @click="emit('remove', item.key)"
          ><Trash2
        /></Button>
      </li>
    </ul>
    <button
      v-if="multiple || items.length === 0"
      type="button"
      class="flex w-full flex-col items-center justify-center gap-1 rounded-lg border-2 border-dashed border-border bg-surface px-4 py-6 text-sm text-muted hover:border-primary hover:text-primary"
      data-testid="add-files"
      @click="emit('add')"
    >
      <Upload class="size-5" />
      <span class="font-medium">{{ addLabel }}</span>
      <span class="text-xs">{{ t('common.dropHere') }}</span>
    </button>
    <PasswordDialog
      v-model:open="pwOpen"
      :file-name="pwItem?.file.displayName ?? ''"
      :error="pwError"
      @submit="submitPassword"
    />
  </div>
</template>
