<script setup lang="ts">
import { computed, onMounted, ref } from 'vue'
import { ArrowLeftRight, Columns2, X } from '@lucide/vue'
import type { History, Revision } from './content'
import { compare, type Change } from './diff'
import { date, t } from './i18n'

const props = defineProps<{ history: History }>()
const emit = defineEmits<{ close: [] }>()
const modal = ref<HTMLDialogElement>()
const revisions = props.history.revisions
const newer = ref(props.history.draft_revision_id)
const older = ref(revisions.find((rev) => rev.id !== newer.value &&
  rev.id === props.history.published_revision_id)?.id ?? revisions[1].id)
const includeSame = ref(false)
const version = (id: number) => revisions.find((rev) => rev.id === id)!
const result = computed(() => compare(version(older.value), version(newer.value)))
const rows = computed(() => {
  let before = 0, after = 0
  return [result.value.title, ...result.value.body].map((change, i) => {
    if (i === 0) return { change, label: t('Tiêu đề', 'Title') }
    if (result.value.grouped) return { change, label: t('Nội dung', 'Body') }
    const left = change.before ? ++before : null
    const right = change.after ? ++after : null
    const position = left && right && left !== right ? `${left} → ${right}` : left ?? right
    return { change, label: t('Đoạn ', 'Paragraph ') + position }
  })
})
const total = computed(() => rows.value.filter(({ change }) => change.kind !== 'same').length)
const visible = computed(() => rows.value.filter(({ change }) => includeSame.value || change.kind !== 'same'))
const labels = {
  added: () => t('Thêm', 'Added'),
  removed: () => t('Xóa', 'Removed'),
  changed: () => t('Sửa', 'Changed'),
  same: () => t('Giữ nguyên', 'Unchanged'),
}
const sides = ['before', 'after'] as const
const caption = (rev: Revision) => `#${rev.id} · ${rev.author ?? t('Không rõ', 'Unknown')}`
const marks = (change: Change) =>
  change.kind === 'changed' && change.before?.text === change.after?.text
function swap() {
  const current = older.value
  older.value = newer.value
  newer.value = current
}
onMounted(() => modal.value?.showModal())
</script>

<template>
  <dialog ref="modal" class="comparison" aria-labelledby="compare-title" @close="emit('close')">
    <header class="row">
      <h2 id="compare-title"><Columns2 />{{ t('So sánh phiên bản', 'Compare revisions') }}</h2>
      <button :title="t('Đóng', 'Close')" @click="modal?.close()"><X /></button>
    </header>
    <div class="choices">
      <label>{{ t('Từ phiên bản', 'From revision') }}
        <select v-model="older">
          <option v-for="rev of revisions" :key="rev.id" :value="rev.id" :disabled="rev.id === newer">
            {{ caption(rev) }}
          </option>
        </select>
        <small>{{ date(version(older).created_at) }}</small>
      </label>
      <button class="normal" :title="t('Đảo thứ tự', 'Swap revisions')" @click="swap">
        <ArrowLeftRight />
      </button>
      <label>{{ t('Đến phiên bản', 'To revision') }}
        <select v-model="newer">
          <option v-for="rev of revisions" :key="rev.id" :value="rev.id" :disabled="rev.id === older">
            {{ caption(rev) }}
          </option>
        </select>
        <small>{{ date(version(newer).created_at) }}</small>
      </label>
    </div>
    <div class="summary">
      <span role="status">
        {{ total }} {{ t('thay đổi', total === 1 ? 'change' : 'changes') }}
      </span>
      <label><input type="checkbox" v-model="includeSame" />{{ t('Hiện phần giữ nguyên', 'Show unchanged') }}</label>
    </div>
    <section class="changes" tabindex="0" :aria-label="t('Nội dung so sánh', 'Revision differences')">
      <p v-if="result.grouped" class="grouped">
        {{ t('Bài dài hơn 1.000 đoạn. Hiển thị toàn văn mỗi bản.', 'Over 1,000 paragraphs. Showing each version in full.') }}
      </p>
      <p class="identical" v-if="!visible.length">
        {{ t('Hai phiên bản có cùng nội dung.', 'These revisions have the same content.') }}
      </p>
      <div v-for="({ change, label }, i) in visible" :key="i" class="change" :class="change.kind">
        <div class="change-label">
          <strong>{{ label }}</strong>
          <span>{{ marks(change) ? t('Định dạng', 'Formatting') : labels[change.kind]() }}</span>
        </div>
        <div class="pair">
          <template v-for="side in sides" :key="side">
            <div v-if="change[side]" class="excerpt" :class="side">
              <small>
                #{{ side === 'before' ? older : newer }}
                <template v-if="change[side].block?.kind === 'heading'"> · {{ t('Tiêu đề phụ', 'Heading') }}</template>
                <template v-if="change[side].block?.kind === 'bullet'"> · {{ t('Danh sách', 'List item') }}</template>
              </small>
              <p v-if="change[side].block?.runs.length"><span
                v-for="(run, index) in change[side].block.runs"
                :key="index"
                :class="{ bold: run.bold }"
              >{{ run.text }}<span v-if="run.href" class="link-text"> ({{ run.href }})</span></span></p>
              <p v-else>{{ change[side].text || t('Dòng trống', 'Empty line') }}</p>
            </div>
            <div v-else class="absent" aria-hidden="true">—</div>
          </template>
        </div>
      </div>
    </section>
  </dialog>
