<script setup lang="ts">
import { computed, defineAsyncComponent } from 'vue'
import { useI18n } from 'vue-i18n'
import { useRoute } from 'vue-router'
import { ArrowLeft, ArrowRight, Star, CircleAlert } from '@lucide/vue'
import Button from '@/components/ui/Button.vue'
import ToolIcon from '@/components/common/ToolIcon.vue'
import Badge from '@/components/ui/Badge.vue'
import GenericTool from './GenericTool.vue'
import { getTool } from '@/tools/registry'
import { useToolsStore } from '@/stores/tools'

const route = useRoute()
const { t, locale } = useI18n()
const tools = useToolsStore()
const tool = computed(() => getTool(String(route.params.id)))
const available = computed(() => !!tool.value && tools.isAvailable(tool.value.id))
const reason = computed(() => (tool.value ? tools.reasonKey(tool.value.id) : null))
const fav = computed(() => !!tool.value && tools.favorites.includes(tool.value.id))

const views = {
  organizer: defineAsyncComponent(() => import('@/features/organize/OrganizerTool.vue')),
  editor: defineAsyncComponent(() => import('@/features/edit/EditorTool.vue')),
  sign: defineAsyncComponent(() => import('@/features/edit/SignTool.vue')),
  redact: defineAsyncComponent(() => import('@/features/edit/RedactTool.vue')),
  crop: defineAsyncComponent(() => import('@/features/edit/CropTool.vue')),
  form: defineAsyncComponent(() => import('@/features/edit/FormTool.vue')),
  compare: defineAsyncComponent(() => import('@/features/compare/CompareTool.vue')),
  verify: defineAsyncComponent(() => import('@/features/security/VerifyTool.vue')),
  remove: defineAsyncComponent(() => import('@/features/organize/RemovePagesTool.vue')),
  textedit: defineAsyncComponent(() => import('@/features/edit/EditTextTool.vue')),
}
const special = computed(() =>
  tool.value && tool.value.view !== 'generic' && tool.value.view !== 'viewer' ? views[tool.value.view] : null,
)
</script>

<template>
  <div v-if="tool" class="mx-auto max-w-6xl space-y-5 p-6">
    <header class="flex items-start gap-3">
      <RouterLink
        to="/tools"
        class="mt-1 rounded p-1 text-muted hover:bg-surface-2"
        :aria-label="t('nav.back')"
      >
        <ArrowRight v-if="locale === 'ar'" class="size-5" /><ArrowLeft v-else class="size-5" />
      </RouterLink>
      <div class="flex size-10 items-center justify-center rounded-md bg-primary-soft text-primary">
        <ToolIcon :name="tool.icon" />
      </div>
      <div class="flex-1">
        <h1 class="flex items-center gap-2 text-xl font-semibold">
          {{ t(`tools.${tool.id}.name`) }}
          <Badge v-if="tool.priority === 'P2'" tone="neutral">P2</Badge>
        </h1>
        <p class="text-sm text-muted">{{ t(`tools.${tool.id}.description`) }}</p>
      </div>
      <Button
        variant="ghost"
        size="icon"
        :aria-label="fav ? t('common.unfavorite') : t('common.favorite')"
        :aria-pressed="fav"
        @click="tools.toggleFavorite(tool.id)"
      >
        <Star :class="fav && 'fill-current text-warning'" />
      </Button>
    </header>
    <div
      v-if="!available"
      class="flex items-start gap-2 rounded-lg border border-warning/40 bg-warning-soft p-3 text-sm text-warning"
      role="status"
      data-testid="unavailable"
    >
      <CircleAlert class="mt-0.5 size-4 shrink-0" />
      <div>
        <div class="font-medium">{{ t('availability.unavailable') }}</div>
        <div v-if="reason">{{ t(reason) }}</div>
        <RouterLink v-if="tool.requiredEngines.length" to="/engines" class="underline">{{
          t('nav.engines')
        }}</RouterLink>
      </div>
    </div>
    <template v-if="available || tool.priority !== 'P2'">
      <component :is="special" v-if="special" :key="tool.id" :tool="tool" :available="available" />
      <GenericTool v-else :key="tool.id" :tool="tool" :available="available" />
    </template>
  </div>
  <div v-else class="p-6 text-muted">404</div>
</template>
