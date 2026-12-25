import { test, expect } from '@playwright/test'
import { spawn, spawnSync, execFileSync } from 'node:child_process'
import { once } from 'node:events'
import { randomBytes } from 'node:crypto'
import { resolve } from 'node:path'
import { mkdirSync, rmSync, statSync, symlinkSync, writeFileSync } from 'node:fs'
import { DatabaseSync } from 'node:sqlite'

test.setTimeout(360000)
test.use({ actionTimeout: 30000 })
const check = expect.configure({ timeout: 30000 })
const button = (page, name) => page.getByRole('button', { name, exact: true })
const title = (page) => page.getByRole('textbox', { name: 'Tiêu đề', exact: true })
const body = (page) => page.getByRole('textbox', { name: 'Nội dung bài viết' })
const preview = (page) => page.frameLocator('iframe')
const password = randomBytes(20).toString('hex')

async function start(info, roles, options = []) {
  if (!process.env.CMS_BIN) throw Error('Set CMS_BIN to the compiled server executable.')
  const bin = resolve(process.env.CMS_BIN)
  mkdirSync(info.outputDir, { recursive: true })
  const db = info.outputPath('test.db')
  for (const role of roles) {
    execFileSync(bin, ['-db', db, 'user', 'create', '-username', role, '-role', role], {
      input: password + '\n',
      timeout: 30000,
    })
  }
  const server = spawn(bin, ['-db', db, 'serve', '-addr', '127.0.0.1:0', ...options])
  let text = ''
  const url = await new Promise((accept, reject) => {
    server.stderr.on('data', (chunk) => {
      text += chunk
      const match = text.match(/Serving CMS at (http:\/\/127\.0\.0\.1:\d+)/)
      if (match) accept(match[1])
    })
    server.on('exit', () => reject(Error(text)))
    server.on('error', reject)
  })
  return {
    url,
    log: () => text,
    db,
    server,
    stop: async () => {
      if (server.exitCode === null && server.signalCode === null) {
        const exit = once(server, 'exit')
        server.kill()
        await exit
      }
    },
  }
}
async function login(page, url, role, invalid = false) {
  await page.goto(url + '/admin/')
  const submit = button(page, 'Đăng nhập')
  await page.getByLabel('Tên đăng nhập').fill(role)
  if (invalid) {
    await page.getByLabel('Mật khẩu', { exact: true }).fill('invalid')
    await submit.click()
    await check(page.getByRole('alert')).toContainText('không đúng')
  }
  await page.getByLabel('Mật khẩu', { exact: true }).fill(password)
  await submit.click()
  await check(button(page, 'Viết bài')).toBeVisible()
}
async function compose(page, heading, text) {
  await button(page, 'Viết bài').click()
  await title(page).fill(heading)
  await body(page).fill(text)
}
async function save(page) {
  await button(page, 'Lưu nháp').click()
  await check(page.getByRole('status')).toHaveText('Đã lưu nháp')
}
async function open(page, name) {
  await page.reload()
  await page.locator('.story').filter({ hasText: name }).click()
  await check(title(page)).toHaveValue(name)
}
async function confirm(page, heading) {
  await button(page, 'Xuất bản').click()
  await check(preview(page).locator('h1')).toHaveText(heading)
  await button(page, 'Xác nhận xuất bản').click()
}
async function publish(page, heading) {
  await confirm(page, heading)
  await check(page.getByRole('status')).toHaveText('Đã xuất bản')
}
async function shot(page, info, name) {
  await page.screenshot({ path: info.outputPath(name + '.png'), fullPage: true })
}

test('unsaved edits are guarded until the draft is written', async ({ page }, info) => {
  const { url, stop } = await start(info, ['editor'])
  try {
    await login(page, url, 'editor')
    await compose(page, 'First article', 'First draft.')
    await save(page)
    await button(page, 'Bài viết').click()
    await compose(page, 'Second article', 'Second draft.')
    await save(page)

    await body(page).fill('Pending changes.')
    const discardDialog = page.waitForEvent('dialog', { timeout: 6000 })
    const leave = button(page, 'Bài viết').click()
    const discard = await discardDialog
    await discard.dismiss()
    await leave
    expect(discard.type()).toBe('confirm')
    await check(body(page)).toHaveText('Pending changes.')

    const unloadDialog = page.waitForEvent('dialog', { timeout: 6000 })
    const reload = page.evaluate(() => setTimeout(() => location.reload(), 0))
    const unload = await unloadDialog
    await unload.dismiss()
    await reload
    expect(unload.type()).toBe('beforeunload')
    await check(body(page)).toHaveText('Pending changes.')

    // Simulate the editor losing its follow-up read after the server commits the edit.
    await page.route(url + '/api/v1/articles/second-article', (route) =>
      route.fulfill({ status: 503, body: 'Temporarily unavailable' }), { times: 1 })
    await button(page, 'Lưu nháp').click()
    await check(page.getByRole('alert')).toBeVisible()
    await check(page.getByText('Chưa lưu', { exact: true })).toHaveCount(0)
    await check(button(page, 'Lưu nháp')).toBeDisabled()
    await button(page, 'Tải bản mới').click()
    await check(body(page)).toHaveText('Pending changes.')
    await check(page.getByRole('alert')).toHaveCount(0)

    const unexpected = []
    page.on('dialog', async (dialog) => {
      unexpected.push(dialog.type())
      await dialog.accept()
    })
    await button(page, 'Bài viết').click()
    await page.locator('.story').filter({ hasText: 'First article' }).click()
    await check(body(page)).toHaveText('First draft.')
    await page.reload()
    await page.locator('.story').filter({ hasText: 'Second article' }).click()
    await check(body(page)).toHaveText('Pending changes.')
    expect(unexpected).toEqual([])
  } finally {
    await stop()
  }
})

test('blockquote survives editing, preview and publication', async ({ page }, info) => {
  const { url, stop } = await start(info, ['publisher'])
  try {
    await login(page, url, 'publisher')
    await compose(page, 'Quoted article', 'An attributed quote.')
    await button(page, 'Trích dẫn').click()
    await check(body(page).locator('blockquote')).toHaveText('An attributed quote.')
    await save(page)
    await open(page, 'Quoted article')
    await check(body(page).locator('blockquote')).toHaveText('An attributed quote.')

    await button(page, 'Xuất bản').click()
    await check(preview(page).locator('article blockquote')).toHaveText('An attributed quote.')
    await button(page, 'Xác nhận xuất bản').click()
    await check(page.getByRole('status')).toHaveText('Đã xuất bản')
    await page.goto(url + '/articles/quoted-article')
    await check(page.locator('article blockquote')).toHaveText('An attributed quote.')

    const api = url + '/api/v1/articles'
    for (const [text, extra] of [['Invalid fields', { html: '<p>unexpected</p>' }], ['x'.repeat(2 ** 20 + 1), {}]]) {
      const response = await page.request.post(api, {
        headers: { Origin: url },
        data: {
          slug: 'invalid-quote', title: 'Invalid quote', body: text,
          blocks: [{ kind: 'blockquote', runs: [{ text }], ...extra }],
        },
      })
      expect(response.status()).toBe(400)
    }
  } finally {
    await stop()
  }
})

test('numbered and bulleted lists remain separate after publication', async ({ page }, info) => {
  const { url, stop } = await start(info, ['publisher'])
  try {
    await login(page, url, 'publisher')
    await compose(page, 'List article', 'First item')
    const editor = body(page)
    await editor.press('End')
    await button(page, 'Danh sách đánh số').click()
    await editor.press('Enter')
    await page.keyboard.insertText('Second item')
    await editor.press('Enter')
    await editor.press('Enter')
    await page.keyboard.insertText('Bullet item')
    await button(page, 'Danh sách').click()
    await check(editor.locator('ol > li')).toHaveText(['First item', 'Second item'])
    await check(editor.locator('ul > li')).toHaveText(['Bullet item'])
    await save(page)

    await open(page, 'List article')
    await check(editor.locator('ol > li')).toHaveText(['First item', 'Second item'])
    await check(editor.locator('ul > li')).toHaveText(['Bullet item'])
    await button(page, 'Xuất bản').click()
    await check(preview(page).locator('article ol > li')).toHaveText(['First item', 'Second item'])
    await check(preview(page).locator('article ol + ul > li')).toHaveText(['Bullet item'])
    await button(page, 'Xác nhận xuất bản').click()
    await check(page.getByRole('status')).toHaveText('Đã xuất bản')
    await page.goto(url + '/articles/list-article')
    await check(page.locator('article > ol')).toHaveCount(1)
    await check(page.locator('article ol > li')).toHaveText(['First item', 'Second item'])
    await check(page.locator('article ol + ul > li')).toHaveText(['Bullet item'])
  } finally {
    await stop()
  }
})

