const assert = require('node:assert/strict')
const { test, beforeEach } = require('node:test')
const { readFileSync } = require('node:fs')
const { join } = require('node:path')
const ts = require('typescript')
const { createPinia, setActivePinia } = require('pinia')

// Load the real stores, injecting a controllable IPC boundary without a webview.
const api = {}
const modules = new Map()
function storeModule(name) {
  if (modules.has(name)) return modules.get(name)
  const source = readFileSync(join(__dirname, '../src/stores', name + '.ts'), 'utf8')
  const { outputText } = ts.transpileModule(source, {
    compilerOptions: { module: ts.ModuleKind.CommonJS, esModuleInterop: false, target: ts.ScriptTarget.ES2021 },
  })
  const exports = {}
  const load = id => id === '@/lib/api' ? api : id.startsWith('./') ? storeModule(id.slice(2)) : require(id)
  new Function('require', 'exports', outputText)(load, exports)
  modules.set(name, exports)
  return exports
}

function deferred() {
  let resolve, reject
  const promise = new Promise((yes, no) => { resolve = yes; reject = no })
  return { promise, resolve, reject }
}

beforeEach(() => {
  setActivePinia(createPinia())
  global.localStorage = { getItem: () => null, setItem() {}, removeItem() {} }
  for (const name of Object.keys(api)) delete api[name]
})

for (const [name, store, list, call] of [
  ['skills', 'useSkillsStore', 'skills', 'getPlatformSkills'],
  ['mcp', 'useMcpStore', 'servers', 'getMcpServers'],
]) {
  test(name + ' ignores stale results and errors after changing platform and directory', async () => {
    const first = deferred()
    const second = deferred()
    const model = storeModule(name)[store]()
    api[call] = (id, dir) => id === 'codex' ? first.promise : dir ? second.promise : [{ name: 'new' }]
    const a = model.selectPlatform('codex')
    const b = model.selectPlatform('qwen', '/project')
    await model.selectPlatform('qwen', '')
    second.reject(new Error('stale'))
    first.resolve([{ name: 'old' }])
    await Promise.all([a, b])
    assert.equal(model.selectedPlatformId, 'qwen')
    assert.equal(model.loadError, '')
    assert.deepEqual(model[list], [{ name: 'new' }])
    api[call] = async () => { throw { NotFound: 'invalid file' } }
    await model.selectPlatform('codex')
    assert.equal(model.loadError, 'invalid file')
    assert.deepEqual(model[list], [])
  })
}

test('MCP retains the entire edit snapshot, rejects project writes, and drops stale details', async () => {
  const mcp = storeModule('mcp').useMcpStore()
  const late = deferred()
  const original = '[mcp_servers.x]\ncommand="old"\n[mcp_servers.x.env]\nKEY="example"'
  api.getMcpServers = async () => [{ name: 'x' }]
  api.getMcpServer = () => late.promise
  await mcp.selectPlatform('codex')
  const pending = mcp.loadDetail('x')
  await mcp.selectPlatform('codex', '/repo')
  late.resolve({ config_text: original })
  await pending
  assert.deepEqual(mcp.serverDetails, {})
  await assert.rejects(mcp.createServer('x', original), /Read-only/)
  await assert.rejects(mcp.deleteServer('x'), /Read-only/)
  await mcp.selectPlatform('codex', '')
  let sent
  api.importMcpServer = async (...args) => { sent = args }
  await mcp.createServer('x', original.replace('old', 'new'), original)
  assert.deepEqual(sent, ['codex', 'x', original.replace('old', 'new'), original])
})

test('catalog shares pending reads, counts native matches, and refreshes after edits', async () => {
  const plugins = storeModule('plugins').usePluginsStore()
  const skills = storeModule('skills').useSkillsStore()
  skills.platforms = [{ id: 'qwen', display_name: 'Qwen' }]
  const catalog = deferred()
  let calls = 0
  api.searchPlugins = async () => { calls++; return catalog.promise }
  api.getQwenPlugins = async () => [{ name: 'code-helper', description: 'native' }]
  api.getPlatformSkills = async () => []
  const old = plugins.doSearch('missing')
  const latest = plugins.doSearch('code-helper')
  catalog.resolve({ items: [{ platform_id: 'qwen', name: 'docs', folder: 'internal' }], failed: ['Codex'] })
  await Promise.all([old, latest])
  assert.equal(plugins.selectedPlatformId, 'qwen')
  assert.equal(plugins.platformMatchCounts.qwen, 1)
  assert.equal(plugins.searchResults[0].kind, 'native')
  assert.deepEqual(plugins.searchFailed, ['Codex'])
  await plugins.doSearch('internal')
  assert.equal(plugins.searchResults[0].name, 'docs')
  assert.equal(calls, 1)
  await plugins.invalidateSearch()
  assert.equal(calls, 2)
  await plugins.doSearch('absent')
  assert.deepEqual(plugins.searchResults, [])
})

