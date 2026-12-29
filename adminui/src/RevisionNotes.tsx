import { useState } from 'react'
import { useLanguage } from './i18n'
import type { Revision } from './content'

type Note = { id: number; author: string; text: string; created_at: number }

export default function RevisionNotes({ article, revisions, busy, date, request, run }: {
  article: string
  revisions: Revision[]
  busy: boolean
  date: (timestamp: number) => string
  request: <T>(path: string, method?: string, data?: unknown) => Promise<T>
  run: (action: () => Promise<unknown>) => Promise<void>
}) {
  const { t } = useLanguage()
  const [revision, setRevision] = useState('')
  const [notes, setNotes] = useState<Note[]>([])
  const [text, setText] = useState('')
  const path = (id: string) => article + '/revisions/' + id + '/notes'
  const canSubmit = Boolean(revision && text.trim()) && [...text.trim()].length <= 500
  return (
    <section className="revision-notes" aria-label={t('Ghi chú duyệt', 'Review notes')}>
      <label>
        {t('Phiên bản để ghi chú', 'Revision for review notes')}{' '}
        <select
          value={revision}
          disabled={busy}
          onChange={(event) => {
            const id = event.currentTarget.value
            if (!id) {
              setRevision('')
              setNotes([])
              setText('')
              return
            }
            void run(async () => {
              const updated = await request<Note[]>(path(id))
              setRevision(id)
              setNotes(updated)
              setText('')
            })
          }}
        >
          <option value="">{t('Chọn một phiên bản', 'Choose a revision')}</option>
          {revisions.map((item) => <option key={item.id} value={item.id}>#{item.id}</option>)}
        </select>
      </label>
      {revision && (
        <>
          {notes.length > 0 && (
            <ul aria-label={t('Ghi chú của phiên bản', 'Notes for this revision')}>
              {notes.map((note) => (
                <li key={note.id}>
                  <small>{note.author} · {date(note.created_at)}</small>
                  <p>{note.text}</p>
                </li>
              ))}
            </ul>
          )}
          <form onSubmit={(event) => {
            event.preventDefault()
            if (!canSubmit) return
            void run(async () => {
              await request(path(revision), 'POST', { text })
              setText('')
              setNotes(await request<Note[]>(path(revision)))
            })
          }}>
            <label>
              {t('Ghi chú duyệt', 'Review note')}{' '}
              <textarea
                rows={3}
                value={text}
                disabled={busy}
                onChange={(event) => setText(event.currentTarget.value)}
              />
            </label>
            <button type="submit" className="normal" disabled={busy || !canSubmit}>
              {t('Thêm ghi chú', 'Add note')}
            </button>
          </form>
        </>
      )}
    </section>
  )
}