test('divider round-trips without a text payload', async ({ page }, info) => {
  const { url, stop } = await start(info, ['publisher'])
  try {
    await login(page, url, 'publisher')
    await compose(page, 'Divider article', 'Above the divider')
    await body(page).press('End')
    await button(page, 'Đường phân cách').click()
    await page.keyboard.insertText('Below the divider')
    await check(body(page).locator('p + hr + p')).toHaveText('Below the divider')
    await save(page)

    const api = url + '/api/v1/articles'
    const saved = await (await page.request.get(api + '/divider-article')).json()
    const draft = saved.revisions.find((revision) => revision.id === saved.draft_revision_id)
    expect(draft.blocks.find((block) => block.kind === 'divider')).toEqual({ kind: 'divider', runs: [] })
    await open(page, 'Divider article')
    await check(body(page).locator('p + hr + p')).toHaveText('Below the divider')
    await button(page, 'Xuất bản').click()
    await check(preview(page).locator('article hr + p')).toHaveText('Below the divider')
    await button(page, 'Xác nhận xuất bản').click()
    await check(page.getByRole('status')).toHaveText('Đã xuất bản')
    await page.goto(url + '/articles/divider-article')
    await check(page.locator('article hr + p')).toHaveText('Below the divider')

    for (const invalid of [{ runs: [{ text: 'Unexpected' }] }, { runs: [], extra: 'unexpected' }, {}]) {
      const response = await page.request.post(api, {
        headers: { Origin: url },
        data: {
          slug: 'invalid-divider', title: 'Invalid divider', body: 'Body\n' + (invalid.runs?.[0]?.text ?? ''),
          blocks: [{ kind: 'paragraph', runs: [{ text: 'Body' }] }, { kind: 'divider', ...invalid }],
        },
      })
      expect(response.status()).toBe(400)
    }
  } finally {
    await stop()
  }
})

test('inline marks and links survive draft save and publication', async ({ page }, info) => {
  const { url, stop } = await start(info, ['publisher'])
  try {
    await login(page, url, 'publisher')
    await compose(page, 'Inline marks', '<literal>')
    await body(page).press('ControlOrMeta+a')
    await button(page, 'In đậm').click()
    await button(page, 'In nghiêng').click()
    await button(page, 'Mã nội dòng').click()
    await button(page, 'Liên kết').click()
    await page.getByLabel('Địa chỉ liên kết').fill('https://example.org/reference')
    await button(page, 'Áp dụng').click()
    await save(page)
    await open(page, 'Inline marks')
    await check(body(page).locator('code')).toHaveText('<literal>')
    await button(page, 'Xuất bản').click()
    const selector = 'article a[href="https://example.org/reference"] strong em code'
    await check(preview(page).locator(selector)).toHaveText('<literal>')
    await button(page, 'Xác nhận xuất bản').click()
    await check(page.getByRole('status')).toHaveText('Đã xuất bản')
    await page.goto(url + '/articles/inline-marks')
    await check(page.locator(selector)).toHaveText('<literal>')
  } finally {
    await stop()
  }
})

test('fenced code preserves literal text and a validated language', async ({ page }, info) => {
  const { url, stop } = await start(info, ['publisher'])
  try {
    await login(page, url, 'publisher')
    await compose(page, 'Code example', '')
    await button(page, 'Khối mã').click()
    await page.keyboard.insertText('<span>{{ literal }}</span>')
    await body(page).press('Enter')
    await page.keyboard.insertText('  second line')
    await page.getByLabel('Ngôn ngữ mã').fill('ts')
    await save(page)
    await open(page, 'Code example')
    await check(body(page).locator('pre code')).toHaveText('<span>{{ literal }}</span> second line')
    await button(page, 'Xuất bản').click()
    const code = 'article pre code.language-ts'
    expect(await preview(page).locator(code).textContent()).toBe('<span>{{ literal }}</span>\n  second line')
    await button(page, 'Xác nhận xuất bản').click()
    await check(page.getByRole('status')).toHaveText('Đã xuất bản')
    await page.goto(url + '/articles/code-example')
    expect(await page.locator(code).textContent()).toBe('<span>{{ literal }}</span>\n  second line')
    await check(page.locator(code + ' span')).toHaveCount(0)

    for (const [text, language] of [['Example', 'not a tag'], ['x'.repeat(65537), 'text']]) {
      const reply = await page.request.post(url + '/api/v1/articles', {
        headers: { Origin: url },
        data: {
          slug: 'invalid-code', title: 'Invalid code', body: text,
          blocks: [{ kind: 'code', language, runs: [{ text }] }],
        },
      })
      expect(reply.status()).toBe(400)
    }
  } finally {
    await stop()
  }
})

test('heading levels, unique anchors and a public outline round-trip', async ({ page }, info) => {
  const { url, stop } = await start(info, ['publisher'])
  try {
    await login(page, url, 'publisher')
    await compose(page, 'Article outline', 'Section')
    await button(page, 'Tiêu đề phụ').click()
    await body(page).press('End')
    await body(page).press('Enter')
    await page.keyboard.insertText('Section')
    await button(page, 'Tiêu đề cấp 3').click()
    await body(page).press('End')
    await body(page).press('Enter')
    await page.keyboard.insertText('Section-2')
    await button(page, 'Tiêu đề phụ').click()
    await body(page).press('End')
    await body(page).press('Enter')
    await page.keyboard.insertText('Section')
    await button(page, 'Tiêu đề phụ').click()
    await save(page)
    await open(page, 'Article outline')
    await check(body(page).locator('h3')).toHaveText('Section')
    await button(page, 'Xuất bản').click()
    await check(preview(page).locator('h3#section-2')).toHaveText('Section')
    await check(preview(page).getByRole('navigation', { name: 'Mục lục' })).toHaveCount(0)
    await button(page, 'Xác nhận xuất bản').click()
    await check(page.getByRole('status')).toHaveText('Đã xuất bản')
    await page.goto(url + '/articles/article-outline')
    const headings = page.locator('article h2, article h3')
    expect(await headings.evaluateAll((nodes) => nodes.map((node) => node.id))).toEqual([
      'section', 'section-2', 'section-2-2', 'section-3',
    ])
    const links = page.getByRole('navigation', { name: 'Mục lục' }).getByRole('link')
    expect(await links.evaluateAll((nodes) => nodes.map((node) => node.getAttribute('href'))))
      .toEqual(['#section', '#section-2', '#section-2-2', '#section-3'])
    const result = await page.request.post(url + '/api/v1/articles', {
      headers: { Origin: url },
      data: { slug: 'bad-heading', title: 'Invalid heading', body: 'Heading',
        blocks: [{ kind: 'heading', level: 4, runs: [{ text: 'Heading' }] }] },
    })
    expect(result.status()).toBe(400)
  } finally {
    await stop()
  }
})

test('editorial dialogs and conflicts leave keyboard focus usable', async ({ page }, info) => {
  const { url, stop } = await start(info, ['publisher'])
  try {
    await login(page, url, 'publisher')
    await button(page, 'Viết bài').press('Enter')
    await check(title(page)).toBeFocused()
    await title(page).fill('Keyboard focus')
    await body(page).fill('Draft text')
    await save(page)

    const opened = button(page, 'Xem trước')
    await opened.press('Enter')
    await check(page.getByRole('dialog')).toBeVisible()
    await page.keyboard.press('Escape')
    await check(opened).toBeFocused()

    await button(page, 'EN').click()
    await check(button(page, 'Italic')).toBeVisible()
    await check(button(page, 'Code block')).toBeVisible()
    await button(page, 'VI').click()
    await body(page).fill('A competing change')
    await page.route(url + '/api/v1/articles/keyboard-focus/draft', (route) =>
      route.fulfill({ status: 409, contentType: 'application/json', body: '{"error":"conflict"}' }),
    { times: 1 })
    await button(page, 'Lưu nháp').press('Enter')
    await check(page.getByRole('alert')).toBeFocused()
    await page.keyboard.press('Tab')
    await check(button(page, 'Tải bản mới')).toBeFocused()
    await check(body(page)).toHaveText('A competing change')
  } finally {
    await stop()
  }
})

test('public HTML has its own content and referrer policies', async ({ page }, info) => {
  const { url, stop } = await start(info, ['publisher'])
  try {
    await login(page, url, 'publisher')
    await compose(page, 'Policy example', 'Formatted article.')
    await save(page)
    const history = await (await page.request.get(url + '/api/v1/articles/policy-example')).json()
    const draft = await page.request.get(
      url + '/api/v1/articles/policy-example/preview/' + history.draft_revision_id)
    expect(draft.headers()['content-security-policy']).toMatch(/(?:^|; )sandbox(?:;|$)/)
    expect(draft.headers()['x-robots-tag']).toBe('noindex')
    await publish(page, 'Policy example')
    for (const path of ['/', '/articles/policy-example']) {
      const response = await page.goto(url + path)
      const policy = response.headers()['content-security-policy'].split('; ')
      for (const expected of ["script-src 'none'", "object-src 'none'", "base-uri 'self'",
        "style-src 'unsafe-inline'"]) expect(policy).toContain(expected)
      expect(response.headers()['referrer-policy']).toBe('strict-origin-when-cross-origin')
      expect(await page.locator('body').evaluate((body) => getComputedStyle(body).marginTop))
        .not.toBe('8px')
    }
  } finally {
    await stop()
  }
})

