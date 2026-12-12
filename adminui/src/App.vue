<script setup lang="ts">
import { computed, nextTick, onMounted, ref } from 'vue'
import {
  ArrowLeft,
  ArrowRight,
  ArrowUpRight,
  Check,
  ChevronLeft,
  ChevronRight,
  Clock3,
  Columns2,
  Eye,
  EyeOff,
  FileMinus2,
  FileText,
  Globe2,
  History as Versions,
  KeyRound,
  LogOut,
  Plus,
  RefreshCw,
  RotateCcw,
  Search,
  Send,
  UserRound,
  X,
} from '@lucide/vue'
import type { User, Listing, History, Revision, State } from './content'
import { language, t, date, states } from './i18n'
import Writer from './Writer.vue'
import Comparison from './Comparison.vue'
import Landscape from './Landscape.vue'

const user = ref<User>()
const busy = ref(false),
  ready = ref(false),
  error = ref(''),
  message = ref('')
const username = ref(''),
  password = ref(''),
  visible = ref(false)
const list = ref<Listing>({ items: [], total: 0 }),
  query = ref(''),
  searchTerm = ref(''),
  state = ref<State | ''>(''),
  page = ref(1)
const filters = ['', 'draft', 'modified', 'published'] as const
const slug = ref(''),
  title = ref(''),
  editing = ref(false),
  dirty = ref(false),
  conflict = ref(false)
const history = ref<History>(),
  writer = ref<InstanceType<typeof Writer>>(),
  editorKey = ref(0)
const draft = computed(() =>
  history.value?.revisions.find((r) => r.id === history.value!.draft_revision_id),
)
const comparing = ref(false)
const withdrawal = ref<HTMLDialogElement>()
const live = computed(() =>
  history.value?.revisions.find((item) => item.id === history.value?.published_revision_id),
)
const preview = ref<HTMLDialogElement>(),
  selected = ref<Revision>(),
  html = ref('')
const canPublish = computed(
  () => user.value?.role === 'publisher' || user.value?.role === 'administrator',
)
const currentState = computed(() =>
  !history.value?.published_revision_id
    ? 'draft'
    : history.value.published_revision_id === draft.value?.id
      ? 'published'
      : 'modified',
)
const articleURL = () => '/articles/' + encodeURIComponent(slug.value)
const discard = () => !dirty.value || confirm(t('Bỏ các thay đổi chưa lưu?', 'Discard unsaved changes?'))
window.addEventListener('beforeunload', (e) => {
  if (dirty.value) {
    e.preventDefault()
    e.returnValue = true
  }
})
window.addEventListener('pageshow', (e) => {
  if (e.persisted) location.reload()
})

function clearPreview() {
  html.value = ''
  selected.value = undefined
}
function clearArticle() {
  comparing.value = false
  withdrawal.value?.close()
  history.value = undefined
  slug.value = title.value = html.value = ''
  selected.value = undefined
  dirty.value = editing.value = conflict.value = false
  preview.value?.close()
}
function reset() {
  clearArticle()
  user.value = undefined
  list.value = { items: [], total: 0 }
  password.value = username.value = query.value = searchTerm.value = state.value = ''
  visible.value = false
  page.value = 1
}
async function request<T>(path: string, method = 'GET', data?: unknown): Promise<T> {
  const res = await fetch('/api/v1' + path, {
    method,
    cache: 'no-store',
    headers: data ? { 'Content-Type': 'application/json' } : {},
    body: data ? JSON.stringify(data) : undefined,
  })
  if (!res.ok) {
    if (res.status === 401) {
      if (path === '/auth/login')
        throw Error(t('Tên đăng nhập hoặc mật khẩu không đúng.', 'Incorrect username or password.'))
      const expired = !!user.value
      reset()
      throw Error(
        expired
          ? t('Phiên đã hết hạn. Vui lòng đăng nhập lại.', 'Session expired. Please sign in again.')
          : '',
      )
    }
    if (res.status === 409) {
      conflict.value = !!history.value
      preview.value?.close()
      throw Error(
        conflict.value
          ? t(
              'Bài đã thay đổi. Sao chép phần sửa của bạn trước khi tải lại bản mới nhất.',
              'This article changed. Copy your edits before reloading the latest draft.',
            )
          : t('Đường dẫn này đã được dùng.', 'This slug is taken.'),
      )
    }
    if (res.status === 403)
      throw Error(t('Bạn không có quyền thực hiện thao tác này.', 'This action is not allowed.'))
    if (res.status === 429) throw Error(t('Thử lại sau một phút.', 'Try again in one minute.'))
    if (res.status === 400)
      throw Error(
        t(
          'Kiểm tra tiêu đề, nội dung và liên kết HTTP hoặc HTTPS.',
          'Check the title, body and HTTP or HTTPS links.',
        ),
      )
    throw Error(t('Không thể hoàn tất. Vui lòng thử lại.', 'Could not complete this action. Try again.'))
  }
  if (res.status === 204) return undefined as T
  return res.headers.get('content-type')?.startsWith('text/html') ? ((await res.text()) as T) : res.json()
}
async function run(action: () => Promise<void>) {
  if (busy.value) return
  busy.value = true
  error.value = message.value = ''
  try {
    await action()
  } catch (e) {
    error.value =
      e instanceof TypeError
        ? t('Kiểm tra kết nối và thử lại.', 'Check the connection and retry.')
        : (e as Error).message
  } finally {
    busy.value = false
    ready.value = true
  }
}

