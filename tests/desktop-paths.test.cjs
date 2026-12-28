const { test } = require('node:test')
const assert = require('node:assert/strict')
const { readFileSync } = require('node:fs')
const { join } = require('node:path')
const ts = require('typescript')

function uiUtils(userAgent) {
  const source = readFileSync(join(__dirname, '../src/lib/utils.ts'), 'utf8')
  const { outputText } = ts.transpileModule(source, {
    compilerOptions: { module: ts.ModuleKind.CommonJS, target: ts.ScriptTarget.ES2021 },
  })
  const exported = {}
  new Function('require', 'exports', 'window', 'navigator', outputText)(
    require, exported, { __TAURI_INTERNALS__: {} }, { userAgent }
  )
  return exported
}

test('Windows path chips distinguish profile, Local AppData, Roaming and custom roots', () => {
  const ui = uiUtils('Mozilla/5.0 (Windows NT 10.0; Win64; x64)')
  assert.equal(ui.isWindowsClient(), true)
  assert.equal(ui.platform, 'windows')
  for (const [input, expected] of [
    ['C:/Users/测试 User/.claude/skills', '%USERPROFILE%\\.claude\\skills'],
    ['D:\\Users\\User\\AppData\\Local\\kiro-cli', '%LOCALAPPDATA%\\kiro-cli'],
    ['C:/Users/Demo/AppData/Roaming/Kiro', '%APPDATA%\\Kiro'],
    ['D:/tools/.claude', 'D:\\tools\\.claude'],
    ['\\\\qa\\share\\.claude', '\\\\qa\\share\\.claude'],
  ]) assert.equal(ui.shortenPath(input), expected)
})

test('Unix path chips remain home-relative on Mac', () => {
  const ui = uiUtils('Mozilla/5.0 (Macintosh; Intel Mac OS X)')
  assert.equal(ui.isWindowsClient(), false)
  assert.equal(ui.platform, 'macos')
  assert.equal(ui.shortenPath('/Users/demo/.claude'), '~/.claude')
})
