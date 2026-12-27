import type { Block, Revision } from './content'

export type Line = { text: string; block?: Block }
export type Change = { before?: Line; after?: Line; kind: 'added' | 'removed' | 'changed' | 'same' }

// Compare paragraphs, not raw markup. Keep a rich-text block's hard breaks together.
function lines(rev: Revision): Line[] {
  if (rev.blocks) return rev.blocks.map((block) => ({
    text: block.runs.map((run) => run.text).join(''),
    block,
  }))
  return rev.body.split(/\r?\n/).map((text) => ({ text }))
}

function format(line: Line) {
  if (!line.block) return ''
  if (line.block.kind === 'paragraph' && line.block.runs.every((run) => !run.bold && !run.italic && !run.code && !run.href))
    return ''
  return JSON.stringify(line.block)
}

function pair(before?: Line, after?: Line): Change {
  const kind = !before ? 'added' : !after ? 'removed'
    : before.text !== after.text || format(before) !== format(after) ? 'changed' : 'same'
  return { before, after, kind }
}

function long(rev: Revision) {
  return rev.blocks ? rev.blocks.length > 1000 : rev.body.split('\n', 1001).length > 1000
}

export function compare(from: Revision, to: Revision) {
  const title = pair({ text: from.title }, { text: to.title })
  // A long plain-text import can contain hundreds of thousands of short lines.
  // Keep memory bounded and show the full text without allocating a diff grid.
  if (long(from) || long(to)) {
    const body = pair({ text: from.body }, { text: to.body })
    if (JSON.stringify(from.blocks) !== JSON.stringify(to.blocks)) body.kind = 'changed'
    return { title, body: [body], grouped: true }
  }
  const a = lines(from), b = lines(to)
  // Align on unchanged text, including paragraphs with formatting-only changes.
  // Intern repeated text once instead of comparing long strings in each grid cell.
  const ids = new Map<string, number>()
  function token(line: Line) {
    if (!ids.has(line.text)) ids.set(line.text, ids.size)
    return ids.get(line.text)!
  }
  const left = a.map(token), right = b.map(token)
  const width = b.length + 1
  const lengths = new Uint16Array((a.length + 1) * width)
  for (let i = a.length - 1; i >= 0; i--) {
    for (let j = b.length - 1; j >= 0; j--) {
      const k = i * width + j
      lengths[k] = left[i] === right[j]
        ? lengths[k + width + 1] + 1
        : Math.max(lengths[k + width], lengths[k + 1])
    }
  }
  const body: Change[] = []
  let i = 0, j = 0
  while (i < a.length || j < b.length) {
    const startA = i, startB = j
    while (i < a.length && j < b.length && left[i] !== right[j]) {
      const k = i * width + j
      if (lengths[k + width] >= lengths[k + 1]) i++
      else j++
    }
    if (i === a.length || j === b.length) {
      i = a.length
      j = b.length
    }
    for (let n = 0; n < Math.max(i - startA, j - startB); n++) {
      body.push(pair(startA + n < i ? a[startA + n] : undefined, startB + n < j ? b[startB + n] : undefined))
    }
    if (i < a.length && j < b.length) body.push(pair(a[i++], b[j++]))
  }
  return { title, body, grouped: false }
}