test('account provisioning counts Unicode and rejects blank or oversized passwords', ({}, info) => {
  const bin = resolve(process.env.CMS_BIN)
  mkdirSync(info.outputDir, { recursive: true })
  const db = info.outputPath('passwords.db')
  const values = [
    ['aaaaaaaaaaa', false],
    ['aaaaaaaaaaaa', true],
    ['đ'.repeat(11), false],
    ['đ'.repeat(12), true],
    ['\u2003'.repeat(12), false],
    ['a'.repeat(1024), true],
    ['a'.repeat(1025), false],
  ]
  for (const [index, [value, accepted]] of values.entries()) {
    const result = spawnSync(bin, [
      '-db', db, 'user', 'create', '-username', `candidate-${index}`, '-role', 'editor',
    ], { input: value + '\n', encoding: 'utf8', timeout: 30000 })
    expect(result.error).toBeUndefined()
    if (accepted) {
      expect(result.status).toBe(0)
    } else {
      expect(result.status).not.toBe(0)
      expect(result.stderr).toContain('password must contain at least 12 Unicode characters')
      expect(result.stderr).not.toContain(value)
    }
  }
})

test('SIGTERM drains an editorial write before checkpointing SQLite', async ({ page }, info) => {
  test.skip(process.platform === 'win32', 'Requires POSIX SIGTERM.')
  const { url, stop, db, server } = await start(info, ['publisher'])
  const { DatabaseSync } = await import('node:sqlite')
  const sqlite = new DatabaseSync(db)
  try {
    expect(sqlite.prepare('PRAGMA journal_mode = WAL').get().journal_mode).toBe('wal')
    await login(page, url, 'publisher')
    const cookies = await page.context().cookies()
    const payload = JSON.stringify({
      slug: 'before-stop', title: 'Before stop', body: 'In-flight draft.',
    })
    const headers = {
      Origin: url,
      Cookie: cookies.map(({ name, value }) => `${name}=${value}`).join('; '),
      'Content-Type': 'application/json',
      'Content-Length': Buffer.byteLength(payload),
    }
    const { request } = await import('node:http')
    const response = new Promise((resolve, reject) => {
      const req = request(url + '/api/v1/articles', { method: 'POST', headers }, resolve)
      req.on('error', reject)
      req.flushHeaders()
      // Leave the request body pending while the process starts draining.
      setTimeout(() => {
        server.kill('SIGTERM')
        setTimeout(() => req.end(payload), 100)
      }, 250)
    })
    const reply = await response
    expect(reply.statusCode).toBe(201)
    reply.resume()
    await stop()
    expect(statSync(db + '-wal', { throwIfNoEntry: false })?.size ?? 0).toBe(0)
    expect(sqlite.prepare('PRAGMA integrity_check').get().integrity_check).toBe('ok')
    expect(sqlite.prepare('SELECT slug FROM articles').get().slug).toBe('before-stop')
  } finally {
    sqlite.close()
    await stop()
  }
})

test('a competing SQLite writer leaves WAL recoverable at shutdown', async ({}, info) => {
  test.skip(process.platform === 'win32', 'Requires POSIX SIGTERM.')
  const { url, stop, db, server } = await start(info, ['publisher'])
  const { DatabaseSync } = await import('node:sqlite')
  const sqlite = new DatabaseSync(db)
  let logs = ''
  server.stderr.on('data', (chunk) => { logs += chunk })
  try {
    expect(sqlite.prepare('PRAGMA journal_mode = WAL').get().journal_mode).toBe('wal')
    sqlite.exec('CREATE TABLE checkpoint_fixture (id INTEGER)')
    sqlite.exec('INSERT INTO checkpoint_fixture VALUES (1)')
    sqlite.exec('BEGIN IMMEDIATE')
    // Wait until HTTP is serving and the shutdown signal handler is installed.
    expect((await fetch(url, { headers: { Connection: 'close' } })).ok).toBe(true)
    const closed = once(server, 'close')
    const time = Date.now()
    await stop()
    const [code, signal] = await closed
    expect([code, signal]).toEqual([0, null])
    expect(Date.now() - time).toBeLessThan(5000)
    expect(logs).toContain('SQLite shutdown checkpoint')
    expect(sqlite.prepare('SELECT id FROM checkpoint_fixture').get().id).toBe(1)
  } finally {
    sqlite.close()
    await stop()
  }
})

test('an editor duplicates a selected revision into an unpublished version-one article', async ({ page, browser }, info) => {
  const { url, stop } = await start(info, ['editor', 'publisher'])
  const guest = await browser.newContext()
  try {
    await login(page, url, 'editor')
    await compose(page, 'Original article', 'First version')
    await button(page, 'Tiêu đề phụ').click()
    await save(page)
    const api = url + '/api/v1/articles'
    const source = api + '/original-article'
    const first = await (await page.request.get(source)).json()
    await title(page).fill('New title')
    await body(page).fill('New body')
    await save(page)
    const unchanged = await (await page.request.get(source)).json()
    const original = first.revisions[0]
    const copy = { slug: 'original-copy', revision: original.id }
    const options = { headers: { Origin: url }, data: copy }
    expect((await guest.request.post(source + '/duplicate', options)).status()).toBe(401)
    expect((await page.request.post(api + '/missing/duplicate', options)).status()).toBe(404)
    await page.locator('.versions button').last().click()
    await check(preview(page).locator('h1')).toHaveText('Original article')
    await page.getByLabel('Đường dẫn bản sao').fill('original-article')
    await button(page, 'Nhân bản thành nháp').click()
    await check(page.getByRole('alert')).toContainText('Đường dẫn đã được dùng')
    await page.getByLabel('Đường dẫn bản sao').fill(copy.slug)
    await button(page, 'Nhân bản thành nháp').click()
    await check(page.getByRole('status')).toHaveText('Đã tạo bản nháp mới')
    await check(body(page).locator('h2')).toHaveText('First version')
    const duplicated = await (await page.request.get(api + '/' + copy.slug)).json()
    expect(duplicated.lock_version).toBe(1)
    expect(duplicated.published_revision_id).toBeNull()
    expect(duplicated.revisions).toHaveLength(1)
    expect(duplicated.revisions[0]).toMatchObject({
      title: original.title, body: original.body, blocks: original.blocks, author: 'editor',
    })
    expect((await guest.request.get(url + '/articles/' + copy.slug)).status()).toBe(404)
    expect(await (await page.request.get(source)).json()).toEqual(unchanged)
  } finally {
    await guest.close()
    await stop()
  }
})

test('operator can list and revoke all sessions without disclosing tokens', async ({ browser }, info) => {
  const { url, stop, db } = await start(info, ['editor', 'publisher'])
  const contexts = await Promise.all([browser.newContext(), browser.newContext(), browser.newContext()])
  try {
    const [first, second, other] = await Promise.all(contexts.map(context => context.newPage()))
    await login(first, url, 'editor')
    await login(second, url, 'editor')
    await login(other, url, 'publisher')
    const command = (action, username = 'editor') => JSON.parse(execFileSync(resolve(process.env.CMS_BIN),
      ['-db', db, 'user', action, '-username', username], { encoding: 'utf8', timeout: 30000 }))
    const sessions = command('sessions')
    expect(sessions).toEqual({ username: 'editor', count: 2, expires_at: [expect.any(Number), expect.any(Number)] })
    expect(sessions.expires_at.every(expiry => expiry > Date.now() / 1000)).toBe(true)
    expect(command('revoke-sessions')).toEqual({ username: 'editor', revoked: 2 })
    expect(command('sessions')).toEqual({ username: 'editor', count: 0, expires_at: [] })
    for (const page of [first, second]) {
      expect((await page.request.get(url + '/api/v1/auth/me')).status()).toBe(401)
    }
    expect((await other.request.get(url + '/api/v1/auth/me')).status()).toBe(200)
  } finally {
    await Promise.all(contexts.map(context => context.close()))
    await stop()
  }
})

test('review notes stay private and keep an annotated revision available', async ({ page, request }, info) => {
  const { url, db, stop } = await start(info, ['publisher'])
  const article = url + '/api/v1/articles/review-notes'
  const text = 'Private editorial note for the second revision.'
  try {
    await login(page, url, 'publisher')
    await compose(page, 'Review notes', 'Published text.')
    await save(page)
    await publish(page, 'Review notes')
    await body(page).fill('First unpublished revision.')
    await save(page)
    const current = await (await page.request.get(article)).json()
    const id = current.draft_revision_id
    const endpoint = article + '/revisions/' + id + '/notes'
    expect((await request.get(endpoint)).status()).toBe(401)
    expect((await page.request.post(endpoint, { data: { text } })).status()).toBe(403)
    expect((await page.request.post(endpoint, {
      headers: { Origin: url }, data: { text: 'ậ'.repeat(501) },
    })).status()).toBe(400)

    await page.getByLabel('Phiên bản để ghi chú').selectOption(String(id))
    await page.getByRole('textbox', { name: 'Ghi chú duyệt' }).fill(text)
    await button(page, 'Thêm ghi chú').click()
    await expect(page.getByText(text, { exact: true })).toBeVisible()
    const notes = await (await page.request.get(endpoint)).json()
    expect(notes).toMatchObject([{ author: 'publisher', text }])

    await expect(body(page)).toHaveAttribute('contenteditable', 'true')
    await body(page).fill('A later unpublished revision.')
    await save(page)
    const result = execFileSync(resolve(process.env.CMS_BIN),
      ['--db', db, 'revisions', 'prune', '--slug', 'review-notes', '--keep', '0', '--dry-run'],
      { encoding: 'utf8', timeout: 30000 })
    expect(JSON.parse(result)).not.toContain(id)
    expect(await (await page.request.get(endpoint)).json()).toHaveLength(1)

    for (const route of ['/articles/review-notes', '/sitemap.xml', '/api/v1/public/articles/review-notes']) {
      expect(await (await request.get(url + route)).text()).not.toContain(text)
    }
  } finally {
    await stop()
  }
})

