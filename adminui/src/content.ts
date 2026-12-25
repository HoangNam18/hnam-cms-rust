import type { JSONContent } from '@tiptap/core'

export type User = { username: string; role: 'editor' | 'publisher' | 'administrator' }
export type State = 'draft' | 'modified' | 'published'
export type Stamp = { author: string | null; created_at: number | null }
export type Item = Stamp & { title: string; slug: string; state: State; revision: number }
export type Listing = { items: Item[]; total: number }
export type Revision = Stamp & { id: number; title: string; body: string; blocks: Block[] | null; meta_description?: string }
export type History = {
  featured?: boolean
  lock_version: number
  draft_revision_id: number
  published_revision_id: number | null
  revisions: Revision[]
}

type Run = { text: string; bold: boolean; href: string; italic?: boolean; code?: boolean }
export type Block = { kind: 'paragraph' | 'heading' | 'bullet' | 'blockquote' | 'ordered' | 'divider' | 'code'; runs: Run[]; language?: string; level?: 2 | 3 }

// The wire format is deliberately flat. Neither raw HTML nor editor attributes are stored.
export function serialize(doc: JSONContent) {
  const blocks: Block[] = []
  function add(kind: Block['kind'], node: JSONContent) {
    const runs = (node.content ?? []).map((part) => ({
      text: part.type === 'hardBreak' ? '\n' : (part.text ?? ''),
      bold: !!part.marks?.some((mark) => mark.type === 'bold'),
      ...(part.marks?.some((mark) => mark.type === 'italic') ? { italic: true } : {}),
      ...(part.marks?.some((mark) => mark.type === 'code') ? { code: true } : {}),
      href: part.marks?.find((mark) => mark.type === 'link')?.attrs?.href ?? '',
    }))
    blocks.push({ kind, runs,
      ...(kind === 'heading' && node.attrs?.level === 3 ? { level: 3 as const } : {}) })
  }
  for (const node of doc.content ?? []) {
    if (node.type === 'bulletList' || node.type === 'orderedList') {
      const kind = node.type === 'bulletList' ? 'bullet' : 'ordered'
      for (const item of node.content ?? []) add(kind, item.content![0])
    } else if (node.type === 'blockquote') {
      for (const paragraph of node.content ?? []) add('blockquote', paragraph)
    } else if (node.type === 'codeBlock') {
      const text = (node.content ?? []).map((part) => part.text ?? '').join('')
      const language = node.attrs?.language || undefined
      blocks.push({ kind: 'code', runs: text ? [{ text, bold: false, href: '' }] : [],
        ...(language ? { language } : {}) })
    } else if (node.type === 'horizontalRule') {
      blocks.push({ kind: 'divider', runs: [] })
    } else add(node.type === 'heading' ? 'heading' : 'paragraph', node)
  }
  return { blocks, body: blocks.map((b) => b.runs.map((r) => r.text).join('')).join('\n') }
}

export function documentFor(revision?: Revision): JSONContent {
  const blocks: Block[] =
    revision?.blocks ??
    (revision?.body ?? '').split(/\r?\n/).map((text) => ({
      kind: 'paragraph',
      runs: text ? [{ text, bold: false, href: '' }] : [],
    }))
  const content: JSONContent[] = []
  for (const block of blocks) {
    if (block.kind === 'code') {
      const text = block.runs.map((run) => run.text).join('')
      content.push({ type: 'codeBlock', attrs: { language: block.language ?? null },
        content: text ? [{ type: 'text', text }] : [] })
      continue
    }
    const inline: JSONContent[] = []
    for (const run of block.runs) {
      const marks: NonNullable<JSONContent['marks']> = []
      if (run.bold) marks.push({ type: 'bold' })
      if (run.italic) marks.push({ type: 'italic' })
      if (run.code) marks.push({ type: 'code' })
      if (run.href) marks.push({ type: 'link', attrs: { href: run.href } })
      run.text.split('\n').forEach((text, i) => {
        if (i) inline.push({ type: 'hardBreak' })
        if (text) inline.push({ type: 'text', text, marks })
      })
    }
    if (block.kind === 'bullet' || block.kind === 'ordered') {
      const type = block.kind === 'bullet' ? 'bulletList' : 'orderedList'
      if (content.at(-1)?.type !== type) content.push({ type, content: [] })
      content
        .at(-1)!
        .content!.push({ type: 'listItem', content: [{ type: 'paragraph', content: inline }] })
    } else if (block.kind === 'blockquote') {
      if (content.at(-1)?.type !== 'blockquote') content.push({ type: 'blockquote', content: [] })
      content.at(-1)!.content!.push({ type: 'paragraph', content: inline })
    } else if (block.kind === 'divider') {
      content.push({ type: 'horizontalRule' })
    } else if (block.kind === 'heading') {
      content.push({ type: 'heading', attrs: { level: block.level ?? 2 }, content: inline })
    } else content.push({ type: 'paragraph', content: inline })
  }
  return { type: 'doc', content }
}
