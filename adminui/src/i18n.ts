import { ref, watchEffect } from 'vue'

export const language = ref(localStorage.getItem('language') === 'en' ? 'en' : 'vi')
watchEffect(() => {
  document.documentElement.lang = language.value
  localStorage.setItem('language', language.value)
})
export const t = (vi: string, en: string) => (language.value === 'vi' ? vi : en)
export function date(timestamp: number | null) {
  return timestamp
    ? new Date(timestamp * 1000).toLocaleString(t('vi-VN', 'en-GB'), {
        dateStyle: 'medium',
        timeStyle: 'short',
      })
    : '—'
}
export const states = {
  draft: () => t('Bản nháp', 'Draft'),
  modified: () => t('Có bản sửa', 'Pending edits'),
  published: () => t('Đã xuất bản', 'Published'),
}