test('SEO descriptions only reach public HTML after publishing the matching revision', async ({ page }, info) => {
  const { url, stop } = await start(info, ['publisher'])
  try {
    await login(page, url, 'publisher')
    await compose(page, 'SEO field', 'Fallback article text.')
    await save(page)
    await publish(page, 'SEO field')
    const publicPage = await page.context().newPage()
    const publicURL = url + '/articles/seo-field'
    const meta = publicPage.locator('meta[name="description"]')
    try {
      await publicPage.goto(publicURL)
      await expect(meta).toHaveAttribute('content', 'Fallback article text.')
      const description = 'Editor’s description "quoted" & <tag>'
      await page.getByLabel('Mô tả SEO').fill(description)
      await save(page)
      await publicPage.reload()
      await expect(meta).toHaveAttribute('content', 'Fallback article text.')

      const article = url + '/api/v1/articles/seo-field'
      const history = await (await page.request.get(article)).json()
      expect(history.revisions[0].meta_description).toBe(description)
      const invalid = await page.request.put(article + '/draft', {
        headers: { Origin: url },
        data: { title: 'SEO field', body: 'Fallback article text.', version: history.lock_version, meta_description: 'ậ'.repeat(161) },
      })
      expect(invalid.status()).toBe(400)
      expect(await (await page.request.get(article)).json()).toEqual(history)
      await publish(page, 'SEO field')
      await publicPage.reload()
      await expect(meta).toHaveAttribute('content', description)
      await expect(publicPage.locator('head tag')).toHaveCount(0)
    } finally {
      await publicPage.close()
    }
  } finally {
    await stop()
  }
})

test('featured articles are ordered first without revealing drafts or changing publication times', async ({ browser, page }, info) => {
  const { url, db, stop } = await start(info, ['publisher', 'editor'])
  const other = await browser.newPage()
  try {
    const cli = (...args) => execFileSync(resolve(process.env.CMS_BIN), ['--db', db, ...args], { timeout: 30000 })
    const text = info.outputPath('featured.txt')
    writeFileSync(text, 'Article for the homepage')
    for (const [slug, title] of [['old-feature', 'Older feature'], ['latest-feature', 'Latest feature'], ['private-feature', 'Private feature']]) {
      cli('draft', '--slug', slug, '--title', title, '--file', text)
    }
    cli('publish', '--slug', 'old-feature')
    cli('publish', '--slug', 'latest-feature')
    const connection = new DatabaseSync(db)
    try {
      connection.exec("UPDATE articles SET published_at = 1200 WHERE slug = 'latest-feature'; UPDATE articles SET published_at = 1000 WHERE slug = 'old-feature'")
      const ordered = async () => {
        const res = await page.request.get(url)
        return (await res.text()).match(/href="\/articles\/(?:old-feature|latest-feature|private-feature)"/g)
      }
      const newest = 'href="/articles/latest-feature"'
      const older = 'href="/articles/old-feature"'
      expect(await ordered()).toEqual([newest, older])

      await login(other, url, 'editor')
      const denied = await other.request.put(url + '/api/v1/articles/old-feature/featured', {
        headers: { Origin: url }, data: { featured: true },
      })
      expect(denied.status()).toBe(403)
      await login(page, url, 'publisher')
      await open(page, 'Older feature')
      await button(page, 'Ghim trên trang chủ').click()
      await expect(button(page, 'Bỏ ghim trên trang chủ')).toBeVisible()
      expect(await ordered()).toEqual([older, newest])
      expect(connection.prepare("SELECT published_at FROM articles WHERE slug = 'old-feature'").get().published_at).toBe(1000)

      const privateFeature = await page.request.put(url + '/api/v1/articles/private-feature/featured', {
        headers: { Origin: url }, data: { featured: true },
      })
      expect(privateFeature.status()).toBe(204)
      expect(await ordered()).toEqual([older, newest])
      await button(page, 'Bỏ ghim trên trang chủ').click()
      await expect(button(page, 'Ghim trên trang chủ')).toBeVisible()
      expect(await ordered()).toEqual([newest, older])
    } finally {
      connection.close()
    }
  } finally {
    await other.close()
    await stop()
  }
})

test('public page template override falls back and checks the configured file', async ({ request }, info) => {
  mkdirSync(info.outputDir, { recursive: true })
  const directory = info.outputPath('templates')
  mkdirSync(directory)
  const page = resolve(directory, 'page.html')
  const options = ['--templates-dir', directory]
  const fallback = await start(info, [], options)
  try {
    const response = await request.get(fallback.url)
    expect(response.status()).toBe(200)
    expect(await response.text()).toContain('<html')
  } finally {
    await fallback.stop()
  }

  writeFileSync(page, '<!doctype html><title>Local layout</title><p>Public template fixture</p>')
  const custom = await start(info, [], options)
  try {
    expect(await (await request.get(custom.url)).text()).toContain('Public template fixture')
    expect(await (await request.get(custom.url + '/admin/')).text()).not.toContain('Public template fixture')
  } finally {
    await custom.stop()
  }

  const invalidStart = () => spawnSync(resolve(process.env.CMS_BIN),
    ['--db', info.outputPath('test.db'), 'serve', '--addr', '127.0.0.1:0', ...options],
    { encoding: 'utf8', timeout: 3000 })
  writeFileSync(page, '{{')
  const malformed = invalidStart()
  expect(malformed.status).toBe(1)
  expect(malformed.stderr).toContain('parse public template page.html')

  rmSync(page)
  const outside = info.outputPath('outside.html')
  writeFileSync(outside, 'Outside fixture')
  symlinkSync(outside, page)
  const linked = invalidStart()
  expect(linked.status).toBe(1)
  expect(linked.stderr).toContain('public template page.html must be a regular file')
})

test('public routes preserve GET metadata on HEAD and reject unsupported methods without writing', async ({ request }, info) => {
  const { url, stop, db } = await start(info, [])
  const text = info.outputPath('article.txt')
  writeFileSync(text, 'Visible published text.')
  const bin = resolve(process.env.CMS_BIN)
  const run = (...args) => execFileSync(bin, ['--db', db, ...args], { timeout: 30000 })
  let connection
  try {
    run('draft', '--slug', 'public-methods', '--title', 'Public methods', '--file', text)
    run('publish', '--slug', 'public-methods')
    run('draft', '--slug', 'private-methods', '--title', 'Private methods', '--file', text)
    connection = new DatabaseSync(db, { readOnly: true })
    const snapshot = () => [
      connection.prepare('SELECT * FROM articles ORDER BY id').all(),
      connection.prepare('SELECT * FROM article_revisions ORDER BY id').all(),
      connection.prepare('SELECT * FROM publication_events ORDER BY id').all(),
      connection.prepare('SELECT * FROM publication_jobs ORDER BY id').all(),
    ]
    const before = snapshot()
    for (const [route, status] of [
      ['/', 200],
      ['/sitemap.xml', 200],
      ['/articles/public-methods', 200],
      ['/articles/private-methods', 404],
      ['/articles/missing', 404],
      ['/api/v1/public/articles', 200],
      ['/api/v1/public/articles/public-methods', 200],
      ['/api/v1/public/articles/private-methods', 404],
      ['/api/v1/public/articles/missing', 404],
    ]) {
      const get = await request.get(url + route)
      const head = await request.head(url + route)
      expect(get.status(), route).toBe(status)
      expect(head.status(), route).toBe(status)
      expect((await head.body()).length, route).toBe(0)
      for (const name of ['content-type', 'content-length', 'cache-control', 'etag', 'x-content-type-options']) {
        expect(head.headers()[name], route + ' ' + name).toBe(get.headers()[name])
      }
      for (const method of ['POST', 'PUT', 'DELETE']) {
        const rejected = await request.fetch(url + route, { method })
        expect(rejected.status(), method + ' ' + route).toBe(405)
        expect(rejected.headers().allow?.split(/,\s*/).sort()).toEqual(['GET', 'HEAD'])
      }
    }
    expect(snapshot()).toEqual(before)
  } finally {
    connection?.close()
    await stop()
  }
})

test('revision pruning previews candidates and preserves audited and current revisions', async ({ page }, info) => {
  const { url, stop, db } = await start(info, ['publisher'])
  try {
    await login(page, url, 'publisher')
    await compose(page, 'Prune history', 'Text one')
    await save(page)
    await publish(page, 'Prune history')
    const api = url + '/api/v1/articles/prune-history'
    const first = await (await page.request.get(api)).json()
    await body(page).fill('Old unpublished text')
    await save(page)
    const older = await (await page.request.get(api)).json()
    await body(page).fill('Current unpublished text')
    await save(page)
    const before = await (await page.request.get(api)).json()
    const options = ['-db', db, 'revisions', 'prune', '-slug', 'prune-history', '-keep', '1']
    const prune = (...flags) => JSON.parse(execFileSync(resolve(process.env.CMS_BIN), [...options, ...flags],
      { encoding: 'utf8', timeout: 30000 }))
    expect(prune('--dry-run')).toEqual([older.draft_revision_id])
    expect(await (await page.request.get(api)).json()).toEqual(before)
    expect(prune()).toEqual([older.draft_revision_id])
    const history = await (await page.request.get(api)).json()
    expect(history.revisions.map(revision => revision.id)).toEqual([before.draft_revision_id, first.draft_revision_id])
    expect(history.lock_version).toBe(before.lock_version)
    expect(await (await page.request.get(url + '/articles/prune-history')).text()).toContain('Text one')
    expect(prune('--dry-run')).toEqual([])
  } finally {
    await stop()
  }
})

