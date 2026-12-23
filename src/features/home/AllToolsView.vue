<script setup lang="ts">
import { computed, ref, watch } from 'vue'
import { useI18n } from 'vue-i18n'
import { useRoute, useRouter } from 'vue-router'
import { Search } from '@lucide/vue'
import Input from '@/components/ui/Input.vue'
import Checkbox from '@/components/ui/Checkbox.vue'
import ToolCard from '@/components/common/ToolCard.vue'
import { CATEGORIES, TOOLS, type ToolCategory } from '@/tools/registry'
import { searchTools } from '@/tools/search'
import { useToolsStore } from '@/stores/tools'

const { t } = useI18n()
const route = useRoute()
const router = useRouter()
const tools = useToolsStore()
const q = ref('')
const category = ref<ToolCategory | 'all'>((route.query.category as ToolCategory) ?? 'all')
const onlyAvailable = ref(false)
watch(category, (c) => router.replace({ query: c === 'all' ? {} : { category: c } }))

const list = computed(() => {
  let l = q.value.trim() ? searchTools(q.value, t) : TOOLS
  if (category.value !== 'all') l = l.filter((x) => x.category === category.value)
  if (onlyAvailable.value) l = l.filter((x) => tools.isAvailable(x.id))
  return l
})
const grouped = computed(() =>
  CATEGORIES.map((c) => ({ c, tools: list.value.filter((x) => x.category === c) })).filter(
    (g) => g.tools.length,
  ),
)
</script>

<template>
  <div class="mx-auto max-w-6xl space-y-5 p-6">
    <h1 class="text-xl font-semibold">{{ t('nav.allTools') }}</h1>
    <div class="flex flex-wrap items-center gap-3">
      <div class="relative w-72">
        <Search class="pointer-events-none absolute start-3 top-2.5 size-4 text-muted" />
        <Input
          v-model="q"
          class="ps-9"
          :placeholder="t('home.searchPlaceholder')"
          :aria-label="t('home.searchPlaceholder')"
        />
      </div>
      <div class="flex flex-wrap gap-1" role="radiogroup" :aria-label="t('nav.allTools')">
        <button
          v-for="c in ['all', ...CATEGORIES]"
          :key="c"
          type="button"
          role="radio"
          :aria-checked="category === c"
          class="rounded-full border px-3 py-1 text-sm"
          :class="
            category === c
              ? 'border-primary bg-primary-soft text-primary'
              : 'border-border bg-surface hover:border-primary'
          "
          @click="category = c as ToolCategory | 'all'"
        >
          {{ c === 'all' ? t('nav.allTools') : t(`categories.${c}`) }}
        </button>
      </div>
      <Checkbox v-model="onlyAvailable" :label="t('availability.available')" />
    </div>
    <section v-for="g in grouped" :key="g.c" class="space-y-2">
      <h2 class="text-sm font-semibold uppercase tracking-wide text-muted">{{ t(`categories.${g.c}`) }}</h2>
      <div class="grid gap-3 sm:grid-cols-2 xl:grid-cols-3">
        <ToolCard v-for="tool in g.tools" :key="tool.id" :tool="tool" />
      </div>
    </section>
  </div>
</template>