test('Claude Code stays selectable with no history and clears folder hints on scope changes', async () => {
  const sessions = storeModule('sessions').useSessionsStore()
  const dir = String.raw`C:\Users\测试\.claude\projects`
  api.listSessionPlatforms = async () => [{ id: 'claude-code', display_name: 'Claude Code', session_count: 0 }]
  api.listSessions = async (id, filter) => ({
    sessions: [], total: 0,
    searched_dirs: id === 'claude-code' && filter === 'all' ? [dir] : undefined,
  })
  await sessions.refreshPlatforms()
  assert.equal(sessions.selectedPlatformId, 'claude-code')
  assert.equal(sessions.platforms[0].session_count, 0)
  assert.deepEqual(sessions.searchedDirs, [dir])
  await sessions.setDirectoryFilter('D:\\workspace')
  assert.deepEqual(sessions.searchedDirs, [])
  await sessions.setDirectoryFilter(null)
  assert.deepEqual(sessions.searchedDirs, [dir])
  await sessions.selectPlatform('codex')
  assert.deepEqual(sessions.searchedDirs, [])
})

test('batch selection carries physical identities and switching scope cancels target discovery', async () => {
  const skills = storeModule('skills').useSkillsStore()
  skills.clearPlatform('dsh')
  skills.syncMode = 'symlink'
  const targets = deferred()
  api.getSyncTargets = () => targets.promise
  const pending = skills.openBatchSync([{ name: 'x', entry: 'daily.md', flat: true }, { name: 'y', entry: 'sub' }])
  assert.equal(skills.syncMode, 'copy')
  assert.equal(skills.skillsToSync[0].entry, 'daily.md')
  skills.clearPlatform('codex', '/repo')
  targets.resolve([{ id: 'qwen' }])
  await pending
  assert.equal(skills.syncPlatformModalOpen, false)
})

test('session list and search reject stale success, stale errors, and stale finally', async () => {
  const sessions = storeModule('sessions').useSessionsStore()
  const first = deferred(), second = deferred()
  api.listSessions = id => id === 'codex' ? first.promise : second.promise
  const one = sessions.selectPlatform('codex')
  const two = sessions.selectPlatform('qwen')
  first.resolve({ sessions: [{ id: 'old' }] })
  await one
  assert.equal(sessions.isLoading, true)
  assert.deepEqual(sessions.sessions, [])
  second.resolve({ sessions: [{ id: 'new' }] })
  await two
  const slow = deferred(), fast = deferred(), started = deferred()
  let generation = 0
  api.cancelSessionSearch = async () => ++generation
  api.searchSessionMessages = (_, q) => { started.resolve(); return q === 'old' ? slow.promise : fast.promise }
  const old = sessions.doSearch('old')
  await started.promise
  const current = sessions.doSearch('new')
  slow.reject(new Error('obsolete'))
  await old
  assert.equal(sessions.isSearching, true)
  assert.equal(sessions.searchError, '')
  sessions.clearSearch()
  fast.resolve({ groups: [{ session_id: 'stale' }], next: null, failed: 0 })
  await current
  assert.equal(sessions.searchQuery, '')
  assert.deepEqual(sessions.searchResults, [])
  assert.equal(sessions.isSearching, false)
})

