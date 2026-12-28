import { useEffect, useLayoutEffect, useRef, useState } from 'react'
import {
  ArrowLeft,
  ArrowUpRight,
  Check,
  Clock3,
  Columns2,
  Eye,
  FileMinus2,
  Globe2,
  History as Versions,
  LogOut,
  Plus,
  RefreshCw,
  RotateCcw,
  Send,
  X,
} from 'lucide-react'
import type { User, Listing, History, Revision, State } from './content'
import { useLanguage } from './i18n'
import Writer, { type WriterHandle } from './Writer'
import RevisionNotes from './RevisionNotes'
import Comparison from './Comparison'
import SignIn from './SignIn'
import ArticleList from './ArticleList'

type PublicationSchedule = {
  id: number
  revision: number
  due_at: number
  status: string
  attempts: number
  last_error: string | null
}

function draftFor(history: History) {
  return history.revisions.find((revision) => revision.id === history.draft_revision_id)!
}
const articleURL = (slug: string) => '/articles/' + encodeURIComponent(slug)

export default function App() {
  const { language, setLanguage, t, date, states } = useLanguage()
  const [user, setUser] = useState<User>()
  const signedIn = useRef(false)
  const [busy, setBusy] = useState(false)
  const pending = useRef(false)
  const [ready, setReady] = useState(false)
  const [error, setError] = useState('')
  const [message, setMessage] = useState('')
  const [list, setList] = useState<Listing>({ items: [], total: 0 })
  const [query, setQuery] = useState('')
  const [searchTerm, setSearchTerm] = useState('')
  const [state, setState] = useState<State | ''>('')
  const [page, setPage] = useState(1)
  const [schedule, setSchedule] = useState<PublicationSchedule | null>(null)
  const [runAt, setRunAt] = useState('')
  const [copySlug, setCopySlug] = useState('')
  const [slug, setSlug] = useState('')
  const [title, setTitle] = useState('')
  const [metaDescription, setMetaDescription] = useState('')
  const [editing, setEditing] = useState(false)
  const [dirty, setDirty] = useState(false)
  const [conflict, setConflict] = useState(false)
  const [history, setHistory] = useState<History>()
  const writer = useRef<WriterHandle>(null)
  const titleInput = useRef<HTMLTextAreaElement>(null)
  const focusTitle = useRef(false)
  const alert = useRef<HTMLDivElement>(null)
  const previewButton = useRef<HTMLButtonElement>(null)
  const previewInvoker = useRef<HTMLElement | null>(null)
  const [returnFromPreview, setReturnFromPreview] = useState(false)
  const [editorKey, setEditorKey] = useState(0)
  const draft = history && draftFor(history)
  const [comparing, setComparing] = useState(false)
  const withdrawal = useRef<HTMLDialogElement>(null)
  const live = history?.revisions.find((item) => item.id === history.published_revision_id)
  const preview = useRef<HTMLDialogElement>(null)
  const [reviewed, setReviewed] = useState<{
    revision: Revision
    html: string
  }>()
  const selected = reviewed?.revision
  const html = reviewed?.html
  const canPublish = user?.role === 'publisher' || user?.role === 'administrator'
  const currentState = !history?.published_revision_id
    ? 'draft'
    : history.published_revision_id === draft?.id
      ? 'published'
      : 'modified'
  const discard = () =>
    !dirty || confirm(t('Bỏ các thay đổi chưa lưu?', 'Discard unsaved changes?'))

  useLayoutEffect(() => {
    if (!dirty) return
    const beforeUnload = (event: BeforeUnloadEvent) => {
      event.preventDefault()
      event.returnValue = true
    }
    window.addEventListener('beforeunload', beforeUnload)
    return () => window.removeEventListener('beforeunload', beforeUnload)
  }, [dirty])

  useEffect(() => {
    const pageShow = (event: PageTransitionEvent) => {
      if (event.persisted) location.reload()
    }
    window.addEventListener('pageshow', pageShow)
    return () => window.removeEventListener('pageshow', pageShow)
  }, [])

  useLayoutEffect(() => {
    if (reviewed && preview.current && !preview.current.open) preview.current.showModal()
  }, [reviewed])

  useLayoutEffect(() => {
    if (!busy && editing && focusTitle.current) {
      focusTitle.current = false
      titleInput.current?.focus()
    }
  }, [busy, editing])

  useLayoutEffect(() => {
    if (!busy && error && !reviewed) alert.current?.focus()
  }, [busy, error, reviewed])

  useLayoutEffect(() => {
    if (busy || reviewed || !returnFromPreview) return
    if (!error) {
      const target = previewInvoker.current
      if (target?.isConnected && !target.matches(':disabled')) target.focus()
      else previewButton.current?.focus()
    }
    previewInvoker.current = null
    setReturnFromPreview(false)
  }, [busy, error, reviewed, returnFromPreview])

  function startReview(revision?: Revision) {
    previewInvoker.current = document.activeElement instanceof HTMLElement
      ? document.activeElement : null
    return run(() => review(revision))
  }

  function clearPreview() {
    setReviewed(undefined)
    setRunAt('')
    setCopySlug('')
  }
  function closePreview() {
    preview.current?.close()
    clearPreview()
  }
  function clearArticle() {
    setComparing(false)
    withdrawal.current?.close()
    setHistory(undefined)
    setSchedule(null)
    setSlug('')
    setTitle('')
    setMetaDescription('')
    setDirty(false)
    setEditing(false)
    setConflict(false)
    closePreview()
  }
  function reset() {
    clearArticle()
    signedIn.current = false
    setUser(undefined)
    setList({ items: [], total: 0 })
    setQuery('')
    setSearchTerm('')
    setState('')
    setPage(1)
  }
  async function request<T>(path: string, method = 'GET', data?: unknown): Promise<T> {
    const res = await fetch('/api/v1' + path, {
      method,
      cache: 'no-store',
      headers: data ? { 'Content-Type': 'application/json' } : {},
      body: data ? JSON.stringify(data) : undefined,
    })
    if (!res.ok) {
      if (res.status === 401) {
        if (path === '/auth/login')
          throw Error(
            t('Tên đăng nhập hoặc mật khẩu không đúng.', 'Incorrect username or password.'),
          )
        const expired = signedIn.current
        reset()
        throw Error(
          expired
            ? t(
                'Phiên đã hết hạn. Vui lòng đăng nhập lại.',
                'Session expired. Please sign in again.',
              )
            : '',
        )
      }
      if (res.status === 409) {
        if (path.endsWith('/duplicate'))
          throw Error(t('Đường dẫn đã được dùng.', 'This slug is already taken.'))
        setConflict(!!history)
        closePreview()
        throw Error(
          history
            ? t(
                'Bài đã thay đổi. Sao chép phần sửa của bạn trước khi tải lại bản mới nhất.',
                'This article changed. Copy your edits before reloading the latest draft.',
              )
            : t('Đường dẫn này đã được dùng.', 'This slug is taken.'),
        )
      }
      if (res.status === 403)
        throw Error(t('Bạn không có quyền thực hiện thao tác này.', 'This action is not allowed.'))
      if (res.status === 429) throw Error(t('Thử lại sau một phút.', 'Try again in one minute.'))
      if (res.status === 400)
        throw Error(
          t(
            'Kiểm tra tiêu đề, nội dung và liên kết HTTP hoặc HTTPS.',
            'Check the title, body and HTTP or HTTPS links.',
          ),
        )
      throw Error(
        t('Không thể hoàn tất. Vui lòng thử lại.', 'Could not complete this action. Try again.'),
      )
    }
    if (res.status === 204) return undefined as T
    return res.headers.get('content-type')?.startsWith('text/html')
      ? ((await res.text()) as T)
      : res.json()
  }
  async function run(action: () => Promise<unknown>) {
    if (pending.current) return
    pending.current = true
    setBusy(true)
    setError('')
    setMessage('')
    try {
      await action()
    } catch (e) {
      setError(
        e instanceof TypeError
          ? t('Kiểm tra kết nối và thử lại.', 'Check the connection and retry.')
          : (e as Error).message,
      )
    } finally {
      pending.current = false
      setBusy(false)
      setReady(true)
    }
  }
  async function loadList(next = 1, filter = state, term = searchTerm): Promise<void> {
    const params = new URLSearchParams({
      q: term,
      state: filter,
      page: String(next),
    })
    const results = await request<Listing>('/articles?' + params)
    if (next > 1 && !results.items.length) return loadList(1, filter, term)
    setList(results)
    setPage(next)
    setState(filter)
    setQuery(term)
    setSearchTerm(term)
    clearArticle()
  }
  async function startSession(account: User) {
    signedIn.current = true
    setUser(account)
    await loadList()
  }
  useEffect(() => {
    void run(async () => startSession(await request<User>('/auth/me')))
  }, [])
  function login(username: string, password: string) {
    return run(async () => {
      await startSession(await request<User>('/auth/login', 'POST', { username, password }))
    })
  }
  function logout() {
    if (discard())
      run(async () => {
        await request('/auth/logout', 'POST')
        reset()
      })
  }
  function newArticle() {
    clearArticle()
    setError('')
    setMessage('')
    focusTitle.current = true
    setEditing(true)
  }
  function openArticle(key: string) {
    if (!discard()) return
    run(async () => {
      const data = await request<History>(articleURL(key))
      setSlug(key)
      if (!editing) focusTitle.current = true
      showDraft(data)
      await loadSchedule(key)
    })
  }
  function showDraft(data: History) {
    setHistory(data)
    setTitle(draftFor(data).title)
    setMetaDescription(draftFor(data).meta_description ?? '')
    setDirty(false)
    setConflict(false)
    setEditing(true)
    setEditorKey((key) => key + 1)
  }
  function change() {
    setDirty(true)
    setMessage('')
  }
  function suggestSlug() {
    if (history || slug) return slug
    const suggested = title
      .toLowerCase()
      .normalize('NFD')
      .replace(/\p{M}/gu, '')
      .replaceAll('đ', 'd')
      .replace(/[^a-z0-9]+/g, '-')
      .slice(0, 120)
      .replace(/^-|-$/g, '')
    setSlug(suggested)
    return suggested
  }
  async function save() {
    const key = suggestSlug()
    if ([...metaDescription.trim()].length > 160)
      throw Error(t('Mô tả SEO chỉ được tối đa 160 ký tự.', 'The SEO description can have at most 160 characters.'))
    const payload = { title, meta_description: metaDescription, ...writer.current!.read() }
    if (!key || !title.trim() || !payload.body.trim())
      throw Error(t('Nhập tiêu đề, đường dẫn và nội dung.', 'Enter a title, slug and body.'))
    if (!/^[a-z0-9]+(-[a-z0-9]+)*$/.test(key))
      throw Error(
        t(
          'Đường dẫn chỉ gồm chữ thường không dấu, số và dấu gạch ngang giữa các từ.',
          'Use lowercase ASCII letters, digits and single hyphens between words.',
        ),
      )
    const expected = (history?.lock_version ?? 0) + 1
    if (history)
      await request(articleURL(key) + '/draft', 'PUT', {
        ...payload,
        version: history.lock_version,
      })
    else await request('/articles', 'POST', { ...payload, slug: key })
    setSlug(key)
    setDirty(false)
    const data = await reloadSaved(key, expected, true)
    setMessage(t('Đã lưu nháp', 'Draft saved'))
    return { key, data }
  }
  async function reloadSaved(key: string, expected: number, draftWasSaved = false) {
    // Disable another save until the current version is known.
    if (draftWasSaved) setConflict(true)
    const data = await request<History>(articleURL(key))
    showDraft(data)
    await loadSchedule(key)
    if (data.lock_version !== expected) {
      setConflict(true)
      throw Error(
        t(
          'Có bản sửa mới hơn. Vui lòng kiểm tra lại.',
          'A newer draft was saved. Please review it.',
        ),
      )
    }
    return data
  }
  function duplicate() {
    if (!selected || dirty || !copySlug) return
    const revision = selected.id
    const target = copySlug
    run(async () => {
      await request(articleURL(slug) + '/duplicate', 'POST', { slug: target, revision })
      closePreview()
      const data = await request<History>(articleURL(target))
      setSlug(target)
      showDraft(data)
      await loadSchedule(target)
      setMessage(t('Đã tạo bản nháp mới', 'Draft copy created'))
    })
  }

  function restore() {
    if (!selected || !history || selected.id === draft?.id || dirty || conflict) return
    const version = history.lock_version
    run(async () => {
      // Copy the original blocks directly, including plain revisions without blocks.
      await request(articleURL(slug) + '/draft', 'PUT', {
        title: selected.title,
        body: selected.body,
        blocks: selected.blocks,
        meta_description: selected.meta_description ?? '',
        version,
      })
      closePreview()
      await reloadSaved(slug, version + 1)
      setMessage(t(`Đã tạo bản nháp từ #${selected.id}`, `Draft created from #${selected.id}`))
    })
  }
  async function review(revision?: Revision) {
    let key = slug
    let target = revision ?? draft
    if (!revision && (dirty || !history)) {
      const saved = await save()
      key = saved.key
      target = draftFor(saved.data)
    }
    if (!target) return
    const html = await request<string>(articleURL(key) + '/preview/' + target.id)
    setReviewed({ revision: target, html })
  }
  function toggleFeatured() {
    if (!history || !canPublish) return
    const featured = !history.featured
    run(async () => {
      await request(articleURL(slug) + '/featured', 'PUT', { featured })
      setHistory({ ...history, featured })
    })
  }

  function unpublish() {
    if (!canPublish || !live || !history || dirty || conflict) return
    const revision = live.id
    const version = history.lock_version
    withdrawal.current?.close()
    run(async () => {
      await request(articleURL(slug) + '/unpublish', 'POST', {
        revision,
        version,
      })
      await reloadSaved(slug, version + 1)
      setMessage(t('Đã ngừng xuất bản', 'Unpublished'))
    })
  }
  async function loadSchedule(key: string) {
    setSchedule(await request<PublicationSchedule | null>(articleURL(key) + '/schedule'))
  }

  function schedulePublication() {
    if (!canPublish || dirty || conflict || !history || !selected || selected.id !== draft?.id)
      return
    const when = new Date(runAt)
    if (!Number.isFinite(when.getTime()) || when.getTime() <= Date.now()) {
      setError(t('Chọn thời điểm trong tương lai.', 'Choose a future time.'))
      return
    }
    run(async () => {
      const scheduled = await request<PublicationSchedule>(articleURL(slug) + '/schedule', 'PUT', {
        revision: selected.id,
        version: history.lock_version,
        run_at: when.toISOString(),
      })
      setSchedule(scheduled)
      closePreview()
      setMessage(t('Đã lưu lịch xuất bản', 'Publication scheduled'))
    })
  }

  function cancelSchedule() {
    if (!canPublish || !schedule) return
    run(async () => {
      await request(articleURL(slug) + '/schedule/' + schedule.id, 'DELETE')
      await loadSchedule(slug)
      setMessage(t('Đã hủy lịch xuất bản', 'Publication schedule canceled'))
    })
  }

  const scheduleLabels: Record<string, string> = {
    pending: t('Đang chờ', 'Pending'),
    running: t('Đang xử lý', 'Running'),
    published: t('Đã xuất bản', 'Published'),
    canceled: t('Đã hủy', 'Canceled'),
    conflict: t('Bản nháp đã thay đổi. Hãy duyệt lại.', 'Draft changed. Review it again.'),
    forbidden: t('Quyền xuất bản đã bị thu hồi.', 'Publishing permission was revoked.'),
    failed: t('Xuất bản theo lịch thất bại.', 'Scheduled publication failed.'),
  }

  function publish() {
    if (!canPublish || dirty || conflict || !history || !selected || selected.id !== draft?.id)
      return
    const revision = selected.id
    const version = history.lock_version
    run(async () => {
      await request(articleURL(slug) + '/publish', 'POST', {
        revision,
        version,
      })
      setHistory({ ...history, published_revision_id: revision })
      await loadSchedule(slug)
      closePreview()
      setMessage(t('Đã xuất bản', 'Published'))
    })
  }

  return (
    <>
      <header className="top">
        <div className="brand">
          <svg viewBox="0 0 36 36" aria-hidden="true">
            <rect width="36" height="36" rx="10" fill="#095c4c" />
            <path d="M8 9l6-3v12l8-4V9l6-3v21l-6 3V19l-8 4v4l-6 3z" fill="white" />
          </svg>
          HNAM <span>CMS</span>
        </div>
        <span className="spacer" />
        <a className="public" href="/" target="_blank" rel="noreferrer">
          {t('Xem trang', 'View site')}
          <ArrowUpRight />
        </a>
        <button className="language" onClick={() => setLanguage(language === 'vi' ? 'en' : 'vi')}>
          <Globe2 />
          {language === 'vi' ? 'EN' : 'VI'}
        </button>
        {user ? (
          <>
            <div className="profile">
              <b>{user.username[0].toUpperCase()}</b>
              <div>
                {user.username}
                <small>{user.role}</small>
              </div>
            </div>
            <button aria-label={t('Đăng xuất', 'Sign out')} title={t('Đăng xuất', 'Sign out')} disabled={busy} onClick={logout}>
              <LogOut />
            </button>
          </>
        ) : null}
      </header>
      {!ready ? (
        <main className="loading" aria-busy="true">
          …
        </main>
      ) : !user ? (
        <SignIn busy={busy} error={error} onLogin={login} />
      ) : (
        <main className="workspace" aria-busy={busy}>
          {!editing ? (
            <div className="row heading">
              <h1>
                {t('Bài viết', 'Articles')} <small>{list.total}</small>
              </h1>
              <button className="primary" disabled={busy} onClick={newArticle}>
                <Plus />
                {t('Viết bài', 'New article')}
              </button>
            </div>
          ) : null}
          {error && !reviewed ? (
            <div ref={alert} role="alert" tabIndex={-1} className="row">
              {error}
              {conflict ? (
                <button className="normal" onClick={() => openArticle(slug)}>
                  <RefreshCw />
                  {t('Tải bản mới', 'Reload latest')}
                </button>
              ) : null}
            </div>
          ) : null}
          {!editing ? (
            <ArticleList
              list={list}
              busy={busy}
              page={page}
              state={state}
              searchTerm={searchTerm}
              query={query}
              setQuery={setQuery}
              loadList={(next, filter, term) => run(() => loadList(next, filter, term))}
              newArticle={newArticle}
              openArticle={openArticle}
            />
          ) : (
            <>
              <div className="row actions">
                <button disabled={busy} onClick={() => discard() && run(() => loadList(page))}>
                  <ArrowLeft />
                  {t('Bài viết', 'Articles')}
                </button>
                <span className="notice" role="status" aria-atomic="true">
                  {message && <><Check aria-hidden="true" />{message}</>}
                </span>
                {!message && dirty && <small>{t('Chưa lưu', 'Unsaved')}</small>}
                <span className="spacer" />
                <button
                  ref={previewButton}
                  className="normal"
                  disabled={busy || conflict}
                  onClick={() => startReview()}
                >
                  <Eye />
                  {dirty || !history
                    ? t('Lưu và xem trước', 'Save & preview')
                    : t('Xem trước', 'Preview')}
                </button>
                <button
                  className="primary"
                  disabled={busy || !dirty || conflict}
                  onClick={() => run(save)}
                >
                  {t('Lưu nháp', 'Save draft')}
                </button>
                {history && canPublish && currentState !== 'published' && !dirty ? (
                  <button
                    className="primary"
                    disabled={busy || conflict}
                    onClick={() => startReview()}
                  >
                    <Send />
                    {t('Xuất bản', 'Publish')}
                  </button>
                ) : null}
              </div>
              <div className="studio">
                <fieldset className="sheet paper" disabled={busy}>
                  <textarea
                    ref={titleInput}
                    value={title}
                    onChange={(event) => {
                      setTitle(event.currentTarget.value)
                      change()
                    }}
                    onBlur={suggestSlug}
                    className="title"
                    rows={1}
                    aria-label={t('Tiêu đề', 'Title')}
                    placeholder={t('Tiêu đề bài viết', 'Article title')}
                  />
                  <Writer
                    ref={writer}
                    key={editorKey}
                    revision={draft}
                    busy={busy}
                    onEdit={change}
                  />
                </fieldset>
                <aside>
                  <div className="sheet settings">
                    <h2>{t('Thông tin bài viết', 'Article details')}</h2>
                    <span className={'pill ' + currentState}>{states[currentState]()}</span>
                    <label>
                      {t('Mô tả SEO', 'SEO description')}{' '}
                      <textarea
                        rows={3}
                        value={metaDescription}
                        disabled={busy}
                        onChange={(event) => {
                          setMetaDescription(event.currentTarget.value)
                          change()
                        }}
                      />
                    </label>
                    {history ? (
                      <section aria-label={t('Lịch xuất bản', 'Publication schedule')}>
                        {schedule ? (
                          <p>
                            {scheduleLabels[schedule.status]} · #{schedule.revision} ·{' '}
                            {new Date(schedule.due_at * 1000).toLocaleString()}
                            {schedule.status === 'failed' && schedule.last_error ? (
                              <small> ({schedule.last_error})</small>
                            ) : null}
                          </p>
                        ) : null}
                        <button className="normal" disabled={busy} onClick={() => run(() => loadSchedule(slug))}>
                          {t('Làm mới lịch', 'Refresh schedule')}
                        </button>
                        {canPublish && schedule && ['pending', 'running'].includes(schedule.status) ? (
                          <button className="normal" disabled={busy} onClick={cancelSchedule}>
                            {t('Hủy lịch xuất bản', 'Cancel publication schedule')}
                          </button>
                        ) : null}
                      </section>
                    ) : null}

                    <label>
                      {t('Đường dẫn', 'Slug')}
                      <input
                        value={slug}
                        onChange={(event) => {
                          setSlug(event.currentTarget.value)
                          change()
                        }}
                        disabled={!!history || busy}
                        maxLength={120}
                        placeholder="bai-viet"
                      />
                    </label>
                    {!history ? (
                      <small>
                        {t(
                          'Chữ thường không dấu, số và dấu gạch ngang.',
                          'Lowercase letters, digits and hyphens.',
                        )}
                      </small>
                    ) : null}
                    {history?.published_revision_id ? (
                      <a href={articleURL(slug)} target="_blank" rel="noreferrer">
                        {t('Xem bản công khai', 'View live article')}
                        <ArrowUpRight />
                      </a>
                    ) : null}
                    {currentState === 'modified' ? (
                      <small>
                        {t(
                          'Bản công khai giữ nguyên đến khi xuất bản lại.',
                          'The public version stays unchanged until publication.',
                        )}
                      </small>
                    ) : null}
                    {canPublish && history ? (
                      <button type="button" className="normal" disabled={busy} onClick={toggleFeatured}>
                        {history.featured ? t('Bỏ ghim trên trang chủ', 'Unpin from homepage') : t('Ghim trên trang chủ', 'Pin to homepage')}
                      </button>
                    ) : null}
                    {canPublish && live ? (
                      <button
                        className="normal withdraw"
                        disabled={busy || dirty || conflict}
                        onClick={() => withdrawal.current?.showModal()}
                      >
                        <FileMinus2 />
                        {t('Ngừng xuất bản', 'Unpublish')}
                      </button>
                    ) : null}
                  </div>
                  {history ? (
                    <div className="sheet">
                      <h2>
                        <Versions />
                        {t('Lịch sử chỉnh sửa', 'Revision history')}
                      </h2>
                      {history.revisions.length > 1 ? (
                        <button
                          className="normal compare-button"
                          disabled={busy}
                          onClick={() => setComparing(true)}
                        >
                          <Columns2 />
                          {t('So sánh phiên bản', 'Compare revisions')}
                        </button>
                      ) : null}
                      <div className="versions">
                        {history.revisions.map((rev) => (
                          <button
                            key={rev.id}
                            disabled={busy}
                            onClick={() => startReview(rev)}
                          >
                            <Clock3 />
                            <span>
                              #{rev.id} · {rev.author ?? t('Không rõ', 'Unknown')}
                              <small>{date(rev.created_at)}</small>
                            </span>
                            <Eye />
                          </button>
                        ))}
                      </div>
                      <RevisionNotes
                        key={slug}
                        article={articleURL(slug)}
                        revisions={history.revisions}
                        busy={busy}
                        date={date}
                        request={request}
                        run={run}
                      />
                    </div>
                  ) : null}
                </aside>
              </div>
              {canPublish && live ? (
                <dialog
                  className="withdrawal"
                  ref={withdrawal}
                  aria-labelledby="withdraw-title"
                  aria-describedby="withdraw-detail"
                >
                  <h2 id="withdraw-title">{t('Ngừng xuất bản?', 'Unpublish article?')}</h2>
                  <strong>{live.title}</strong>
                  <small>
                    {t('Bản công khai', 'Live revision')} #{live.id} · {articleURL(slug)}
                  </small>
                  <p id="withdraw-detail">
                    {t(
                      'Bài sẽ biến mất khỏi danh sách và đường dẫn công khai. Bản nháp và lịch sử vẫn được giữ lại.',
                      'The article will disappear from the public list and URL. The draft and its history will remain.',
                    )}
                  </p>
                  <div className="row">
                    <button
                      className="normal"
                      autoFocus
                      onClick={() => withdrawal.current?.close()}
                    >
                      {t('Hủy', 'Cancel')}
                    </button>
                    <button className="primary" disabled={busy} onClick={unpublish}>
                      {t('Xác nhận ngừng xuất bản', 'Confirm unpublishing')}
                    </button>
                  </div>
                </dialog>
              ) : null}
              {comparing && history ? (
                <Comparison history={history} onClose={() => setComparing(false)} />
              ) : null}
              <dialog
                ref={preview}
                className="preview"
                aria-labelledby="preview-title"
                onClose={() => {
                  clearPreview()
                  setReturnFromPreview(true)
                }}
              >
                <div className="row">
                  <h2 id="preview-title">
                    {t('Xem trước', 'Preview')} #{selected?.id}
                  </h2>
                  <span className="spacer" />
                  {history &&
                  canPublish &&
                  !dirty &&
                  !conflict &&
                  selected?.id === draft?.id &&
                  currentState !== 'published' ? (
                    <button className="primary" disabled={busy} onClick={publish}>
                      <Send />
                      {t('Xác nhận xuất bản', 'Confirm publication')}
                    </button>
                  ) : null}
                  <button aria-label={t('Đóng', 'Close')} title={t('Đóng', 'Close')} onClick={() => preview.current?.close()}>
                    <X />
                  </button>
                </div>
                {history && canPublish && !dirty && !conflict && selected?.id === draft?.id &&
                currentState !== 'published' ? (
                  <form onSubmit={(event) => { event.preventDefault(); schedulePublication() }}>
                    <label>
                      {t('Thời điểm xuất bản', 'Publication time')} ·{' '}
                      {Intl.DateTimeFormat().resolvedOptions().timeZone}
                      <input type="datetime-local" required value={runAt}
                        onChange={(event) => setRunAt(event.currentTarget.value)} />
                    </label>
                    <button type="submit" className="normal" disabled={busy}>
                      {t('Lên lịch xuất bản', 'Schedule publication')}
                    </button>
                  </form>
                ) : null}
                {error ? <p role="alert">{error}</p> : null}
                {html ? (
                  <iframe sandbox="" aria-label={t('Bản xem trước', 'Draft preview')} title={t('Bản xem trước', 'Draft preview')} srcDoc={html} />
                ) : null}
                {selected && !dirty ? (
                  <form className="row" onSubmit={(event) => { event.preventDefault(); duplicate() }}>
                    <label>
                      {t('Đường dẫn bản sao', 'Copy slug')}{' '}
                      <input required maxLength={120} pattern="[a-z0-9]+(-[a-z0-9]+)*"
                        value={copySlug} onChange={(event) => setCopySlug(event.currentTarget.value)} />
                    </label>
                    <button type="submit" className="normal" disabled={busy || !copySlug}>
                      {t('Nhân bản thành nháp', 'Duplicate as draft')}
                    </button>
                  </form>
                ) : null}
                {selected && draft && selected.id !== draft.id ? (
                  <div className="restore row">
                    {dirty || conflict ? (
                      <small>
                        {conflict
                          ? t(
                              'Tải bản mới nhất trước khi khôi phục.',
                              'Reload the latest draft before restoring.',
                            )
                          : t(
                              'Lưu thay đổi trước khi khôi phục.',
                              'Save your changes before restoring.',
                            )}
                      </small>
                    ) : (
                      <small>
                        {t(
                          'Tạo bản nháp mới. Lịch sử và bài công khai vẫn được giữ nguyên.',
                          'Create a new draft. Earlier revisions and the live article stay unchanged.',
                        )}
                      </small>
                    )}
                    <button
                      className="primary"
                      disabled={busy || dirty || conflict}
                      onClick={restore}
                    >
                      <RotateCcw />
                      {t('Khôi phục thành nháp', 'Restore as draft')}
                    </button>
                  </div>
                ) : null}
              </dialog>
            </>
          )}
        </main>
      )}
    </>
  )
}