async function loadList(next = 1, filter = state.value, term = searchTerm.value): Promise<void> {
  const params = new URLSearchParams({ q: term, state: filter, page: String(next) })
  const results = await request<Listing>('/articles?' + params)
  if (next > 1 && !results.items.length) return loadList(1, filter, term)
  list.value = results
  page.value = next
  state.value = filter
  query.value = searchTerm.value = term
  clearArticle()
}
onMounted(() =>
  run(async () => {
    user.value = await request<User>('/auth/me')
    await loadList()
  }),
)
function login() {
  run(async () => {
    try {
      user.value = await request<User>('/auth/login', 'POST', {
        username: username.value,
        password: password.value,
      })
    } finally {
      password.value = ''
      visible.value = false
    }
    await loadList()
  })
}
function logout() {
  if (discard())
    run(async () => {
      await request('/auth/logout', 'POST')
      reset()
    })
}
function newArticle() {
  clearArticle()
  error.value = message.value = ''
  editing.value = true
}
function openArticle(key: string) {
  if (!discard()) return
  run(async () => {
    const data = await request<History>('/articles/' + encodeURIComponent(key))
    slug.value = key
    showDraft(data)
  })
}
function showDraft(data: History) {
  history.value = data
  title.value = draft.value!.title
  dirty.value = conflict.value = false
  editing.value = true
  editorKey.value++
}
function change() {
  dirty.value = true
  message.value = ''
}
function suggestSlug() {
  if (history.value || slug.value) return
  slug.value = title.value
    .toLowerCase()
    .normalize('NFD')
    .replace(/\p{M}/gu, '')
    .replaceAll('đ', 'd')
    .replace(/[^a-z0-9]+/g, '-')
    .slice(0, 120)
    .replace(/^-|-$/g, '')
}
async function save() {
  suggestSlug()
  const payload = { title: title.value, ...writer.value!.read() }
  if (!slug.value || !title.value.trim() || !payload.body.trim())
    throw Error(t('Nhập tiêu đề, đường dẫn và nội dung.', 'Enter a title, slug and body.'))
  if (!/^[a-z0-9]+(-[a-z0-9]+)*$/.test(slug.value))
    throw Error(
      t(
        'Đường dẫn chỉ gồm chữ thường không dấu, số và dấu gạch ngang giữa các từ.',
        'Use lowercase ASCII letters, digits and single hyphens between words.',
      ),
    )
  const expected = (history.value?.lock_version ?? 0) + 1
  if (history.value)
    await request(articleURL() + '/draft', 'PUT', { ...payload, version: history.value.lock_version })
  else await request('/articles', 'POST', { ...payload, slug: slug.value })
  await reloadSaved(expected)
  message.value = t('Đã lưu nháp', 'Draft saved')
}
async function reloadSaved(expected: number) {
  const data = await request<History>(articleURL())
  showDraft(data)
  if (data.lock_version !== expected) {
    conflict.value = true
    throw Error(
      t('Có bản sửa mới hơn. Vui lòng kiểm tra lại.', 'A newer draft was saved. Please review it.'),
    )
  }
}
function restore() {
  const source = selected.value
  if (!source || !history.value || source.id === draft.value?.id || dirty.value || conflict.value)
    return
  const version = history.value.lock_version
  run(async () => {
    // Copy the original blocks directly, including plain revisions without blocks.
    await request(articleURL() + '/draft', 'PUT', {
      title: source.title,
      body: source.body,
      blocks: source.blocks,
      version,
    })
    preview.value?.close()
    await reloadSaved(version + 1)
    message.value = t(`Đã tạo bản nháp từ #${source.id}`, `Draft created from #${source.id}`)
  })
}
async function review(revision?: Revision) {
  if (!revision && (dirty.value || !history.value)) await save()
  const target = revision ?? draft.value!
  html.value = await request<string>(articleURL() + '/preview/' + target.id)
  selected.value = target
  await nextTick()
  preview.value!.showModal()
}
function unpublish() {
  if (!canPublish.value || !live.value || !history.value || dirty.value || conflict.value) return
  const revision = live.value.id
  const version = history.value.lock_version
  withdrawal.value?.close()
  run(async () => {
    await request(articleURL() + '/unpublish', 'POST', { revision, version })
    await reloadSaved(version + 1)
    message.value = t('Đã ngừng xuất bản', 'Unpublished')
  })
}
function publish() {
  if (
    !canPublish.value ||
    dirty.value ||
    conflict.value ||
    !selected.value ||
    selected.value.id !== draft.value?.id
  )
    return
  const revision = selected.value.id,
    version = history.value!.lock_version
  run(async () => {
    await request(articleURL() + '/publish', 'POST', { revision, version })
    history.value!.published_revision_id = revision
    preview.value?.close()
    message.value = t('Đã xuất bản', 'Published')
  })
}
</script>

