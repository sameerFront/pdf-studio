<script setup lang="ts">
import { computed } from 'vue'
import { useI18n } from 'vue-i18n'
import { Star } from '@lucide/vue'
import ToolIcon from './ToolIcon.vue'
import type { ToolDefinition } from '@/tools/registry'
import { useToolsStore } from '@/stores/tools'

const props = defineProps<{ tool: ToolDefinition }>()
const { t } = useI18n()
const tools = useToolsStore()
const available = computed(() => tools.isAvailable(props.tool.id))
const reason = computed(() => tools.reasonKey(props.tool.id))
const fav = computed(() => tools.favorites.includes(props.tool.id))
</script>

<template>
  <div
    class="group relative flex gap-3 rounded-lg border border-border bg-surface p-3 transition-colors hover:border-primary/50"
    :class="!available && 'opacity-70'"
    :data-tool="tool.id"
  >
    <div class="flex size-9 shrink-0 items-center justify-center rounded-md bg-primary-soft text-primary">
      <ToolIcon :name="tool.icon" />
    </div>
    <div class="min-w-0 flex-1">
      <RouterLink
        :to="`/tools/${tool.id}`"
        class="text-sm font-medium after:absolute after:inset-0 focus-visible:outline-none"
      >
        {{ t(`tools.${tool.id}.name`) }}
      </RouterLink>
      <p class="mt-0.5 line-clamp-2 text-xs text-muted">{{ t(`tools.${tool.id}.description`) }}</p>
      <p v-if="!available && reason" class="mt-1 text-xs text-warning">{{ t(reason) }}</p>
    </div>
    <button
      type="button"
      class="relative z-10 self-start rounded p-1 text-muted hover:text-warning"
      :aria-label="fav ? t('common.unfavorite') : t('common.favorite')"
      :aria-pressed="fav"
      @click.stop="tools.toggleFavorite(tool.id)"
    >
      <Star class="size-4" :class="fav && 'fill-current text-warning'" />
    </button>
  </div>
</template>
