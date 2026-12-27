import { useImperativeHandle, useLayoutEffect, useRef, useState, type Ref } from 'react'
import { EditorContent, useEditor, useEditorState } from '@tiptap/react'
import Document from '@tiptap/extension-document'
import Paragraph from '@tiptap/extension-paragraph'
import Text from '@tiptap/extension-text'
import Heading from '@tiptap/extension-heading'
import Bold from '@tiptap/extension-bold'
import Italic from '@tiptap/extension-italic'
import Code from '@tiptap/extension-code'
import CodeBlock from '@tiptap/extension-code-block'
import Blockquote from '@tiptap/extension-blockquote'
import Link from '@tiptap/extension-link'
import HardBreak from '@tiptap/extension-hard-break'
import HorizontalRule from '@tiptap/extension-horizontal-rule'
import { BulletList, ListItem, OrderedList } from '@tiptap/extension-list'
import { UndoRedo, Placeholder } from '@tiptap/extensions'
import { Heading2, Heading3, Bold as BoldIcon, Italic as ItalicIcon, Code as CodeIcon, SquareCode, List, ListOrdered, Quote, Minus, Link2, Undo2, Redo2 } from 'lucide-react'
import { documentFor, serialize, type Revision } from './content'
import { useLanguage } from './i18n'

export type WriterHandle = { read: () => ReturnType<typeof serialize> }