test('Prometheus metrics use an opt-in loopback listener and bounded labels', async ({ request }, info) => {
  const { url, stop, log } = await start(info, [], ['-metrics-addr', '127.0.0.1:0'])
  try {
    await expect.poll(log).toContain('Serving metrics at ')
    const match = log().match(/Serving metrics at (http:\/\/127\.0\.0\.1:\d+)/)
    expect(match).not.toBeNull()
    const metrics = match[1] + '/metrics'
    expect((await request.get(url + '/metrics')).status()).toBe(404)
    expect((await request.get(url + '/articles/private-test-slug')).status()).toBe(404)
    expect((await request.get(url + '/')).status()).toBe(200)
    expect((await request.get(match[1] + '/')).status()).toBe(404)
    const response = await request.get(metrics)
    expect(response.headers()['content-type']).toContain('version=0.0.4')
    const data = await response.text()
    expect(data).toMatch(/hnam_cms_http_requests_total\{status_class="2xx"\} 1/)
    expect(data).toMatch(/hnam_cms_http_requests_total\{status_class="4xx"\} 2/)
    expect(data).toContain('hnam_cms_http_request_duration_seconds_count 3')
    expect(data).toContain('hnam_cms_sqlite_errors_total 0')
    expect(data).not.toContain('private-test-slug')
  } finally {
    await stop()
  }
})

test('static export is deterministic and excludes pending and withdrawn content', async ({ page }, info) => {
  const { url, stop, db } = await start(info, ['publisher'])
  try {
    await login(page, url, 'publisher')
    await compose(page, 'Static article', 'Public body.')
    await save(page)
    await publish(page, 'Static article')
    await body(page).fill('Unpublished changes.')
    await save(page)
    await button(page, 'Bài viết').click()
    await compose(page, 'Private article', 'Draft only.')
    await save(page)
    const output = info.outputPath('export')
    const cli = (destination) => execFileSync(resolve(process.env.CMS_BIN),
      ['-db', db, 'export-static', '-out', destination, '-origin', 'https://example.org'],
      { encoding: 'utf8', timeout: 30000 })
    const { readFileSync, existsSync, symlinkSync, writeFileSync } = await import('node:fs')
    const article = output + '/articles/static-article/index.html'
    cli(output)
    const files = [output + '/index.html', article, output + '/sitemap.xml']
    const first = files.map(file => readFileSync(file, 'utf8'))
    expect(first[1]).toContain('Public body.')
    expect(first[1]).not.toContain('Unpublished changes.')
    expect(first[2]).toContain('https://example.org/articles/static-article/')
    expect(first.join('')).not.toContain('Private article')
    expect(existsSync(output + '/articles/private-article')).toBe(false)
    cli(output)
    expect(files.map(file => readFileSync(file, 'utf8'))).toEqual(first)
    const link = info.outputPath('linked-export')
    symlinkSync(output, link, 'dir')
    expect(() => cli(link)).toThrow()
    writeFileSync(output + '/untracked.txt', 'Keep me')
    expect(() => cli(output)).toThrow()
    expect(readFileSync(output + '/untracked.txt', 'utf8')).toBe('Keep me')
    const { unlinkSync } = await import('node:fs')
    unlinkSync(output + '/untracked.txt')
    const endpoint = url + '/api/v1/articles/static-article'
    const history = await (await page.request.get(endpoint)).json()
    const response = await page.request.post(endpoint + '/unpublish', {
      headers: { Origin: url },
      data: { revision: history.published_revision_id, version: history.lock_version },
    })
    expect(response.status()).toBe(204)
    cli(output)
    expect(existsSync(article)).toBe(false)
    expect(readFileSync(output + '/sitemap.xml', 'utf8')).not.toContain('static-article')
  } finally {
    await stop()
  }
})

test('publisher schedules a reviewed revision and cancels it from the article', async ({ page }, info) => {
  const { url, stop } = await start(info, ['publisher'])
  try {
    await login(page, url, 'publisher')
    await compose(page, 'Lịch xuất bản', 'Nội dung chờ xuất bản.')
    await save(page)
    await button(page, 'Xem trước').click()
    await check(preview(page).locator('h1')).toHaveText('Lịch xuất bản')
    const date = await page.evaluate(() => {
      const future = new Date(Date.now() + 3600000)
      return new Date(future.getTime() - future.getTimezoneOffset() * 60000).toISOString().slice(0, 16)
    })
    await page.getByLabel(/Thời điểm xuất bản/).fill(date)
    await button(page, 'Lên lịch xuất bản').click()
    await check(page.getByRole('status')).toHaveText('Đã lưu lịch xuất bản')
    expect((await page.request.get(url + '/articles/lich-xuat-ban')).status()).toBe(404)
    await button(page, 'Hủy lịch xuất bản').click()
    await check(page.getByRole('status')).toHaveText('Đã hủy lịch xuất bản')
  } finally {
    await stop()
  }
})

test('publisher creates, previews and publishes using only the keyboard', async ({ page }, info) => {
  const { url, stop } = await start(info, ['publisher'])
  const focusByTab = async (target) => {
    await check(target).toBeVisible()
    for (let count = 0; count < 32; count++) {
      if (await target.evaluate(element => element === document.activeElement)) return
      await page.keyboard.press('Tab')
    }
    await check(target).toBeFocused()
  }
  const activate = async (name) => {
    await focusByTab(button(page, name))
    await page.keyboard.press('Enter')
  }
  const type = async (target, text) => {
    await focusByTab(target)
    await page.keyboard.insertText(text)
  }

  try {
    await page.goto(url + '/admin/')
    await check(page.getByRole('main')).toHaveCount(1)
    await type(page.getByLabel('Tên đăng nhập', { exact: true }), 'publisher')
    await type(page.getByLabel('Mật khẩu', { exact: true }), password)
    await activate('Đăng nhập')
    await activate('Viết bài')
    await check(page.getByRole('main')).toHaveCount(1)
    const heading = 'Keyboard-only article'
    await type(title(page), heading)
    await type(body(page), 'Draft text entered by keyboard.')
    await activate('Lưu nháp')
    await check(page.getByRole('status')).toHaveText('Đã lưu nháp')
    const publicURL = url + '/articles/keyboard-only-article'
    expect((await page.request.get(publicURL)).status()).toBe(404)

    await activate('Xem trước')
    await check(page.getByRole('dialog', { name: /Xem trước/ })).toBeVisible()
    await check(preview(page).getByRole('heading', { name: heading })).toBeVisible()
    await page.keyboard.press('Escape')
    await check(page.getByRole('dialog', { name: /Xem trước/ })).toHaveCount(0)
    await activate('Xuất bản')
    await activate('Xác nhận xuất bản')
    await check(page.getByRole('status')).toHaveText('Đã xuất bản')

    expect((await page.goto(publicURL)).status()).toBe(200)
    await check(page.getByRole('main')).toHaveCount(1)
    await check(page.getByRole('heading', { name: heading })).toBeVisible()
    await focusByTab(page.getByRole('link', { name: 'Tất cả bài viết' }))
    await page.keyboard.press('Enter')
    await check(page.getByRole('main')).toHaveCount(1)
    await check(page.getByRole('main').getByRole('link', { name: heading })).toBeVisible()
  } finally {
    await stop()
  }
})

