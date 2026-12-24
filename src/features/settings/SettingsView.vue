<script setup lang="ts">
import { useI18n } from 'vue-i18n'
import { toast } from 'vue-sonner'
import Card from '@/components/ui/Card.vue'
import Select from '@/components/ui/Select.vue'
import Switch from '@/components/ui/Switch.vue'
import Button from '@/components/ui/Button.vue'
import Input from '@/components/ui/Input.vue'
import { api, toAppError } from '@/services/api'
import { useSettingsStore } from '@/stores/settings'
import { useUpdatesStore } from '@/stores/updates'
import type { Settings } from '@/types/contracts'

const { t } = useI18n()
const store = useSettingsStore()

async function set<K extends keyof Settings>(key: K, value: Settings[K]) {
  try {
    await store.update({ [key]: value } as Partial<Settings>)
  } catch (e) {
    toast.error(t(toAppError(e).messageKey))
  }
}
const updates = useUpdatesStore()
async function checkNow() {
  try {
    if (!(await updates.check())) toast.success(t('updates.upToDate'))
  } catch (e) {
    toast.error(t(toAppError(e).messageKey))
  }
}
async function clearRecent() {
  await api.clearRecentFiles()
  toast.success(t('settings.saved'))
}
async function clearCache() {
  await api.clearCache()
  toast.success(t('settings.cacheCleared'))
}
</script>

<template>
  <div class="mx-auto max-w-3xl space-y-5 p-6">
    <h1 class="text-xl font-semibold">{{ t('settings.title') }}</h1>
    <Card class="space-y-4 p-4">
      <h2 class="font-medium">{{ t('settings.appearance') }}</h2>
      <div class="grid gap-4 sm:grid-cols-2">
        <div class="space-y-1">
          <label for="set-lang" class="text-sm">{{ t('settings.language') }}</label>
          <Select
            id="set-lang"
            :model-value="store.settings.language"
            :options="[
              { value: 'en', label: 'English' },
              { value: 'ar', label: 'العربية' },
            ]"
            data-testid="language-select"
            @update:model-value="set('language', $event as 'en' | 'ar')"
          />
        </div>
        <div class="space-y-1">
          <label for="set-theme" class="text-sm">{{ t('settings.appearance') }}</label>
          <Select
            id="set-theme"
            :model-value="store.settings.theme"
            :options="[
              { value: 'system', label: t('settings.themeSystem') },
              { value: 'light', label: t('settings.themeLight') },
              { value: 'dark', label: t('settings.themeDark') },
              { value: 'pink', label: t('settings.themePink') },
              { value: 'blue', label: t('settings.themeBlue') },
            ]"
            data-testid="theme-select"
            @update:model-value="set('theme', $event as 'light' | 'dark' | 'system' | 'pink' | 'blue')"
          />
        </div>
      </div>
      <label class="flex items-center justify-between gap-3 text-sm">
        <span>{{ t('settings.reducedMotion') }}</span>
        <Switch
          :model-value="store.settings.reducedMotion"
          :label="t('settings.reducedMotion')"
          @update:model-value="set('reducedMotion', $event)"
        />
      </label>
    </Card>
    <Card class="space-y-4 p-4">
      <h2 class="font-medium">{{ t('settings.output') }}</h2>
      <div class="space-y-1">
        <div class="text-sm">{{ t('settings.defaultFolder') }}</div>
        <div class="flex items-center gap-2">
          <span class="ltr-isolate flex-1 truncate rounded-md bg-surface-2 px-2 py-1.5 text-sm">{{
            store.settings.defaultOutputFolder ?? t('common.notSet')
          }}</span>
          <Button size="sm" variant="outline" @click="store.chooseDefaultFolder(false)">{{
            t('common.change')
          }}</Button>
          <Button
            v-if="store.settings.defaultOutputFolder"
            size="sm"
            variant="ghost"
            @click="store.chooseDefaultFolder(true)"
            >{{ t('common.clear') }}</Button
          >
        </div>
      </div>
      <div class="space-y-1">
        <label for="set-coll" class="text-sm">{{ t('settings.collision') }}</label>
        <Select
          id="set-coll"
          :model-value="store.settings.collisionPolicy"
          :options="[
            { value: 'rename', label: t('settings.collisionRename') },
            { value: 'ask', label: t('settings.collisionAsk') },
          ]"
          @update:model-value="set('collisionPolicy', $event as 'rename' | 'ask')"
        />
      </div>
    </Card>
    <Card class="space-y-4 p-4">
      <h2 class="font-medium">{{ t('settings.privacy') }}</h2>
      <label class="flex items-center justify-between gap-3 text-sm">
        <span>{{ t('settings.history') }}</span>
        <Switch
          :model-value="store.settings.historyEnabled"
          :label="t('settings.history')"
          @update:model-value="set('historyEnabled', $event)"
        />
      </label>
      <label class="flex items-center justify-between gap-3 text-sm">
        <span>{{ t('settings.recent') }}</span>
        <Switch
          :model-value="store.settings.recentEnabled"
          :label="t('settings.recent')"
          @update:model-value="set('recentEnabled', $event)"
        />
      </label>
      <div class="flex flex-wrap gap-2">
        <Button size="sm" variant="outline" @click="clearRecent">{{ t('settings.clearRecent') }}</Button>
        <Button size="sm" variant="outline" @click="clearCache">{{ t('settings.clearCache') }}</Button>
      </div>
      <p class="text-xs text-muted">{{ t('settings.erasureNote') }}</p>
    </Card>
    <Card class="space-y-4 p-4">
      <h2 class="font-medium">{{ t('updates.title') }}</h2>
      <label class="flex items-center justify-between gap-3 text-sm">
        <span>{{ t('updates.auto') }}</span>
        <Switch
          :model-value="store.settings.updateCheck === 'on'"
          :label="t('updates.auto')"
          @update:model-value="set('updateCheck', $event ? 'on' : 'off')"
        />
      </label>
      <Button
        size="sm"
        variant="outline"
        data-testid="update-check"
        :disabled="updates.checking || updates.installing"
        @click="checkNow"
        >{{ updates.checking ? t('updates.checking') : t('updates.checkNow') }}</Button
      >
      <p class="text-xs text-muted">{{ t('updates.askText') }}</p>
    </Card>
    <Card class="space-y-4 p-4">
      <h2 class="font-medium">{{ t('settings.performance') }} · {{ t('settings.ocr') }}</h2>
      <div class="grid gap-4 sm:grid-cols-3">
        <div class="space-y-1">
          <label for="set-conc" class="text-sm">{{ t('settings.concurrency') }}</label>
          <Input
            id="set-conc"
            type="number"
            min="1"
            max="4"
            dir="ltr"
            :model-value="store.settings.concurrency"
            @change="set('concurrency', Number(($event.target as HTMLInputElement).value))"
          />
        </div>
        <div class="space-y-1">
          <label for="set-ocrl" class="text-sm">{{ t('settings.ocrLanguages') }}</label>
          <Input
            id="set-ocrl"
            dir="ltr"
            :model-value="store.settings.ocrLanguages"
            @change="set('ocrLanguages', ($event.target as HTMLInputElement).value)"
          />
        </div>
        <div class="space-y-1">
          <label for="set-ocrd" class="text-sm">{{ t('settings.ocrDpi') }}</label>
          <Input
            id="set-ocrd"
            type="number"
            min="150"
            max="600"
            dir="ltr"
            :model-value="store.settings.ocrDpi"
            @change="set('ocrDpi', Number(($event.target as HTMLInputElement).value))"
          />
        </div>
      </div>
    </Card>
  </div>
</template>
