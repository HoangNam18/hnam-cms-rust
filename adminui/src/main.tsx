import { createRoot } from 'react-dom/client'
import App from './App'
import { LanguageProvider } from './i18n'
import './style.css'

createRoot(document.getElementById('app')!).render(
  <LanguageProvider>
    <App />
  </LanguageProvider>,
)
