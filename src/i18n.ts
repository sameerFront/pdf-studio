import { createI18n } from 'vue-i18n'
import en from '@/locales/en.json'
import ar from '@/locales/ar.json'

export type Locale = 'en' | 'ar'

export const i18n = createI18n({
  legacy: false,
  locale: 'en',
  fallbackLocale: 'en',
  messages: { en, ar },
  missingWarn: false,
  fallbackWarn: false,
})

export function applyLocale(locale: Locale) {
  i18n.global.locale.value = locale
  const html = document.documentElement
  html.lang = locale
  html.dir = locale === 'ar' ? 'rtl' : 'ltr'
}