test('editorial handoff, stale approvals, isolation and logout', async ({ browser }, info) => {
  const { url, stop } = await start(info, ['editor', 'publisher', 'administrator'])
  const pages = []
  const errors = []
  try {
    for (let i = 0; i < 4; i++) {
      const page = await browser.newPage({ viewport: { width: 1366, height: 850 } })
      page.on('pageerror', (error) => errors.push(error.message))
      pages.push(page)
    }
    const [editor, publisher, admin, guest] = pages
    const api = url + '/api/v1/articles'
    const post = api + '/ben-song'
    const publicPost = url + '/articles/ben-song'
    const mutation = { headers: { Origin: url } }
    await editor.goto(url + '/admin')
    await check(button(editor, 'Đăng nhập')).toBeVisible()
    await shot(editor, info, 'login')
    await button(editor, 'EN').click()
    await check(button(editor, 'Sign in')).toBeVisible()
    await button(editor, 'VI').click()
    await login(editor, url, 'editor', true)
    await button(editor, 'EN').click()
    await check(button(editor, 'New article')).toBeVisible()
    await button(editor, 'VI').click()
    await compose(editor, 'Bến sông', 'Bản đầu tiên.')
    await button(editor, 'Lưu và xem trước').click()
    await check(preview(editor).locator('article')).toContainText('Bản đầu tiên.')
    await button(editor, 'Đóng').click()
    await check(button(editor, 'Xuất bản')).toHaveCount(0)
    const first = await (await editor.request.get(post)).json()
    const rev = first.draft_revision_id
    expect(first.revisions[0].author).toBe('editor')
    expect(
      (
        await editor.request.post(post + '/publish', {
          ...mutation,
          data: { version: first.lock_version, revision: rev },
        })
      ).status(),
    ).toBe(403)
    for (const path of [api, post, post + '/preview/' + rev]) {
      const res = await guest.request.get(path)
      expect(res.status()).toBe(401)
      expect(res.headers()['cache-control']).toBe('no-store')
    }
    expect((await guest.goto(publicPost)).status()).toBe(404)
    await guest.goto(url)
    await check(guest.locator('main')).not.toContainText('Bến sông')
    await editor.reload()
    await compose(editor, 'Bến sông', 'Nội dung khác.')
    await button(editor, 'Lưu nháp').click()
    await check(editor.getByRole('alert')).toContainText('đã được dùng')
    await check(body(editor)).toHaveText('Nội dung khác.')
    editor.once('dialog', (dialog) => dialog.accept())
    await button(editor, 'Bài viết').click()
    await check(editor.locator('.story')).toHaveCount(1)
    await login(publisher, url, 'publisher')
    await publisher.locator('.story').filter({ hasText: 'Bến sông' }).click()
    await publish(publisher, 'Bến sông')
    await guest.goto(publicPost)
    await check(guest.locator('article')).toContainText('Bản đầu tiên.')
    await editor.reload()
    await editor.locator('.story').click()
    await title(editor).fill('Bến sông mùa hạ')
    await body(editor).fill('Gió về từ bãi bồi.')
    await save(editor)
    await open(editor, 'Bến sông mùa hạ')
    await check(body(editor)).toHaveText('Gió về từ bãi bồi.')
    await check(editor.locator('.versions button')).toHaveCount(2)
    await check(editor.locator('.versions button').first()).toContainText('editor')
    await check(editor.locator('.versions small').first()).not.toHaveText('—')
    await shot(editor, info, 'editor')
    await button(editor, 'Xem trước').click()
    await check(preview(editor).locator('h1')).toHaveText('Bến sông mùa hạ')
    await check(preview(editor).locator('article')).toContainText('Gió về từ bãi bồi.')
    await check(button(editor, 'Xác nhận xuất bản')).toHaveCount(0)
    await shot(editor, info, 'preview')
    await button(editor, 'Đóng').click()
    await editor.locator('.versions button').last().click()
    await check(preview(editor).locator('article')).toContainText('Bản đầu tiên.')
    await button(editor, 'Đóng').click()
    const stillOriginal = async () => {
      await guest.goto(url)
      await check(guest.locator('main a')).toHaveText('Bến sông')
      await guest.goto(publicPost)
      await check(guest.locator('article h1')).toHaveText('Bến sông')
      await check(guest.locator('article')).toContainText('Bản đầu tiên.')
      await check(guest.locator('article')).not.toContainText('Gió về')
    }
    await stillOriginal()
    await open(publisher, 'Bến sông mùa hạ')
    await button(publisher, 'Xuất bản').click()
    await check(preview(publisher).locator('h1')).toHaveText('Bến sông mùa hạ')
    await title(editor).fill('Ngày hè bên sông')
    await body(editor).fill('Gió về từ bãi bồi xanh.')
    await save(editor)
    const response = publisher.waitForResponse(post + '/publish')
    await button(publisher, 'Xác nhận xuất bản').click()
    expect((await response).status()).toBe(409)
    await check(publisher.getByRole('alert')).toContainText('Bài đã thay đổi')
    await stillOriginal()
    await button(publisher, 'Tải bản mới').click()
    await publish(publisher, 'Ngày hè bên sông')
    await guest.goto(url)
    await check(guest.locator('main a')).toHaveText('Ngày hè bên sông')
    await guest.goto(publicPost)
    await check(guest.locator('article h1')).toHaveText('Ngày hè bên sông')
    await check(guest.locator('article')).toContainText('Gió về từ bãi bồi xanh.')
    await login(admin, url, 'administrator')
    await admin.locator('.story').click()
    await title(admin).fill('Ngày hè mới')
    await save(admin)
    await title(editor).fill('Sửa từ phiên cũ')
    await button(editor, 'Lưu nháp').click()
    await check(editor.getByRole('alert')).toContainText('Bài đã thay đổi')
    await check(title(editor)).toHaveValue('Sửa từ phiên cũ')
    await publish(admin, 'Ngày hè mới')
    await guest.reload()
    await check(guest.locator('article h1')).toHaveText('Ngày hè mới')
    const cookies = await admin.context().cookies()
    await button(admin, 'Đăng xuất').click()
    await check(button(admin, 'Đăng nhập')).toBeVisible()
    await admin.context().addCookies(cookies)
    expect((await admin.request.get(post)).status()).toBe(401)
    expect(errors).toEqual([])
  } finally {
    await Promise.all(pages.map((p) => p.close()))
    await stop()
  }
})

test('mobile editing, formatting, exact preview and safe public rendering', async ({ browser }, info) => {
  const { url, stop } = await start(info, ['editor', 'publisher'])
  const page = await browser.newPage({
    viewport: { width: 390, height: 844 },
    isMobile: true,
    hasTouch: true,
  })
  const publisher = await browser.newPage()
  try {
    await login(page, url, 'editor')
    await compose(page, 'Chuyện tháng sáu', 'Tiếng Việt')
    const keyboard = page.keyboard
    await button(page, 'Tiêu đề phụ').click()
    await body(page).press('End')
    await keyboard.press('Enter')
    await keyboard.insertText('Đậm')
    await keyboard.press('Shift+Home')
    await button(page, 'In đậm').click()
    await check(body(page)).toBeFocused()
    await keyboard.press('End')
    await keyboard.press('Enter')
    await keyboard.insertText('Tham khảo')
    await keyboard.press('Shift+Home')
    await button(page, 'Liên kết').click()
    await page.getByLabel('Địa chỉ liên kết').fill('/articles/reference?a=1&b=2')
    await button(page, 'Áp dụng').click()
    await keyboard.press('Enter')
    await check(body(page).locator('a')).toHaveText('Tham khảo')
    await keyboard.insertText('Mục <em>một</em>')
    await button(page, 'Danh sách').click()
    await save(page)
    await open(page, 'Chuyện tháng sáu')
    await check(body(page).locator('h2')).toHaveText('Tiếng Việt')
    await check(body(page).locator('a')).toHaveText('Tham khảo')
    await check(body(page).locator('strong').first()).toHaveText('Đậm')
    await check(body(page).locator('li')).toContainText('Mục <em>một</em>')
    await check(body(page).locator('a').first()).toHaveAttribute(
      'href',
      '/articles/reference?a=1&b=2',
    )
    const noOverflow = async () =>
      expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(true)
    await noOverflow()
    await shot(page, info, 'mobile')
    await button(page, 'Xem trước').click()
    const formatted = async (frame) => {
      const article = frame.locator('article')
      await check(article.locator('h2')).toHaveText('Tiếng Việt')
      await check(article.locator('strong').first()).toHaveText('Đậm')
      await check(article.locator('li')).toHaveText('Mục <em>một</em>')
      await check(article.locator('em')).toHaveCount(0)
      await check(article.locator('a').first()).toHaveAttribute(
        'href',
        '/articles/reference?a=1&b=2',
      )
    }
    await formatted(preview(page))
    await noOverflow()
    await shot(page, info, 'mobile-preview')
    await login(publisher, url, 'publisher')
    await publisher.locator('.story').click()
    await publish(publisher, 'Chuyện tháng sáu')
    await page.goto(url + '/articles/chuyen-thang-sau')
    await formatted(page)
    const api = url + '/api/v1/articles'
    for (const block of [
      { kind: 'unknown', runs: [{ text: 'one' }] },
      { kind: 'paragraph', runs: [{ text: 'one', href: 'javascript:invalid' }] },
      { kind: 'paragraph', runs: [{ text: 'two' }] },
    ]) {
      const res = await page.request.post(api, {
        headers: { Origin: url },
        data: { slug: 'invalid', title: 'Invalid', body: 'one', blocks: [block] },
      })
      expect(res.status()).toBe(400)
    }
  } finally {
    await page.close()
    await publisher.close()
    await stop()
  }
})