<template>
  <header class="top">
    <div class="brand">
      <svg viewBox="0 0 36 36" aria-hidden="true">
        <rect width="36" height="36" rx="10" fill="#095c4c" />
        <path d="M8 9l6-3v12l8-4V9l6-3v21l-6 3V19l-8 4v4l-6 3z" fill="white" /></svg
      >HNAM <span>CMS</span>
    </div>
    <span class="spacer" />
    <a class="public" href="/" target="_blank" rel="noreferrer"
      >{{ t('Xem trang', 'View site') }}<ArrowUpRight
    /></a>
    <button class="language" @click="language = language === 'vi' ? 'en' : 'vi'">
      <Globe2 />{{ language === 'vi' ? 'EN' : 'VI' }}
    </button>
    <template v-if="user">
      <div class="profile">
        <b>{{ user.username[0].toUpperCase() }}</b>
        <div>
          {{ user.username }}<small>{{ user.role }}</small>
        </div>
      </div>
      <button :title="t('Đăng xuất', 'Sign out')" :disabled="busy" @click="logout"><LogOut /></button>
    </template>
  </header>
  <main v-if="!ready" class="loading" aria-busy="true">…</main>
  <main v-else-if="!user" class="login">
    <div class="scene"><Landscape /></div>
    <form class="signin" @submit.prevent="login">
      <div class="kicker">{{ t('Khu vực biên tập', 'Editorial workspace') }}</div>
      <h1>{{ t('Đăng nhập', 'Sign in') }}</h1>
      <label
        >{{ t('Tên đăng nhập', 'Username')
        }}<span class="field"
          ><UserRound /><input
            required
            autocomplete="username"
            name="username"
            v-model.trim="username"
            :placeholder="t('Nhập tên đăng nhập', 'Enter username')" /></span
      ></label>
      <label
        >{{ t('Mật khẩu', 'Password')
        }}<span class="field"
          ><KeyRound /><input
            required
            autocomplete="current-password"
            name="password"
            v-model="password"
            :type="visible ? 'text' : 'password'"
            :placeholder="t('Nhập mật khẩu', 'Enter password')" /><button
            type="button"
            :title="visible ? t('Ẩn mật khẩu', 'Hide password') : t('Hiện mật khẩu', 'Show password')"
            @click="visible = !visible"
          >
            <EyeOff v-if="visible" /><Eye v-else /></button></span
      ></label>
      <p v-if="error" role="alert">{{ error }}</p>
      <button class="primary" :disabled="busy">{{ t('Đăng nhập', 'Sign in') }}<ArrowRight /></button>
    </form>
  </main>
  <main v-else class="workspace" :aria-busy="busy">
    <div v-if="!editing" class="row heading">
      <h1>
        {{ t('Bài viết', 'Articles') }} <small>{{ list.total }}</small>
      </h1>
      <button class="primary" :disabled="busy" @click="newArticle">
        <Plus />{{ t('Viết bài', 'New article') }}
      </button>
    </div>
    <div v-if="error && !preview?.open" role="alert" class="row">
      {{ error
      }}<button v-if="conflict" class="normal" @click="openArticle(slug)">
        <RefreshCw />{{ t('Tải bản mới', 'Reload latest') }}
      </button>
    </div>
    <template v-if="!editing">
      <div class="row filters">
        <nav>
          <button
            v-for="s in filters"
            :key="s"
            :aria-pressed="s === state"
            :disabled="busy"
            @click="run(() => loadList(1, s, query))"
          >
            {{ s ? states[s]() : t('Tất cả', 'All') }}
          </button>
        </nav>
        <form class="field" @submit.prevent="run(() => loadList(1, state, query))">
          <input
            type="search"
            :aria-label="t('Tìm bài viết', 'Search articles')"
            :placeholder="t('Tìm theo tiêu đề…', 'Search titles…')"
            v-model="query"
            :disabled="busy"
          />
          <button :disabled="busy" :title="t('Tìm kiếm', 'Search')"><Search /></button>
        </form>
      </div>
      <div class="sheet">
        <div class="columns labels">
          <span>{{ t('Tiêu đề', 'Title') }}</span
          ><span>{{ t('Trạng thái', 'Status') }}</span
          ><span>{{ t('Người sửa', 'Edited by') }}</span
          ><span>{{ t('Lần sửa cuối', 'Last edited') }}</span>
        </div>
        <button
          v-for="item in list.items"
          :key="item.slug"
          class="columns story"
          :disabled="busy"
          @click="openArticle(item.slug)"
        >
          <span class="story-name"
            ><FileText /><span
              >{{ item.title }}<small>/{{ item.slug }}</small></span
            ></span
          >
          <span class="pill" :class="item.state">{{ states[item.state]() }}</span>
          <span class="by">{{ item.author ?? '—' }}</span
          ><span class="date">{{ date(item.created_at) }}</span
          ><ChevronRight />
        </button>
        <div v-if="!list.items.length" class="empty">
          <FileText />
          <h2>
            {{
              searchTerm || state
                ? t('Không có kết quả', 'No results')
                : t('Chưa có bài viết', 'No articles yet')
            }}
          </h2>
          <button v-if="searchTerm || state" @click="run(() => loadList(1, '', ''))">
            {{ t('Xóa bộ lọc', 'Clear filters') }}
          </button>
          <button v-else @click="newArticle">
            {{ t('Soạn bài đầu tiên', 'Write your first article') }}<ArrowRight />
          </button>
        </div>
      </div>
      <div class="pager row">
        <button class="normal" :disabled="page === 1 || busy" @click="run(() => loadList(page - 1))">
          <ChevronLeft />{{ t('Trước', 'Previous') }}
        </button>
        {{ t('Trang', 'Page') }} {{ page }} / {{ Math.max(1, Math.ceil(list.total / 10)) }}
        <button
          class="normal"
          :disabled="page * 10 >= list.total || busy"
          @click="run(() => loadList(page + 1))"
        >
          {{ t('Sau', 'Next') }}<ChevronRight />
        </button>
      </div>
    </template>
    <template v-else>
      <div class="row actions">
        <button :disabled="busy" @click="discard() && run(() => loadList(page))">
          <ArrowLeft />{{ t('Bài viết', 'Articles') }}
        </button>
        <span v-if="message" class="notice" role="status"><Check />{{ message }}</span>
        <small v-else-if="dirty">{{ t('Chưa lưu', 'Unsaved') }}</small>
        <span class="spacer" />
        <button class="normal" :disabled="busy || conflict" @click="run(() => review())">
          <Eye />{{
            dirty || !history ? t('Lưu và xem trước', 'Save & preview') : t('Xem trước', 'Preview')
          }}
        </button>
        <button class="primary" :disabled="busy || !dirty || conflict" @click="run(save)">
          {{ t('Lưu nháp', 'Save draft') }}
        </button>
        <button
          v-if="history && canPublish && currentState !== 'published' && !dirty"
          class="primary"
          :disabled="busy || conflict"
          @click="run(() => review())"
        >
          <Send />{{ t('Xuất bản', 'Publish') }}
        </button>
      </div>
      <div class="studio">
        <fieldset class="sheet paper" :disabled="busy">
          <textarea
            v-model="title"
            @input="change"
            @blur="suggestSlug"
            class="title"
            rows="1"
            :aria-label="t('Tiêu đề', 'Title')"
            :placeholder="t('Tiêu đề bài viết', 'Article title')"
          ></textarea>
          <Writer ref="writer" :key="editorKey" :revision="draft" :busy="busy" @edit="change" />
        </fieldset>
        <aside>
          <div class="sheet settings">
            <h2>{{ t('Thông tin bài viết', 'Article details') }}</h2>
            <span class="pill" :class="currentState">{{ states[currentState]() }}</span>
            <label
              >{{ t('Đường dẫn', 'Slug')
              }}<input
                v-model="slug"
                @input="change"
                :disabled="!!history || busy"
                maxlength="120"
                placeholder="bai-viet"
            /></label>
            <small v-if="!history">{{
              t('Chữ thường không dấu, số và dấu gạch ngang.', 'Lowercase letters, digits and hyphens.')
            }}</small>
            <a v-if="history?.published_revision_id" :href="articleURL()" target="_blank" rel="noreferrer"
              >{{ t('Xem bản công khai', 'View live article') }}<ArrowUpRight
            /></a>
            <small v-if="currentState === 'modified'">{{
              t(
                'Bản công khai giữ nguyên đến khi xuất bản lại.',
                'The public version stays unchanged until publication.',
              )
            }}</small>
            <button
              v-if="canPublish && live"
              class="normal withdraw"
              :disabled="busy || dirty || conflict"
              @click="withdrawal?.showModal()"
            >
              <FileMinus2 />{{ t('Ngừng xuất bản', 'Unpublish') }}
            </button>
          </div>
          <div class="sheet" v-if="history">
            <h2><Versions />{{ t('Lịch sử chỉnh sửa', 'Revision history') }}</h2>
            <button
              v-if="history.revisions.length > 1"
              class="normal compare-button"
              :disabled="busy"
              @click="comparing = true"
            >
              <Columns2 />{{ t('So sánh phiên bản', 'Compare revisions') }}
            </button>
            <div class="versions">
              <button
                v-for="rev in history.revisions"
                :key="rev.id"
                :disabled="busy"
                @click="run(() => review(rev))"
              >
                <Clock3 /><span
                  >#{{ rev.id }} · {{ rev.author ?? t('Không rõ', 'Unknown')
                  }}<small>{{ date(rev.created_at) }}</small></span
                ><Eye />
              </button>
            </div>
          </div>
        </aside>
      </div>
      <dialog
        v-if="canPublish && live"
        class="withdrawal"
        ref="withdrawal"
        aria-labelledby="withdraw-title"
        aria-describedby="withdraw-detail"
      >
        <h2 id="withdraw-title">{{ t('Ngừng xuất bản?', 'Unpublish article?') }}</h2>
        <strong>{{ live.title }}</strong>
        <small>{{ t('Bản công khai', 'Live revision') }} #{{ live.id }} · {{ articleURL() }}</small>
        <p id="withdraw-detail">
          {{ t(
            'Bài sẽ biến mất khỏi danh sách và đường dẫn công khai. Bản nháp và lịch sử vẫn được giữ lại.',
            'The article will disappear from the public list and URL. The draft and its history will remain.',
          ) }}
        </p>
        <div class="row">
          <button class="normal" autofocus @click="withdrawal?.close()">{{ t('Hủy', 'Cancel') }}</button>
          <button class="primary" :disabled="busy" @click="unpublish">
            {{ t('Xác nhận ngừng xuất bản', 'Confirm unpublishing') }}
          </button>
        </div>
      </dialog>
      <Comparison v-if="comparing && history" :history="history" @close="comparing = false" />
      <dialog
        ref="preview"
        class="preview"
        aria-labelledby="preview-title"
        @close="clearPreview"
      >
        <div class="row">
          <h2 id="preview-title">{{ t('Xem trước', 'Preview') }} #{{ selected?.id }}</h2>
          <span class="spacer" />
          <button
            v-if="
              history &&
              canPublish &&
              !dirty &&
              !conflict &&
              selected?.id === draft?.id &&
              currentState !== 'published'
            "
            class="primary"
            :disabled="busy"
            @click="publish"
          >
            <Send />{{ t('Xác nhận xuất bản', 'Confirm publication') }}
          </button>
          <button :title="t('Đóng', 'Close')" @click="preview?.close()"><X /></button>
        </div>
        <p role="alert" v-if="error">{{ error }}</p>
        <iframe
          v-if="html"
          sandbox=""
          :title="t('Bản xem trước', 'Draft preview')"
          :srcdoc="html"
        ></iframe>
        <div v-if="selected && draft && selected.id !== draft.id" class="restore row">
          <small v-if="dirty || conflict">
            {{ conflict
              ? t('Tải bản mới nhất trước khi khôi phục.', 'Reload the latest draft before restoring.')
              : t('Lưu thay đổi trước khi khôi phục.', 'Save your changes before restoring.') }}
          </small>
          <small v-else>
            {{ t(
              'Tạo bản nháp mới. Lịch sử và bài công khai vẫn được giữ nguyên.',
              'Create a new draft. Earlier revisions and the live article stay unchanged.',
            ) }}
          </small>
          <button class="primary" :disabled="busy || dirty || conflict" @click="restore">
            <RotateCcw />{{ t('Khôi phục thành nháp', 'Restore as draft') }}
          </button>
        </div>
      </dialog>
    </template>
  </main>
</template>