test('session filters, partial failures, expansion and page boundaries survive each request', async () => {
  const sessions = storeModule('sessions').useSessionsStore()
  sessions.selectedPlatformId = 'codex'
  sessions.selectedPathFilter = '/repo'
  sessions.searchRole = 'user'
  sessions.searchDays = 7
  sessions.searchExtras = true
  api.cancelSessionSearch = async () => 3
  const requests = []
  api.searchSessionMessages = async (_, q, options) => {
    requests.push(options)
    const group = { session_id: 'a', count: 3, hits: [{ ordinal: 1 }, { ordinal: 2 }] }
    if (options.sessionId) return { groups: [{ ...group, hits: [{ ordinal: 3 }] }], failed: 0 }
    if (options.offset) return { groups: [group, { ...group, session_id: 'b' }], next: null, failed: 0 }
    return { groups: [group], next: 44, failed: 1 }
  }
  await sessions.doSearch('测试')
  await sessions.doSearch('测试', false, sessions.searchResults[0])
  await sessions.doSearch('测试', true)
  assert.deepEqual(sessions.searchResults.map(r => r.session_id), ['a', 'b'])
  assert.deepEqual(sessions.searchResults[0].hits.map(h => h.ordinal), [1, 2, 3])
  assert.equal(sessions.searchFailed, 1)
  assert.equal(requests[1].hitOffset, 2)
  assert.equal(requests[2].offset, 44)
  for (const r of requests) {
    assert.equal(r.pathFilter, '/repo')
    assert.equal(r.role, 'user')
    assert.equal(r.days, 7)
    assert.equal(r.extras, true)
  }
})

test('a refresh finishing during a new selection cannot dismiss its spinner', async () => {
  const sessions = storeModule('sessions').useSessionsStore()
  const platforms = deferred(), list = deferred()
  api.listSessionPlatforms = () => platforms.promise
  api.listSessions = () => list.promise
  const refresh = sessions.refreshPlatforms()
  const next = sessions.selectPlatform('codex')
  platforms.resolve([{ id: 'codex' }])
  await refresh
  assert.equal(sessions.isLoading, true)
  list.resolve({ sessions: [{ id: 'correct' }] })
  await next
  assert.equal(sessions.isLoading, false)
  assert.equal(sessions.sessions[0].id, 'correct')
})

test('Accounts ignores retired usage settings, preserves Claude profiles and queries the two official providers', async () => {
  const calls = []
  const settings = { listening: { 'claude-code': true, kiro: true, codex: false, deepseek: true } }
  localStorage.getItem = () => 'kiro'
  api.getUsageMonitorSettings = api.setUsageSelectedAgent = async () => settings
  api.listSwitchProfiles = async agent => {
    calls.push('profiles/' + agent)
    return { profiles: [{ id: 'stored' }] }
  }
  api.getCodexTrayUsage = async force => {
    calls.push('codex/' + force)
    return { usage: { usage_windows: [] }, last_query_at: 20 }
  }
  api.getDeepseekSettings = async () => ({ has_key: true })
  api.getDeepseekUsage = async () => { calls.push('balance'); return { fetched_at: 21 } }
  const model = storeModule('switch').useSwitchStore()
  await model.loadSelectedAgent()
  assert.equal(model.selectedAgent, 'codex')
  assert.deepEqual(calls, [])
  await model.selectAgent('kiro')
  assert.equal(model.selectedAgent, 'codex')
  await model.refreshCodexUsage(true)
  assert.equal(model.codexUsageLastQuery, 20000)
  await model.selectAgent('claude-code')
  assert.equal(model.profiles[0].id, 'stored')
  assert.equal(model.isAgentListened('claude-code'), false)
  await model.selectAgent('deepseek')
  assert.equal(model.deepseekUsageLastQuery, 21000)
  assert.deepEqual(calls, ['codex/true', 'profiles/claude-code', 'balance'])
})

test('DeepSeek manual refresh re-checks credentials and reports skip without querying when missing', async () => {
  let hasKey = false
  let settingsCalls = 0
  let usageCalls = 0
  api.getUsageMonitorSettings = api.setUsageSelectedAgent = async () => ({ listening: { codex: false, deepseek: false } })
  api.listSwitchProfiles = async () => ({ profiles: [] })
  api.getDeepseekSettings = async () => {
    settingsCalls += 1
    return { has_key: hasKey }
  }
  api.getDeepseekUsage = async () => {
    usageCalls += 1
    return { fetched_at: 42 }
  }
  const model = storeModule('switch').useSwitchStore()
  await model.selectAgent('deepseek')
  assert.equal(await model.refreshDeepseekUsage(true), false)
  assert.equal(settingsCalls, 1)
  assert.equal(usageCalls, 0)
  assert.equal(model.deepseekUsageError, null)
  assert.equal(model.deepseekUsageLastQuery, 0)

  hasKey = true
  assert.equal(await model.refreshDeepseekUsage(true), true)
  assert.equal(settingsCalls, 2)
  assert.equal(usageCalls, 1)
  assert.equal(model.deepseekUsageLastQuery, 42000)
})
