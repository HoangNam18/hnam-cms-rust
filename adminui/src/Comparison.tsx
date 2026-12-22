import { Fragment, useLayoutEffect, useMemo, useRef, useState } from 'react'
import { ArrowLeftRight, Columns2, X } from 'lucide-react'
import type { History, Revision } from './content'
import { compare, type Change } from './diff'
import { useLanguage } from './i18n'
import './comparison.css'

const sides = ['before', 'after'] as const
const marks = (change: Change) =>
  change.kind === 'changed' && change.before?.text === change.after?.text

export default function Comparison({
  history,
  onClose,
}: {
  history: History
  onClose: () => void
}) {
  const { date, t } = useLanguage()
  const modal = useRef<HTMLDialogElement>(null)
  const revisions = history.revisions
  const [newer, setNewer] = useState(history.draft_revision_id)
  const [older, setOlder] = useState(
    () =>
      revisions.find((rev) => rev.id !== newer && rev.id === history.published_revision_id)?.id ??
      revisions[1].id,
  )
  const [includeSame, setIncludeSame] = useState(false)
  const result = useMemo(
    () =>
      compare(
        revisions.find((rev) => rev.id === older)!,
        revisions.find((rev) => rev.id === newer)!,
      ),
    [older, newer, revisions],
  )
  const version = (id: number) => revisions.find((rev) => rev.id === id)!
  let before = 0
  let after = 0
  const rows = [result.title, ...result.body].map((change, i) => {
    if (i === 0) return { change, label: t('Tiêu đề', 'Title') }
    if (result.grouped) return { change, label: t('Nội dung', 'Body') }
    const left = change.before ? ++before : null
    const right = change.after ? ++after : null
    const position = left && right && left !== right ? `${left} → ${right}` : (left ?? right)
    return { change, label: t('Đoạn ', 'Paragraph ') + position }
  })
  const total = rows.filter(({ change }) => change.kind !== 'same').length
  const visible = rows.filter(({ change }) => includeSame || change.kind !== 'same')
  const labels = {
    added: () => t('Thêm', 'Added'),
    removed: () => t('Xóa', 'Removed'),
    changed: () => t('Sửa', 'Changed'),
    same: () => t('Giữ nguyên', 'Unchanged'),
  }
  const caption = (rev: Revision) => `#${rev.id} · ${rev.author ?? t('Không rõ', 'Unknown')}`
  function swap() {
    setOlder(newer)
    setNewer(older)
  }
  useLayoutEffect(() => {
    modal.current?.showModal()
  }, [])

  return (
    <dialog ref={modal} className="comparison" aria-labelledby="compare-title" onClose={onClose}>
      <header className="row">
        <h2 id="compare-title">
          <Columns2 />
          {t('So sánh phiên bản', 'Compare revisions')}
        </h2>
        <button aria-label={t('Đóng', 'Close')} title={t('Đóng', 'Close')} onClick={() => modal.current?.close()}>
          <X />
        </button>
      </header>
      <div className="choices">
        <label>
          {t('Từ phiên bản', 'From revision')}{' '}
          <select value={older} onChange={(event) => setOlder(Number(event.currentTarget.value))}>
            {revisions.map((rev) => (
              <option key={rev.id} value={rev.id} disabled={rev.id === newer}>
                {caption(rev)}
              </option>
            ))}
          </select>
          <small>{date(version(older).created_at)}</small>
        </label>
        <button className="normal" aria-label={t('Đảo thứ tự', 'Swap revisions')} title={t('Đảo thứ tự', 'Swap revisions')} onClick={swap}>
          <ArrowLeftRight />
        </button>
        <label>
          {t('Đến phiên bản', 'To revision')}{' '}
          <select value={newer} onChange={(event) => setNewer(Number(event.currentTarget.value))}>
            {revisions.map((rev) => (
              <option key={rev.id} value={rev.id} disabled={rev.id === older}>
                {caption(rev)}
              </option>
            ))}
          </select>
          <small>{date(version(newer).created_at)}</small>
        </label>
      </div>
      <div className="summary">
        <span role="status">
          {total} {t('thay đổi', total === 1 ? 'change' : 'changes')}
        </span>
        <label>
          <input
            type="checkbox"
            checked={includeSame}
            onChange={(event) => setIncludeSame(event.currentTarget.checked)}
          />
          {t('Hiện phần giữ nguyên', 'Show unchanged')}
        </label>
      </div>
      <section
        className="changes"
        tabIndex={0}
        aria-label={t('Nội dung so sánh', 'Revision differences')}
      >
        {result.grouped ? (
          <p className="grouped">
            {t(
              'Bài dài hơn 1.000 đoạn. Hiển thị toàn văn mỗi bản.',
              'Over 1,000 paragraphs. Showing each version in full.',
            )}
          </p>
        ) : null}
        {!visible.length ? (
          <p className="identical">
            {t('Hai phiên bản có cùng nội dung.', 'These revisions have the same content.')}
          </p>
        ) : null}
        {visible.map(({ change, label }, i) => (
          <div key={i} className={'change ' + change.kind}>
            <div className="change-label">
              <strong>{label}</strong>
              <span>{marks(change) ? t('Định dạng', 'Formatting') : labels[change.kind]()}</span>
            </div>
            <div className="pair">
              {sides.map((side) => (
                <Fragment key={side}>
                  {change[side] ? (
                    <div className={'excerpt ' + side}>
                      <small>
                        {' '}
                        #{side === 'before' ? older : newer}{' '}
                        {change[side].block?.kind === 'heading' ? (
                          <> · {t('Tiêu đề phụ', 'Heading')}</>
                        ) : null}
                        {change[side].block?.kind === 'bullet' ? (
                          <> · {t('Danh sách', 'List item')}</>
                        ) : null}
                      </small>
                      {change[side].block?.runs.length ? (
                        <p>
                          {change[side].block.runs.map((run, index) => (
                            <span key={index} className={run.bold ? 'bold' : undefined}>
                              {run.italic ? <em>{run.code ? <code>{run.text}</code> : run.text}</em>
                                : run.code ? <code>{run.text}</code> : run.text}
                              {run.href ? <span className="link-text"> ({run.href})</span> : null}
                            </span>
                          ))}
                        </p>
                      ) : (
                        <p>{change[side].text || t('Dòng trống', 'Empty line')}</p>
                      )}
                    </div>
                  ) : (
                    <div className="absent" aria-hidden="true">
                      —
                    </div>
                  )}
                </Fragment>
              ))}
            </div>
          </div>
        ))}
      </section>
    </dialog>
  )
}
