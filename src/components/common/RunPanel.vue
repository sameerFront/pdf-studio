<script setup lang="ts">
import { useI18n } from 'vue-i18n'
import { FolderOutput, Play, TriangleAlert } from '@lucide/vue'
import Button from '@/components/ui/Button.vue'
import Card from '@/components/ui/Card.vue'
import type { FileRef } from '@/types/contracts'

defineProps<{
  output: FileRef | null
  folder?: boolean
  canRun: boolean
  available: boolean
  blockers: string[]
  warningKey?: string
  extraWarnings?: string[]
}>()
const emit = defineEmits<{ chooseOutput: []; run: [] }>()
const { t } = useI18n()
</script>

<template>
  <Card class="space-y-4 p-4">
    <slot />
    <p v-if="warningKey" class="flex gap-2 rounded-md bg-warning-soft p-2 text-xs text-warning">
      <TriangleAlert class="size-4 shrink-0" />{{ t(warningKey) }}
    </p>
    <p
      v-for="w in extraWarnings ?? []"
      :key="w"
      class="flex gap-2 rounded-md bg-warning-soft p-2 text-xs text-warning"
    >
      <TriangleAlert class="size-4 shrink-0" />{{ w }}
    </p>
    <div class="space-y-1 border-t border-border pt-4">
      <div class="text-sm font-medium">{{ folder ? t('common.outputFolder') : t('common.outputFile') }}</div>
      <Button
        variant="outline"
        class="w-full justify-start"
        :disabled="!available"
        data-testid="choose-output"
        @click="emit('chooseOutput')"
      >
        <FolderOutput />
        <span class="ltr-isolate truncate">{{
          output?.displayName ?? (folder ? t('common.chooseFolder') : t('common.chooseOutput'))
        }}</span>
      </Button>
    </div>
    <Button class="w-full" size="lg" :disabled="!canRun" data-testid="run" @click="emit('run')"
      ><Play />{{ t('common.run') }}</Button
    >
    <ul v-if="blockers.length" class="space-y-0.5 text-xs text-muted">
      <li v-for="b in blockers" :key="b">• {{ b }}</li>
    </ul>
  </Card>
</template>
