import { test, expect } from '@playwright/test'
import { spawnSync, execFileSync } from 'node:child_process'
import { existsSync, mkdirSync, readFileSync } from 'node:fs'
import { resolve } from 'node:path'
import { DatabaseSync } from 'node:sqlite'

function cli(db, ...args) {
  return execFileSync(resolve(process.env.CMS_BIN), ['--db', db, ...args], {
    encoding: 'utf8',
    timeout: 30000,
  })
}

test('database status inspects an old schema without migrating or creating files', ({}, info) => {
  mkdirSync(info.outputDir, { recursive: true })
  const missing = info.outputPath('missing.db')
  const result = spawnSync(resolve(process.env.CMS_BIN), ['--db', missing, 'db', 'status', '--json'], {
    encoding: 'utf8',
    timeout: 30000,
  })
  expect(result.status).toBe(1)
  expect(existsSync(missing)).toBe(false)

  const path = info.outputPath('version-one.db')
  const db = new DatabaseSync(path)
  try {
    db.exec(`CREATE TABLE articles (id INTEGER PRIMARY KEY, slug TEXT, title TEXT, body TEXT, published_at INTEGER);
             INSERT INTO articles VALUES (1, 'old-article', 'Old article', 'Published text', 1700000000);
             PRAGMA user_version = 1;`)
    const before = readFileSync(path)
    const status = JSON.parse(cli(path, 'db', 'status', '--json'))
    expect(status).toEqual({
      user_version: 1,
      expected_version: 6,
      journal_mode: 'delete',
      article_count: 1,
      revision_count: 0,
      pending_migrations: 5,
    })
    expect(cli(path, 'db', 'status')).toContain('Schema version: 1 (expected 6)')
    expect(readFileSync(path)).toEqual(before)
    expect(db.prepare('PRAGMA user_version').get().user_version).toBe(1)
  } finally {
    db.close()
  }
})