test('unpublish the reviewed live revision and keep the newer draft', async ({ browser }, info) => {
  const { url, stop } = await start(info, ['editor', 'publisher'])
  const page = await browser.newPage({ viewport: { width: 390, height: 844 } })
  const editor = await browser.newPage()
  const guest = await browser.newPage()
  const endpoint = url + '/api/v1/articles/ben-song'
  const live = url + '/articles/ben-song'
  const withdraw = button(page, 'Ngừng xuất bản')
  const approve = button(page, 'Xác nhận ngừng xuất bản')
  const history = async () => (await page.request.get(endpoint)).json()
  try {
    await login(page, url, 'publisher')
    await compose(page, 'Bến sông', 'Bài hiện tại.')
    await save(page)
    await check(withdraw).toHaveCount(0)
    await publish(page, 'Bến sông')
    await withdraw.click()
    await button(page, 'Hủy').click()
    expect((await guest.goto(live)).status()).toBe(200)
    await withdraw.click()
    await login(editor, url, 'editor')
    await editor.locator('.story').click()
    await check(title(editor)).toHaveValue('Bến sông')
    await check(button(editor, 'Ngừng xuất bản')).toHaveCount(0)
    await title(editor).fill('Bến mới')
    await body(editor).fill('Bản sửa riêng tư.')
    await save(editor)
    const before = await history()
    const mutation = {
      headers: { Origin: url },
      data: { revision: before.published_revision_id, version: before.lock_version },
    }
    const path = endpoint + '/unpublish'
    expect((await editor.request.post(path, mutation)).status()).toBe(403)
    const stale = page.waitForResponse(path)
    await approve.click()
    expect((await stale).status()).toBe(409)
    await button(page, 'Tải bản mới').click()
    await check(title(page)).toHaveValue('Bến mới')
    await guest.reload()
    await check(guest.locator('article h1')).toHaveText('Bến sông')
    await withdraw.click()
    await check(page.getByRole('dialog').locator('strong')).toHaveText('Bến sông')
    await page.screenshot({ path: info.outputPath('unpublish.png') })
    await approve.click()
    await check(page.getByRole('status')).toHaveText('Đã ngừng xuất bản')
    await check(body(page)).toHaveText('Bản sửa riêng tư.')
    await check(withdraw).toHaveCount(0)
    expect((await guest.goto(live)).status()).toBe(404)
    await guest.goto(url)
    await check(guest.locator('main a')).toHaveCount(0)
    expect((await page.request.post(path, mutation)).status()).toBe(204)
    const after = await history()
    expect(after.revisions).toEqual(before.revisions)
    expect(after.lock_version).toBe(before.lock_version + 1)
    expect(after.draft_revision_id).toBe(before.draft_revision_id)
    expect(after.published_revision_id).toBeFalsy()
    await publish(page, 'Bến mới')
    expect((await page.request.post(path, mutation)).status()).toBe(409)
    await guest.goto(live)
    await check(guest.locator('article h1')).toHaveText('Bến mới')
  } finally {
    await Promise.all([page.close(), editor.close(), guest.close()])
    await stop()
  }
})

test('compare saved revisions without editing or publishing', async ({ page }, info) => {
  const { url, stop } = await start(info, ['editor'])
  const api = url + '/api/v1/articles'
  const path = api + '/ven-song'
  const headers = { Origin: url }
  const history = async () => (await page.request.get(path)).json()
  const compare = button(page, 'So sánh phiên bản')
  const dialog = page.getByRole('dialog', { name: 'So sánh phiên bản' })
  try {
    await login(page, url, 'editor')
    const original = ['Chiều bên sông', 'Lối cũ qua vườn.', 'Thuyền vừa cập bến.', 'Bản tin', 'Hẹn gặp lại.']
    const next = ['Chiều bên sông', 'Thuyền vừa cập bến.', 'Bản tin', 'Hẹn gặp vào thứ bảy.', 'Bến mở cửa lúc 8 giờ.']
    const oldTitle = 'Ven sông'
    const newTitle = 'Một chiều ven sông'
    const data = { slug: 'ven-song', title: oldTitle, body: original.join('\n') }
    expect((await page.request.post(api, { headers, data })).status()).toBe(201)
    await open(page, oldTitle)
    await check(compare).toHaveCount(0)
    const blocks = next.map((text) => ({
      kind: 'paragraph',
      runs: [{ text, bold: text === 'Bản tin', href: text === 'Bản tin' ? 'https://example.org/news' : '' }],
    }))
    const rich = { title: newTitle, body: next.join('\n'), blocks }
    for (const version of [1, 2]) {
      expect((await page.request.put(path + '/draft', { headers, data: { ...rich, version } })).status()).toBe(204)
    }
    const before = await history()
    const [latest, middle, first] = before.revisions
    await open(page, newTitle)
    await title(page).fill('Tiêu đề chưa lưu')
    await compare.click()
    await check(dialog.getByText('Hai phiên bản có cùng nội dung.')).toBeVisible()
    const from = dialog.getByLabel('Từ phiên bản')
    const to = dialog.getByLabel('Đến phiên bản')
    await check(from).toHaveValue(String(middle.id))
    await check(to).toHaveValue(String(latest.id))
    await from.selectOption(String(first.id))
    await check(dialog.locator('.removed')).toContainText('Lối cũ qua vườn.')
    await check(dialog.locator('.added')).toContainText('Bến mở cửa lúc 8 giờ.')
    await check(dialog.locator('.changed').first()).toContainText(oldTitle)
    await check(dialog.locator('.changed').last()).toContainText('Hẹn gặp vào thứ bảy.')
    await check(dialog.getByText('Định dạng')).toBeVisible()
    await check(dialog.locator('.link-text')).toContainText('https://example.org/news')
    await check(dialog.locator('a')).toHaveCount(0)
    await check(dialog.getByText('Thuyền vừa cập bến.')).toHaveCount(0)
    await page.screenshot({ path: info.outputPath('compare.png') })
    await dialog.getByRole('checkbox').check()
    await check(dialog.getByText('Thuyền vừa cập bến.')).toHaveCount(2)
    await button(page, 'Đảo thứ tự').click()
    await check(dialog.locator('.added')).toContainText('Lối cũ qua vườn.')
    await check(dialog.locator('.removed')).toContainText('Bến mở cửa lúc 8 giờ.')
    await page.setViewportSize({ width: 390, height: 844 })
    await dialog.getByRole('checkbox').uncheck()
    await check(dialog.getByRole('button', { name: 'Đóng' })).toBeInViewport()
    expect(await dialog.evaluate((el) => el.scrollWidth <= el.clientWidth)).toBe(true)
    await page.screenshot({ path: info.outputPath('compare-mobile.png') })
    await page.keyboard.press('Escape')
    await check(dialog).toHaveCount(0)
    await check(title(page)).toHaveValue('Tiêu đề chưa lưu')
    expect(await history()).toEqual(before)
    expect((await page.request.get(url + '/articles/ven-song')).status()).toBe(404)
  } finally {
    await stop()
  }
})

test('restore history as a new draft without changing the live article', async ({ page, request }, info) => {
  const { url, stop } = await start(info, ['editor', 'publisher'])
  const api = url + '/api/v1/articles'
  const article = api + '/ben-song'
  const headers = { Origin: url }
  const history = async () => (await page.request.get(article)).json()
  const restore = button(page, 'Khôi phục thành nháp')
  const previous = page.locator('.versions button').last()
  const live = async () => {
    const response = await request.get(url + '/articles/ben-song')
    expect(response.status()).toBe(200)
    const text = await response.text()
    expect(text).toContain('Bến sông hôm nay')
    expect(text).not.toContain('Mùa nước nổi')
  }
  try {
    await login(page, url, 'publisher')
    const data = {
      slug: 'ben-song',
      title: 'Bến sông',
      body: 'Mùa nước nổi\nBản tin cũ',
      blocks: [
        { kind: 'heading', runs: [{ text: 'Mùa nước nổi' }] },
        { kind: 'paragraph', runs: [{ text: 'Bản tin cũ', bold: true, href: 'https://example.org/' }] },
      ],
    }
    expect((await page.request.post(api, { headers, data })).status()).toBe(201)
    const first = (await history()).revisions[0]
    const update = (version, title) =>
      page.request.put(article + '/draft', { headers, data: { title, body: 'Bản tin mới', version } })
    expect((await update(1, 'Bến sông hôm nay')).status()).toBe(204)
    const current = await history()
    expect((await page.request.post(article + '/publish', {
      headers,
      data: { revision: current.draft_revision_id, version: current.lock_version },
    })).status()).toBe(204)
    await live()
    await button(page, 'Đăng xuất').click()
    await login(page, url, 'editor')
    await page.locator('.story').click()
    await previous.click()
    await check(preview(page).locator('article h2')).toHaveText('Mùa nước nổi')
    await check(restore).toBeEnabled()
    await check(button(page, 'Xác nhận xuất bản')).toHaveCount(0)
    await shot(page, info, 'restore')
    // Another writer saves between viewing the revision and attempting the restore.
    expect((await update(current.lock_version, 'Bến sông ngày mai')).status()).toBe(204)
    await restore.click()
    await check(page.getByRole('alert')).toContainText('Bài đã thay đổi')
    await button(page, 'Tải bản mới').click()
    await check(title(page)).toHaveValue('Bến sông ngày mai')
    await title(page).fill('Ghi chú chưa lưu')
    await previous.click()
    await check(restore).toBeDisabled()
    await button(page, 'Đóng').click()
    await check(title(page)).toHaveValue('Ghi chú chưa lưu')
    await save(page)
    const before = await history()
    await page.setViewportSize({ width: 390, height: 844 })
    await previous.click()
    await check(restore).toBeInViewport({ ratio: 1 })
    await check(preview(page).locator('article h2')).toHaveText('Mùa nước nổi')
    await page.screenshot({ path: info.outputPath('restore-mobile.png') })
    await restore.click()
    await check(page.getByRole('status')).toContainText('Đã tạo bản nháp từ #' + first.id)
    await check(title(page)).toHaveValue(first.title)
    await check(body(page).locator('h2')).toHaveText('Mùa nước nổi')
    await check(body(page).locator('a')).toHaveAttribute('href', 'https://example.org/')
    const after = await history()
    expect(after.lock_version).toBe(before.lock_version + 1)
    expect(after.published_revision_id).toBe(current.draft_revision_id)
    expect(after.revisions.slice(1)).toEqual(before.revisions)
    const restored = after.revisions[0]
    expect(restored.id).toBe(after.draft_revision_id)
    expect(restored.id).not.toBe(first.id)
    expect(restored).toMatchObject({ title: first.title, body: first.body, blocks: first.blocks, author: 'editor' })
    await live()
    await page.locator('.versions button').first().click()
    await check(preview(page).locator('article h2')).toHaveText('Mùa nước nổi')
    await check(restore).toHaveCount(0)
    await button(page, 'Đóng').click()
    await button(page, 'EN').click()
    const plain = before.revisions.find((rev) => rev.title === 'Bến sông ngày mai')
    await page.locator('.versions button').filter({ hasText: '#' + plain.id + ' ·' }).click()
    await button(page, 'Restore as draft').click()
    await check(page.getByRole('status')).toHaveText('Draft created from #' + plain.id)
    const last = await history()
    expect(last.revisions[0]).toMatchObject({ title: plain.title, body: plain.body, blocks: null })
    expect(last.revisions.slice(1)).toEqual(after.revisions)
    expect(last.published_revision_id).toBe(current.draft_revision_id)
    await live()
  } finally {
    await stop()
  }
})

