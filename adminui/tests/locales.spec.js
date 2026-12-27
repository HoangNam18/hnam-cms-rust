import { test, expect } from '@playwright/test'
import { execFileSync, spawnSync } from 'node:child_process'
import { existsSync, mkdirSync } from 'node:fs'
import { resolve } from 'node:path'

test('site locales default to Vietnamese and keep the default locale enabled', ({}, info) => {
  mkdirSync(info.outputDir, { recursive: true })
  const db = info.outputPath('locales.db')
  const cms = resolve(process.env.CMS_BIN)
  const args = ['--db', db, 'locales']
  const run = (...options) => JSON.parse(execFileSync(cms, [...args, ...options], {
    encoding: 'utf8', timeout: 30000,
  }))
  const reject = (...options) => spawnSync(cms, [...args, ...options], {
    encoding: 'utf8', timeout: 30000,
  })

  expect(run()).toEqual({ default: 'vi', enabled: ['vi'] })
  expect(existsSync(db)).toBe(false)
  expect(reject('--enabled', 'vi,en_US').status).toBe(1)
  expect(reject('--enabled', 'vi,VI').status).toBe(1)
  expect(existsSync(db)).toBe(false)
  expect(run('--enabled', 'vi,en-gb,zh-hant-tw')).toEqual({
    default: 'vi', enabled: ['vi', 'en-GB', 'zh-Hant-TW'],
  })
  const blocked = reject('--enabled', 'en-gb')
  expect(blocked.status).toBe(1)
  expect(blocked.stderr).toContain('default locale must remain enabled')
  expect(run()).toEqual({ default: 'vi', enabled: ['vi', 'en-GB', 'zh-Hant-TW'] })
  expect(run('--default', 'en-gb', '--enabled', 'en-GB,zh-Hant-TW')).toEqual({
    default: 'en-GB', enabled: ['en-GB', 'zh-Hant-TW'],
  })
  expect(run()).toEqual({ default: 'en-GB', enabled: ['en-GB', 'zh-Hant-TW'] })
})
