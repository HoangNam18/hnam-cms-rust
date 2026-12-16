import { createContext, useContext, useEffect, useState, type ReactNode } from 'react'

type Language = 'vi' | 'en'
const LanguageContext = createContext<{
  language: Language
  setLanguage: (language: Language) => void
}>({ language: 'vi', setLanguage: () => {} })

export function LanguageProvider({ children }: { children: ReactNode }) {
  const [language, setLanguage] = useState<Language>(() =>
    localStorage.getItem('language') === 'en' ? 'en' : 'vi',
  )
  useEffect(() => {
    document.documentElement.lang = language
    localStorage.setItem('language', language)
  }, [language])
  return (
    <LanguageContext.Provider value={{ language, setLanguage }}>
      {children}
    </LanguageContext.Provider>
  )
}

export function useLanguage() {
  const context = useContext(LanguageContext)
  const t = (vi: string, en: string) => (context.language === 'vi' ? vi : en)
  const date = (timestamp: number | null) =>
    timestamp
      ? new Date(timestamp * 1000).toLocaleString(t('vi-VN', 'en-GB'), {
          dateStyle: 'medium',
          timeStyle: 'short',
        })
      : '—'
  const states = {
    draft: () => t('Bản nháp', 'Draft'),
    modified: () => t('Có bản sửa', 'Pending edits'),
    published: () => t('Đã xuất bản', 'Published'),
  }
  return { ...context, t, date, states }
}
