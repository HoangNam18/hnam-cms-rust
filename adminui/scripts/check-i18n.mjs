import { readdirSync, readFileSync } from 'node:fs'
import { join } from 'node:path'
import ts from 'typescript'

function* sourceFiles(directory) {
  for (const entry of readdirSync(directory, { withFileTypes: true })) {
    const path = join(directory, entry.name)
    if (entry.isDirectory()) yield* sourceFiles(path)
    else if (/\.tsx?$/.test(entry.name)) yield path
  }
}

function hasText(node) {
  if (ts.isStringLiteralLike(node)) return Boolean(node.text.trim())
  if (ts.isTemplateExpression(node)) {
    return Boolean(node.head.text.trim() || node.templateSpans.some(span => span.literal.text.trim()))
  }
  if (ts.isConditionalExpression(node)) return hasText(node.whenTrue) && hasText(node.whenFalse)
  if (ts.isParenthesizedExpression(node)) return hasText(node.expression)
  return false
}

const languages = ['Vietnamese', 'English']
let checked = 0
let failed = false
for (const path of sourceFiles('src')) {
  const source = ts.createSourceFile(path, readFileSync(path, 'utf8'), ts.ScriptTarget.Latest, true)
  function visit(node) {
    // The admin uses t(vi, en) at the call site, with no dictionary lookup.
    if (ts.isCallExpression(node) && ts.isIdentifier(node.expression) && node.expression.text === 't') {
      checked++
      const errors = languages.flatMap((language, index) => {
        const value = node.arguments[index]
        if (!value) return [`missing ${language} text`]
        return hasText(value) ? [] : [`${language} text must be a non-empty string or template`]
      })
      if (node.arguments.length > languages.length) errors.push('extra translation arguments')
      if (errors.length) {
        const { line, character } = source.getLineAndCharacterOfPosition(node.getStart(source))
        console.error(`${path}:${line + 1}:${character + 1}: ${errors.join(', ')}`)
        failed = true
      }
    }
    ts.forEachChild(node, visit)
  }
  visit(source)
}

if (checked === 0) {
  console.error('No translation calls found in src.')
  failed = true
}
if (failed) process.exitCode = 1
else console.log(`Checked ${checked} Vietnamese and English translation pairs.`)
