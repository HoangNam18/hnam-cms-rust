import { test, expect } from '@playwright/test'
import { compare } from '../src/diff'

const plain = (body, title = 'Bài viết') => ({ body, title, blocks: null })

test('aligns paragraphs around insertions, deletions and replacements', () => {
  const a = plain('A\nB\nC\nD\nE\nF')
  const b = plain('B\nC\nĐ\nE\nF\nG', 'Thay tiêu đề')
  const result = compare(a, b)
  expect(result.title.kind).toBe('changed')
  expect(result.body.map((line) => line.kind)).toEqual([
    'removed', 'same', 'same', 'changed', 'same', 'same', 'added',
  ])
  expect(result.body[3].before.text).toBe('D')
  expect(result.body[3].after.text).toBe('Đ')
})

test('preserves repeated lines, empty lines and spacing in both directions', () => {
  const samples = ['A', 'A\nA\nB', 'A\n\nB', 'A\nB\nA\n', 'B\nC\nA', 'A \nB\n  ', '\nB\n\n']
  for (const a of samples) {
    for (const b of samples) {
      const { body } = compare(plain(a), plain(b))
      const join = (side) => body.filter((row) => row[side]).map((row) => row[side].text).join('\n')
      expect(join('before')).toBe(a)
      expect(join('after')).toBe(b)
      if (a === b) expect(body.every((row) => row.kind === 'same')).toBe(true)
    }
  }
})

test('distinguishes formatting-only changes and bounds large imports', () => {
  const rich = (href) => ({
    ...plain('Link'),
    blocks: [{ kind: 'paragraph', runs: [{ text: 'Link', href, bold: false }] }],
  })
  expect(compare(plain('Link'), rich('')).body[0].kind).toBe('same')
  expect(compare(rich('https://example.org/'), rich('https://example.org/a')).body[0].kind).toBe('changed')
  const long = plain('đoạn\n'.repeat(1000) + 'Hết')
  const result = compare(plain('Mở đầu'), long)
  expect(result.grouped).toBe(true)
  expect(result.body).toHaveLength(1)
  expect(result.body[0].after.text).toBe(long.body)
})