export default function Writer({
  revision,
  busy,
  onEdit,
  ref,
}: {
  revision?: Revision
  busy: boolean
  onEdit: () => void
  ref: Ref<WriterHandle>
}) {
  const { t } = useLanguage()
  const [link, setLink] = useState('')
  const modal = useRef<HTMLDialogElement>(null)
  const selection = useRef({ from: 0, to: 0 })
  const label = t('Nội dung bài viết', 'Article body')
  const placeholder = useRef(t('Bắt đầu viết…', 'Start writing…'))
  const editor = useEditor({
    extensions: [
      Document,
      Paragraph,
      Text,
      Heading.configure({ levels: [2, 3] }),
      Bold,
      Italic,
      Code.extend({ excludes: '' }),
      CodeBlock,
      Blockquote.extend({ content: 'paragraph+' }),
      BulletList,
      OrderedList.extend({
        // The flat article format numbers each list from one.
        addAttributes: () => ({ start: { default: 1, rendered: false, parseHTML: () => 1 } }),
      }),
      ListItem.extend({ content: 'paragraph' }),
      HardBreak,
      HorizontalRule,
      UndoRedo,
      Link.configure({
        openOnClick: false,
        autolink: false,
        linkOnPaste: false,
      }),
      Placeholder.configure({ placeholder: () => placeholder.current }),
    ],
    editorProps: {
      attributes: {
        role: 'textbox',
        'aria-label': label,
        'aria-multiline': 'true',
      },
    },
    content: documentFor(revision),
    editable: !busy,
    shouldRerenderOnTransaction: false,
    onUpdate: onEdit,
  })
  const toolbar = useEditorState({
    editor,
    selector: ({ editor }) =>
      editor && {
        heading: editor.isActive('heading', { level: 2 }),
        subheading: editor.isActive('heading', { level: 3 }),
        bold: editor.isActive('bold'),
        italic: editor.isActive('italic'),
        code: editor.isActive('code'),
        codeBlock: editor.isActive('codeBlock'),
        language: editor.getAttributes('codeBlock').language ?? '',
        blockquote: editor.isActive('blockquote'),
        bulletList: editor.isActive('bulletList'),
        orderedList: editor.isActive('orderedList'),
        link: editor.isActive('link'),
        selectionEmpty: editor.state.selection.empty,
        undo: editor.can().undo(),
        redo: editor.can().redo(),
      },
  })
  const placeholderText = t('Bắt đầu viết…', 'Start writing…')
  useLayoutEffect(() => {
    placeholder.current = placeholderText
    editor?.setOptions({
      editorProps: {
        attributes: {
          role: 'textbox',
          'aria-label': label,
          'aria-multiline': 'true',
        },
      },
    })
  }, [editor, label, placeholderText])

  useLayoutEffect(() => {
    editor?.setEditable(!busy, false)
  }, [editor, busy])

  useImperativeHandle(ref, () => ({ read: () => serialize(editor!.getJSON()) }), [editor])
  if (!editor || !toolbar) return null

  function showLink() {
    const { from, to } = editor!.state.selection
    selection.current = { from, to }
    setLink(editor!.getAttributes('link').href ?? '')
    modal.current?.showModal()
  }
  function applyLink() {
    modal.current?.close()
    const active = editor!
    const chain = active.chain().setTextSelection(selection.current).extendMarkRange('link')
    if (link.trim()) chain.setLink({ href: link.trim() }).run()
    else chain.unsetLink().run()
    // Collapse the selection before returning focus. An immediate Enter must not replace the label.
    active.commands.setTextSelection(active.state.selection.to)
    active.view.focus()
  }

  return (
    <div className="writer">
      <div
        className="tools"
        onMouseDown={(event) => {
          event.preventDefault()
        }}
        role="group"
        aria-label={t('Định dạng', 'Formatting')}
      >
        <button
          type="button"
          aria-label={t('Tiêu đề phụ', 'Heading')} title={t('Tiêu đề phụ', 'Heading')}
          aria-pressed={toolbar.heading}
          disabled={toolbar.bulletList || toolbar.orderedList || toolbar.blockquote || toolbar.codeBlock}
          onClick={() => editor.chain().focus().toggleHeading({ level: 2 }).run()}
        >
          <Heading2 />
        </button>
        <button
          type="button"
          aria-label={t('Tiêu đề cấp 3', 'Heading level 3')} title={t('Tiêu đề cấp 3', 'Heading level 3')}
          aria-pressed={toolbar.subheading}
          disabled={toolbar.bulletList || toolbar.orderedList || toolbar.blockquote || toolbar.codeBlock}
          onClick={() => editor.chain().focus().toggleHeading({ level: 3 }).run()}
        >
          <Heading3 />
        </button>
        <button
          type="button"
          aria-label={t('In đậm', 'Bold')} title={t('In đậm', 'Bold')}
          aria-pressed={toolbar.bold}
          onClick={() => editor.chain().focus().toggleBold().run()}
        >
          <BoldIcon />
        </button>
        <button
          type="button"
          aria-label={t('In nghiêng', 'Italic')} title={t('In nghiêng', 'Italic')}
          aria-pressed={toolbar.italic}
          onClick={() => editor.chain().focus().toggleItalic().run()}
        >
          <ItalicIcon />
        </button>
        <button
          type="button"
          aria-label={t('Mã nội dòng', 'Inline code')} title={t('Mã nội dòng', 'Inline code')}
          aria-pressed={toolbar.code}
          onClick={() => editor.chain().focus().toggleCode().run()}
        >
          <CodeIcon />
        </button>
        <button
          type="button"
          aria-label={t('Danh sách', 'List')} title={t('Danh sách', 'List')}
          aria-pressed={toolbar.bulletList}
          disabled={toolbar.blockquote}
          onClick={() => editor.chain().focus().toggleBulletList().run()}
        >
          <List />
        </button>
        <button
          type="button"
          aria-label={t('Danh sách đánh số', 'Numbered list')} title={t('Danh sách đánh số', 'Numbered list')}
          aria-pressed={toolbar.orderedList}
          disabled={toolbar.blockquote}
          onClick={() => editor.chain().focus().toggleOrderedList().run()}
        >
          <ListOrdered />
        </button>
        <button
          type="button"
          aria-label={t('Trích dẫn', 'Blockquote')} title={t('Trích dẫn', 'Blockquote')}
          aria-pressed={toolbar.blockquote}
          disabled={toolbar.bulletList || toolbar.orderedList}
          onClick={() => editor.chain().focus().toggleBlockquote().run()}
        >
          <Quote />
        </button>
        <button
          type="button"
          aria-label={t('Đường phân cách', 'Horizontal divider')} title={t('Đường phân cách', 'Horizontal divider')}
          disabled={toolbar.bulletList || toolbar.orderedList || toolbar.blockquote}
          onClick={() => editor.chain().focus().setHorizontalRule().run()}
        >
          <Minus />
        </button>
        <button
          type="button"
          aria-label={t('Khối mã', 'Code block')} title={t('Khối mã', 'Code block')}
          aria-pressed={toolbar.codeBlock}
          disabled={toolbar.bulletList || toolbar.orderedList || toolbar.blockquote}
          onClick={() => editor.chain().focus().toggleCodeBlock().run()}
        >
          <SquareCode />
        </button>
        <button
          type="button"
          aria-label={t('Liên kết', 'Link')} title={t('Liên kết', 'Link')}
          disabled={toolbar.selectionEmpty && !toolbar.link}
          aria-pressed={toolbar.link}
          onClick={showLink}
        >
          <Link2 />
        </button>
        <span className="spacer" />
        <button
          type="button"
          aria-label={t('Hoàn tác', 'Undo')} title={t('Hoàn tác', 'Undo')}
          disabled={!toolbar.undo}
          onClick={() => editor.chain().focus().undo().run()}
        >
          <Undo2 />
        </button>
        <button
          type="button"
          aria-label={t('Làm lại', 'Redo')} title={t('Làm lại', 'Redo')}
          disabled={!toolbar.redo}
          onClick={() => editor.chain().focus().redo().run()}
        >
          <Redo2 />
        </button>
      </div>
      {toolbar.codeBlock && (
        <label>
          {t('Ngôn ngữ mã', 'Code language')}{' '}
          <input
            aria-label={t('Ngôn ngữ mã', 'Code language')}
            value={toolbar.language}
            maxLength={32}
            onChange={(event) => {
              const language = event.currentTarget.value
              editor.commands.updateAttributes('codeBlock', { language: language || null })
            }}
          />
        </label>
      )}
      <EditorContent editor={editor} />
      <dialog ref={modal} className="link-dialog" aria-label={t('Sửa liên kết', 'Edit link')}>
        <form
          onSubmit={(event) => {
            event.preventDefault()
            applyLink()
          }}
        >
          <label>
            {t('Địa chỉ liên kết', 'Link address')}{' '}
            <input
              autoFocus
              value={link}
              onChange={(event) => setLink(event.currentTarget.value)}
              type="text"
              inputMode="url"
              pattern="(?:https?://.+|/(?!/).*)"
              placeholder="https://example.com"
            />
          </label>
          <small>{t('Để trống để gỡ liên kết.', 'Leave empty to remove the link.')}</small>
          <div className="row">
            <button className="normal" type="button" onClick={() => modal.current?.close()}>
              {t('Hủy', 'Cancel')}
            </button>
            <button className="primary">{t('Áp dụng', 'Apply')}</button>
          </div>
        </form>
      </dialog>
    </div>
  )
}
