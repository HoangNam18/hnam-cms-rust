import { useState } from 'react'
import { ArrowRight, Eye, EyeOff, KeyRound, UserRound } from 'lucide-react'
import { useLanguage } from './i18n'
import Landscape from './Landscape'

export default function SignIn({
  busy,
  error,
  onLogin,
}: {
  busy: boolean
  error: string
  onLogin: (username: string, password: string) => Promise<void>
}) {
  const { t } = useLanguage()
  const [username, setUsername] = useState('')
  const [password, setPassword] = useState('')
  const [visible, setVisible] = useState(false)
  return (
    <main className="login">
      <div className="scene">
        <Landscape />
      </div>
      <form
        className="signin"
        onSubmit={async (event) => {
          event.preventDefault()
          try {
            await onLogin(username.trim(), password)
          } finally {
            setPassword('')
            setVisible(false)
          }
        }}
      >
        <div className="kicker">{t('Khu vực biên tập', 'Editorial workspace')}</div>
        <h1>{t('Đăng nhập', 'Sign in')}</h1>
        <label>
          {t('Tên đăng nhập', 'Username')}
          <span className="field">
            <UserRound />
            <input
              required
              autoComplete="username"
              name="username"
              value={username}
              onChange={(event) => setUsername(event.currentTarget.value)}
              placeholder={t('Nhập tên đăng nhập', 'Enter username')}
            />
          </span>
        </label>
        <label>
          {t('Mật khẩu', 'Password')}
          <span className="field">
            <KeyRound />
            <input
              required
              autoComplete="current-password"
              name="password"
              value={password}
              onChange={(event) => setPassword(event.currentTarget.value)}
              type={visible ? 'text' : 'password'}
              placeholder={t('Nhập mật khẩu', 'Enter password')}
            />
            <button
              type="button"
              title={
                visible ? t('Ẩn mật khẩu', 'Hide password') : t('Hiện mật khẩu', 'Show password')
              }
              onClick={() => setVisible(!visible)}
            >
              {visible ? <EyeOff /> : <Eye />}
            </button>
          </span>
        </label>
        {error ? <p role="alert">{error}</p> : null}
        <button className="primary" disabled={busy}>
          {t('Đăng nhập', 'Sign in')}
          <ArrowRight />
        </button>
      </form>
    </main>
  )
}