</template>

<style scoped>
.comparison[open] {
  display: flex;
  flex-direction: column;
  width: min(94vw, 940px);
  max-height: 91dvh;
}
header.row { padding: 16px 24px 8px; }
.choices, .pair { display: grid; gap: 14px; }
.choices {
  grid-template-columns: minmax(0, 1fr) auto minmax(0, 1fr);
  align-items: center;
  padding: 8px 24px 0;
}
label { margin: 0; }
.choices label small { font-weight: 400; color: var(--muted); }
.choices label { display: grid; gap: 6px; min-width: 0; font-size: 13px; }
select {
  font: inherit;
  color: var(--ink);
  background: white;
  width: 100%;
  height: 42px;
  min-width: 0;
  padding-inline: 10px;
  border: 1px solid #bccbc4;
  border-radius: 8px;
}
.choices button { height: 42px; }
.summary, .summary label, .change-label { display: flex; align-items: center; gap: 8px; }
.summary, .change-label { justify-content: space-between; font-size: 13px; }
.summary { padding: 14px 24px; border-bottom: 1px solid var(--line); }
.summary label { font-weight: 450; cursor: pointer; }
.summary input { width: 16px; height: 16px; margin: 0; accent-color: var(--pine); }
.changes { padding: 20px 24px; overflow: auto; overscroll-behavior: contain; }
.change + .change { margin-top: 18px; }
.change-label { margin-bottom: 6px; }
.change-label span { color: var(--muted); }
.pair { grid-template-columns: repeat(2, minmax(0, 1fr)); }
.excerpt, .absent { border-radius: 8px; padding: 12px 16px; background: #f4f7f5; }
.excerpt p { margin-top: 4px; white-space: pre-wrap; overflow-wrap: anywhere; }
.excerpt small { font-size: 12px; color: var(--muted); }
.excerpt .bold { font-weight: 750; }
.link-text { color: #305b63; font-size: 0.9em; }
.absent { display: grid; place-items: center; color: var(--muted); }
.removed .before, .changed .before { background: #fff1eb; border-left: 3px solid #b95031; }
.added .after, .changed .after { background: #e8f6ee; border-left: 3px solid var(--pine); }
.identical { text-align: center; padding: 22px; }
.grouped { margin-bottom: 12px; color: var(--muted); }
@media (max-width: 700px) {
  header.row, .choices, .summary, .changes { padding-inline: 14px; }
  .choices, .pair { grid-template-columns: 1fr; gap: 6px; }
  .choices { grid-template-columns: minmax(0, 1fr) auto; align-items: center; }
  .choices button { grid-column: 2; grid-row: 1 / 3; padding: 9px; }
  .choices label { gap: 3px; }
  .choices select { font-size: 16px; }
  header h2 { font-size: 15px; }
  .absent { display: none; }
}
</style>
