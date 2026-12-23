<script setup lang="ts">
import { ref, watch } from 'vue'
import { useI18n } from 'vue-i18n'
import Dialog from '@/components/ui/Dialog.vue'
import Input from '@/components/ui/Input.vue'
import Button from '@/components/ui/Button.vue'

const open = defineModel<boolean>('open', { default: false })
const props = defineProps<{ fileName: string; error?: string | null }>()
const emit = defineEmits<{ submit: [password: string] }>()
const { t } = useI18n()
const value = ref('')
watch(open, (o) => {
  if (!o) value.value = '' // never keep passwords around
})
function submit() {
  emit('submit', value.value)
  value.value = ''
}
</script>

<template>
  <Dialog
    v-model:open="open"
    :title="t('viewer.passwordTitle')"
    :description="t('viewer.passwordPrompt', { name: props.fileName })"
    :close-label="t('common.close')"
  >
    <form class="space-y-3" @submit.prevent="submit">
      <Input
        v-model="value"
        type="password"
        autocomplete="off"
        :aria-label="t('common.password')"
        :invalid="!!props.error"
        autofocus
      />
      <p v-if="props.error" class="text-xs text-danger">{{ props.error }}</p>
      <div class="flex justify-end gap-2">
        <Button variant="outline" @click="open = false">{{ t('common.cancel') }}</Button>
        <Button type="submit" :disabled="!value">{{ t('common.unlock') }}</Button>
      </div>
    </form>
  </Dialog>
</template>