test('article list, status filters, literal search and pagination', async ({ page }, info) => {
  const { url, stop } = await start(info, ['publisher'])
  try {
    await login(page, url, 'publisher')
    const api = url + '/api/v1/articles'
    const headers = { Origin: url }
    const search = page.getByRole('searchbox')
    for (let i = 0; i < 14; i++) {
      const data = {
        slug: 'post-' + i,
        title: (i === 0 ? 'Bài khác' : 'Đà Lạt %_') + ' ' + i,
        body: 'Text ' + i,
      }
      expect((await page.request.post(api, { headers, data })).status()).toBe(201)
    }
    for (const i of [1, 2]) {
      const path = api + '/post-' + i
      const item = await (await page.request.get(path)).json()
      const data = { version: item.lock_version, revision: item.draft_revision_id }
      expect((await page.request.post(path + '/publish', { headers, data })).status()).toBe(204)
      if (i === 2)
        expect(
          (
            await page.request.put(path + '/draft', {
              headers,
              data: { title: 'Bài đã sửa', body: 'New', version: 1 },
            })
          ).status(),
        ).toBe(204)
      expect((await page.request.get(api + '/post-0/preview/' + data.revision)).status()).toBe(404)
      const previewResponse = await page.request.get(path + '/preview/' + data.revision)
      expect(previewResponse.headers()['cache-control']).toBe('no-store')
    }
    await page.reload()
    const items = page.locator('.story')
    await check(items).toHaveCount(10)
    await check(items.first()).toContainText('Bài đã sửa')
    await shot(page, info, 'list')
    await button(page, 'Có bản sửa').click()
    await check(items).toHaveCount(1)
    await check(items).toContainText('Bài đã sửa')
    await button(page, 'Đã xuất bản').click()
    await check(items).toContainText('Đà Lạt %_ 1')
    await button(page, 'Bản nháp').click()
    await check(items).toHaveCount(10)
    await search.fill('Đà Lạt %_')
    await search.press('Enter')
    await check(page.locator('h1 small')).toHaveText('11')
    await button(page, 'Sau').click()
    await check(items).toHaveCount(1)
    await check(items).toContainText('Đà Lạt %_ 3')
    await check(search).toHaveValue('Đà Lạt %_')
    await check(button(page, 'Bản nháp')).toHaveAttribute('aria-pressed', 'true')
    await button(page, 'Trước').click()
    await check(items.first()).toContainText('Đà Lạt %_ 13')
    await search.fill('missing')
    await search.press('Enter')
    await check(items).toHaveCount(0)
    await search.fill('   ')
    await search.press('Enter')
    await check(page.locator('h1 small')).toHaveText('12')
  } finally {
    await stop()
  }
})

test('login throttling keeps separate proxy-forwarded client addresses when configured', async ({ request }, info) => {
  const { url, stop } = await start(info, ['editor'], ['--trusted-proxy', '127.0.0.1/32'])
  try {
    const login = (address, suppliedPassword) => request.post(url + '/api/v1/auth/login', {
      headers: { Origin: url, 'X-Forwarded-For': address },
      data: { username: 'editor', password: suppliedPassword },
    })
    for (let i = 0; i < 5; i++) {
      expect((await login('192.0.2.20', 'incorrect')).status()).toBe(401)
    }
    expect((await login('192.0.2.20', password)).status()).toBe(429)
    expect((await login('192.0.2.21', password)).status()).toBe(200)
  } finally {
    await stop()
  }
})

test('login ignores forwarded client addresses without a trusted peer', async ({ request }, info) => {
  const { url, stop } = await start(info, ['editor'])
  try {
    for (let i = 0; i < 6; i++) {
      const response = await request.post(url + '/api/v1/auth/login', {
        headers: { Origin: url, 'X-Forwarded-For': '192.0.2.' + (20 + i) },
        data: { username: 'editor', password: 'incorrect' },
      })
      expect(response.status()).toBe(i < 5 ? 401 : 429)
    }
  } finally {
    await stop()
  }
})

test('sign-ins from a shared address retain only failed attempts', async ({ request }, info) => {
  const { url, stop } = await start(info, ['editor', 'publisher'])
  const signIn = (username, value) =>
    request.post(url + '/api/v1/auth/login', {
      headers: { Origin: url },
      data: { username, password: value },
    })
  try {
    for (let i = 0; i < 6; i++) {
      const username = i % 2 ? 'publisher' : 'editor'
      const result = await signIn(username, password)
      expect(result.status()).toBe(200)
      expect((await result.json()).role).toBe(username)
    }
    for (let i = 0; i < 4; i++) {
      const result = await signIn('editor', 'invalid')
      expect(result.status()).toBe(401)
      expect(await result.json()).toEqual({ error: 'authentication_required' })
    }
    expect((await signIn('publisher', password)).status()).toBe(200)
    expect((await signIn('editor', 'invalid')).status()).toBe(401)
    const limited = await signIn('publisher', password)
    expect(limited.status()).toBe(429)
    expect(limited.headers()['retry-after']).toBe('60')
    expect(await limited.json()).toEqual({ error: 'rate_limited' })
  } finally {
    await stop()
  }
})

test('public pages honor dark, more contrast, and forced colors', async ({ page }, info) => {
  const { url, stop } = await start(info, ['publisher'])
  try {
    await login(page, url, 'publisher')
    const article = url + '/api/v1/articles/appearance'
    const headers = { Origin: url }
    const draft = await page.request.post(url + '/api/v1/articles', {
      headers,
      data: { slug: 'appearance', title: 'Appearance', body: 'Article text' },
    })
    expect(draft.status()).toBe(201)
    const record = await (await page.request.get(article)).json()
    expect((await page.request.post(article + '/publish', {
      headers,
      data: { revision: record.draft_revision_id, version: record.lock_version },
    })).status()).toBe(204)

    const colors = () => page.evaluate(() => {
      const root = getComputedStyle(document.documentElement)
      const link = getComputedStyle(document.querySelector('main a[href="/articles/appearance"]'))
      const time = getComputedStyle(document.querySelector('time'))
      return { background: root.backgroundColor, foreground: root.color, link: link.color, time: time.color }
    })
    const luminance = (color) => {
      const [r, g, b] = color.match(/\d+/g).slice(0, 3).map((component) => {
        const channel = Number(component) / 255
        return channel <= 0.04045 ? channel / 12.92 : ((channel + 0.055) / 1.055) ** 2.4
      })
      return 0.2126 * r + 0.7152 * g + 0.0722 * b
    }
    const contrastRatio = (first, second) => {
      const a = luminance(first)
      const b = luminance(second)
      return (Math.max(a, b) + 0.05) / (Math.min(a, b) + 0.05)
    }
    await page.emulateMedia({ colorScheme: 'light' })
    await page.goto(url)
    const light = await colors()
    expect(light.background).toBe('rgb(248, 247, 242)')
    await page.emulateMedia({ colorScheme: 'dark' })
    const dark = await colors()
    expect(luminance(dark.background)).toBeLessThan(luminance(light.background))
    for (const foreground of [dark.foreground, dark.link, dark.time]) {
      expect(contrastRatio(foreground, dark.background)).toBeGreaterThanOrEqual(4.5)
    }
    await page.emulateMedia({ contrast: 'more' })
    const highContrast = await colors()
    expect(highContrast.time).toBe(highContrast.foreground)
    expect(contrastRatio(highContrast.link, highContrast.background)).toBeGreaterThanOrEqual(4.5)

    await page.emulateMedia({ forcedColors: 'active', contrast: 'no-preference' })
    const link = page.locator('main a[href="/articles/appearance"]')
    await link.focus()
    await expect(link).toBeFocused()
    const focus = await link.evaluate((element) => {
      const style = getComputedStyle(element)
      return { width: parseFloat(style.outlineWidth), style: style.outlineStyle }
    })
    expect(focus.width).toBeGreaterThanOrEqual(3)
    expect(focus.style).toBe('solid')
  } finally {
    await stop()
  }
})
