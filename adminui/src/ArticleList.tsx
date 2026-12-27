import { ArrowRight, ChevronLeft, ChevronRight, FileText, Search } from 'lucide-react'
import type { Listing, State } from './content'
import { useLanguage } from './i18n'

const filters = ['', 'draft', 'modified', 'published'] as const

export default function ArticleList({
  list,
  busy,
  page,
  state,
  searchTerm,
  query,
  setQuery,
  loadList,
  newArticle,
  openArticle,
}: {
  list: Listing
  busy: boolean
  page: number
  state: State | ''
  searchTerm: string
  query: string
  setQuery: (query: string) => void
  loadList: (page: number, state?: State | '', term?: string) => void
  newArticle: () => void
  openArticle: (slug: string) => void
}) {
  const { t, date, states } = useLanguage()
  return (
    <>
      <div className="row filters">
        <nav>
          {filters.map((s) => (
            <button
              key={s}
              aria-pressed={s === state}
              disabled={busy}
              onClick={() => loadList(1, s, query)}
            >
              {s ? states[s]() : t('Tất cả', 'All')}
            </button>
          ))}
        </nav>
        <form
          className="field"
          onSubmit={(event) => {
            event.preventDefault()
            loadList(1, state, query)
          }}
        >
          <input
            type="search"
            aria-label={t('Tìm bài viết', 'Search articles')}
            placeholder={t('Tìm theo tiêu đề…', 'Search titles…')}
            value={query}
            onChange={(event) => setQuery(event.currentTarget.value)}
            disabled={busy}
          />
          <button disabled={busy} aria-label={t('Tìm kiếm', 'Search')} title={t('Tìm kiếm', 'Search')}>
            <Search />
          </button>
        </form>
      </div>
      <div className="sheet">
        <div className="columns labels">
          <span>{t('Tiêu đề', 'Title')}</span>
          <span>{t('Trạng thái', 'Status')}</span>
          <span>{t('Người sửa', 'Edited by')}</span>
          <span>{t('Lần sửa cuối', 'Last edited')}</span>
        </div>
        {list.items.map((item) => (
          <button
            key={item.slug}
            className="columns story"
            disabled={busy}
            onClick={() => openArticle(item.slug)}
          >
            <span className="story-name">
              <FileText />
              <span>
                {item.title}
                <small>/{item.slug}</small>
              </span>
            </span>
            <span className={'pill ' + item.state}>{states[item.state]()}</span>
            <span className="by">{item.author ?? '—'}</span>
            <span className="date">{date(item.created_at)}</span>
            <ChevronRight />
          </button>
        ))}
        {!list.items.length ? (
          <div className="empty">
            <FileText />
            <h2>
              {searchTerm || state
                ? t('Không có kết quả', 'No results')
                : t('Chưa có bài viết', 'No articles yet')}
            </h2>
            {searchTerm || state ? (
              <button onClick={() => loadList(1, '', '')}>
                {t('Xóa bộ lọc', 'Clear filters')}
              </button>
            ) : (
              <button onClick={newArticle}>
                {t('Soạn bài đầu tiên', 'Write your first article')}
                <ArrowRight />
              </button>
            )}
          </div>
        ) : null}
      </div>
      <div className="pager row">
        <button className="normal" disabled={page === 1 || busy} onClick={() => loadList(page - 1)}>
          <ChevronLeft />
          {t('Trước', 'Previous')}
        </button>{' '}
        {t('Trang', 'Page')} {page} / {Math.max(1, Math.ceil(list.total / 10))}{' '}
        <button
          className="normal"
          disabled={page * 10 >= list.total || busy}
          onClick={() => loadList(page + 1)}
        >
          {t('Sau', 'Next')}
          <ChevronRight />
        </button>
      </div>
    </>
  )
}
