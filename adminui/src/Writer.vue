<script setup lang="ts">
import { ref, watch } from 'vue'
import { EditorContent, useEditor } from '@tiptap/vue-3'
import Document from '@tiptap/extension-document'
import Paragraph from '@tiptap/extension-paragraph'
import Text from '@tiptap/extension-text'
import Heading from '@tiptap/extension-heading'
import Bold from '@tiptap/extension-bold'
import Link from '@tiptap/extension-link'
import HardBreak from '@tiptap/extension-hard-break'
import { BulletList, ListItem } from '@tiptap/extension-list'
import { UndoRedo, Placeholder } from '@tiptap/extensions'
import { Heading2, Bold as BoldIcon, List, Link2, Undo2, Redo2 } from '@lucide/vue'
import { documentFor, serialize, type Revision } from './content'
import { t, language } from './i18n'

const props = defineProps<{ revision?: Revision; busy: boolean }>()
const emit = defineEmits<{ edit: [] }>()
const link = ref('')
const modal = ref<HTMLDialogElement>()
const label = () => t('Nội dung bài viết', 'Article body')
const editor = useEditor({
  extensions: [
    Document,
    Paragraph,
    Text,
    Heading.configure({ levels: [2] }),
    Bold,
    BulletList,
    ListItem.extend({ content: 'paragraph' }),
    HardBreak,
    UndoRedo,
    Link.configure({ openOnClick: false, autolink: false, linkOnPaste: false }),
    Placeholder.configure({ placeholder: () => t('Bắt đầu viết…', 'Start writing…') }),
  ],
  editorProps: { attributes: { role: 'textbox', 'aria-label': label(), 'aria-multiline': 'true' } },
  content: documentFor(props.revision),
  onUpdate: () => emit('edit'),
})
watch(
  () => props.busy,
  (busy) => editor.value?.setEditable(!busy, false),
)
watch(language, () =>
  editor.value?.setOptions({
    editorProps: { attributes: { role: 'textbox', 'aria-label': label(), 'aria-multiline': 'true' } },
  }),
)

let selection = { from: 0, to: 0 }

function showLink() {
  const { from, to } = editor.value!.state.selection
  selection = { from, to }
  link.value = editor.value!.getAttributes('link').href ?? ''
  modal.value!.showModal()
}
function setLink() {
  modal.value!.close()
  const active = editor.value!
  const chain = active.chain().setTextSelection(selection).extendMarkRange('link')
  if (link.value) chain.setLink({ href: link.value }).run()
  else chain.unsetLink().run()
  // Collapse the selection before returning focus. An immediate Enter must not replace the label.
  active.commands.setTextSelection(active.state.selection.to)
  active.view.focus()
}
defineExpose({ read: () => serialize(editor.value!.getJSON()) })
</script>

<template>
  <div v-if="editor" class="writer">
    <div class="tools" @mousedown.prevent role="group" :aria-label="t('Định dạng', 'Formatting')">
      <button
        type="button"
        :title="t('Tiêu đề phụ', 'Heading')"
        :aria-pressed="editor.isActive('heading')"
        :disabled="editor.isActive('bulletList')"
        @click="editor.chain().focus().toggleHeading({ level: 2 }).run()"
      >
        <Heading2 />
      </button>
      <button
        type="button"
        :title="t('In đậm', 'Bold')"
        :aria-pressed="editor.isActive('bold')"
        @click="editor.chain().focus().toggleBold().run()"
      >
        <BoldIcon />
      </button>
      <button
        type="button"
        :title="t('Danh sách', 'List')"
        :aria-pressed="editor.isActive('bulletList')"
        @click="editor.chain().focus().toggleBulletList().run()"
      >
        <List />
      </button>
      <button
        type="button"
        :title="t('Liên kết', 'Link')"
        :disabled="editor.state.selection.empty && !editor.isActive('link')"
        :aria-pressed="editor.isActive('link')"
        @click="showLink"
      >
        <Link2 />
      </button>
      <span class="spacer" />
      <button
        type="button"
        :title="t('Hoàn tác', 'Undo')"
        :disabled="!editor.can().undo()"
        @click="editor.chain().focus().undo().run()"
      >
        <Undo2 />
      </button>
      <button
        type="button"
        :title="t('Làm lại', 'Redo')"
        :disabled="!editor.can().redo()"
        @click="editor.chain().focus().redo().run()"
      >
        <Redo2 />
      </button>
    </div>
    <EditorContent :editor="editor" />
    <dialog ref="modal" class="link-dialog">
      <form @submit.prevent="setLink">
        <label
          >{{ t('Địa chỉ liên kết', 'Link address') }}
          <input
            autofocus
            v-model.trim="link"
            type="url"
            pattern="https?://.+"
            placeholder="https://example.com"
          />
        </label>
        <small>{{ t('Để trống để gỡ liên kết.', 'Leave empty to remove the link.') }}</small>
        <div class="row">
          <button class="normal" type="button" @click="modal?.close()">{{ t('Hủy', 'Cancel') }}</button
          ><button class="primary">{{ t('Áp dụng', 'Apply') }}</button>
        </div>
      </form>
    </dialog>
  </div>
</template>
