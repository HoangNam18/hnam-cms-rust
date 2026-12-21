import { test, expect } from '@playwright/test'
import { spawnSync, execFileSync } from 'node:child_process'
import { existsSync, mkdirSync, readFileSync, writeFileSync } from 'node:fs'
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

test('database backup snapshots committed WAL data while another reader is active', ({}, info) => {
  mkdirSync(info.outputDir, { recursive: true })
  const path = info.outputPath('source.db')
  const target = info.outputPath("backup ' with spaces.db")
  const db = new DatabaseSync(path)
  try {
    db.exec(`PRAGMA journal_mode = WAL;
             CREATE TABLE articles (id INTEGER PRIMARY KEY, slug TEXT);
             INSERT INTO articles VALUES (1, 'first');
             BEGIN;`)
    expect(db.prepare('SELECT slug FROM articles').get().slug).toBe('first')
    const writer = new DatabaseSync(path)
    try {
      writer.exec("INSERT INTO articles VALUES (2, 'second')")
    } finally {
      writer.close()
    }

    try {
      cli(path, 'db', 'backup', '--out', target)
    } finally {
      db.exec('ROLLBACK')
    }

    expect(existsSync(target + '-wal')).toBe(false)
    expect(JSON.parse(cli(target, 'db', 'status', '--json')).article_count).toBe(2)
    const snapshot = new DatabaseSync(target, { readOnly: true })
    try {
      expect(snapshot.prepare('PRAGMA integrity_check').get().integrity_check).toBe('ok')
      expect(snapshot.prepare('SELECT slug FROM articles ORDER BY id').all().map(row => row.slug))
        .toEqual(['first', 'second'])
    } finally {
      snapshot.close()
    }

    const before = readFileSync(target)
    const duplicate = spawnSync(resolve(process.env.CMS_BIN), ['--db', path, 'db', 'backup', '--out', target], {
      encoding: 'utf8',
      timeout: 30000,
    })
    expect(duplicate.status).toBe(1)
    expect(duplicate.stderr).toContain('backup destination already exists')
    expect(readFileSync(target)).toEqual(before)
  } finally {
    db.close()
  }
})

test('content import round-trips a snapshot and rolls back a failed write', ({}, info) => {
  mkdirSync(info.outputDir, { recursive: true })
  const file = info.outputPath('article.txt')
  writeFileSync(file, 'Snapshot article text')
  const source = info.outputPath('source.db')
  const target = info.outputPath('target.db')
  const input = info.outputPath('snapshot.json')
  const draft = (db, slug) => cli(db, 'draft', '--slug', slug, '--title', slug, '--file', file)
  const exported = (db) => JSON.parse(cli(db, 'export-json'))
  const importTo = (db, ...args) => JSON.parse(cli(db, 'import-json', '--file', input, ...args))
  const attempt = (db) => spawnSync(resolve(process.env.CMS_BIN), [
    '--db', db, 'import-json', '--file', input,
  ], { encoding: 'utf8', timeout: 30000 })

  draft(source, 'first-published')
  cli(source, 'publish', '--slug', 'first-published')
  writeFileSync(file, 'A later, unpublished revision')
  const currentVersion = exported(source).articles[0].lock_version
  cli(source, 'edit', '--slug', 'first-published', '--title', 'Draft change', '--file', file, '--version', String(currentVersion))
  draft(source, 'second-draft')
  const snapshot = exported(source)
  writeFileSync(input, JSON.stringify(snapshot))
  expect(importTo(target, '--dry-run')).toMatchObject({ dry_run: true, articles: 2, revisions: 3 })
  expect(existsSync(target)).toBe(false)
  expect(importTo(target)).toMatchObject({ dry_run: false, articles: 2, publication_events: 1 })
  expect(exported(target)).toEqual(snapshot)

  const existing = info.outputPath('existing.db')
  draft(existing, 'unrelated')
  const existingData = exported(existing)
  const db = new DatabaseSync(existing)
  try {
    db.exec(`CREATE TRIGGER test_import_rollback BEFORE INSERT ON articles
             WHEN NEW.slug = 'second-draft' BEGIN SELECT RAISE(ABORT, 'fixture rollback'); END`)
    const failure = attempt(existing)
    expect(failure.status).toBe(1)
    expect(failure.stderr).toContain('fixture rollback')
    expect(exported(existing)).toEqual(existingData)
    db.exec('DROP TRIGGER test_import_rollback')
  } finally {
    db.close()
  }

  const invalid = structuredClone(snapshot)
  invalid.articles[0].draft_revision_id = 999999
  writeFileSync(input, JSON.stringify(invalid))
  expect(attempt(existing).status).toBe(1)
  expect(exported(existing)).toEqual(existingData)
  writeFileSync(input, JSON.stringify(snapshot))
  importTo(existing)
  const remapped = exported(existing)
  expect(remapped.articles.map(({ slug }) => slug)).toEqual(['first-published', 'second-draft', 'unrelated'])
  const first = remapped.articles[0]
  expect(remapped.revisions.find(({ id }) => id === first.published_revision_id).body).toBe('Snapshot article text')
  expect(remapped.revisions.find(({ id }) => id === first.draft_revision_id).body).toBe('A later, unpublished revision')
  const conflict = attempt(existing)
  expect(conflict.status).toBe(1)
  expect(conflict.stderr).toContain('article slug already exists')
  expect(exported(existing)).toEqual(remapped)
})

test('restoring withdrawals uses an explicitly selected local administrator', ({}, info) => {
  mkdirSync(info.outputDir, { recursive: true })
  const db = info.outputPath('receiving.db')
  const file = info.outputPath('withdrawn.json')
  const snapshot = {
    format_version: 1,
    articles: [{ id: 1, slug: 'withdrawn', draft_revision_id: 1, published_revision_id: null, published_at: null, lock_version: 3 }],
    revisions: [{ id: 1, article_id: 1, title: 'Withdrawn', body: 'Article text', created_at: 1, blocks: null }],
    publication_events: [{ id: 1, article_id: 1, revision_id: 1, published_at: 2 }],
    withdrawals: [{ article_id: 1, revision_id: 1, lock_version: 3, withdrawn_at: 3 }],
  }
  writeFileSync(file, JSON.stringify(snapshot))
  const bin = resolve(process.env.CMS_BIN)
  execFileSync(bin, ['--db', db, 'user', 'create', '--username', 'restore-admin', '--role', 'administrator'],
    { input: 'Test fixture passphrase\n', timeout: 30000 })
  const args = ['--db', db, 'import-json', '--file', file]
  expect(spawnSync(bin, args, { encoding: 'utf8', timeout: 30000 }).status).toBe(1)
  expect(JSON.parse(cli(db, 'export-json')).articles).toEqual([])
  cli(db, 'import-json', '--file', file, '--withdrawal-actor', 'restore-admin')
  expect(JSON.parse(cli(db, 'export-json'))).toEqual(snapshot)
})
