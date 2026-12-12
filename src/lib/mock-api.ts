/**
 * Mock API for browser-only debugging (no Tauri backend).
 * Provides fake data for all API functions so the UI can be
 * developed and tested in a regular browser via `npm run dev:web`.
 */

import type { SupportedAgentInfo, SearchPage, SessionSearchOptions, SearchHit } from './api'

// ---- Fake data generators ----

const PLATFORMS = [
  {
    id: 'codex',
    display_name: 'Codex',
    skill_dir: '~/.agents/skills',
    skill_count: 8,
  },
  {
    id: 'claude-code',
    display_name: 'Claude Code',
    skill_dir: '~/.claude/skills',
    skill_count: 12,
  },
  {
    id: 'cursor',
    display_name: 'Grok Build IDE',
    skill_dir: '~/.cursor/skills',
    skill_count: 3,
  },
  {
    id: 'antigravity',
    display_name: 'Antigravity',
    skill_dir: '~/.gemini/config/skills',
    skill_count: 4,
  },
  {
    id: 'grok-build',
    display_name: 'Grok Build TUI',
    skill_dir: '~/.grok/skills',
    skill_count: 2,
  },
  {
    id: 'kimi-code',
    display_name: 'Kimi Code',
    skill_dir: '~/.kimi-code/skills',
    skill_count: 6,
  },
  {
    id: 'qwen',
    display_name: 'Qwen Code',
    skill_dir: '~/.qwen/skills',
    skill_count: 3,
  },
  {
    id: 'zcode',
    display_name: 'ZCode',
    skill_dir: '~/.zcode/skills',
    skill_count: 2,
  },
  {
    id: 'workbuddy',
    display_name: 'WorkBuddy',
    skill_dir: '~/.workbuddy/skills',
    skill_count: 3,
  },
  {
    id: 'dsh',
    display_name: 'DeepSeek Harness',
    skill_dir: '~/.dsh/skills',
    skill_count: 4,
  },
  {
    id: 'pi',
    display_name: 'Pi',
    skill_dir: '~/.pi/agent/skills',
    skill_count: 2,
  },
  {
    id: 'omp',
    display_name: 'Oh My Pi',
    skill_dir: '~/.omp/agent/skills',
    skill_count: 2,
  },
  {
    id: 'opencode',
    display_name: 'OpenCode',
    skill_dir: '~/.config/opencode/skills',
    skill_count: 2,
  },
]

function makeSkills(platformId: string) {
  const base = [
    { name: 'code-review', folder: '', description: 'Automated code review with best practices', version: '1.2.0', total_size: 4521, is_symlink: false },
    { name: 'refactor', folder: '', description: 'Intelligent code refactoring suggestions', version: '0.8.1', total_size: 12040, is_symlink: false },
    { name: 'test-gen', folder: '', description: 'Generate unit tests from code', version: '2.0.0', total_size: 8765, is_symlink: false },
    { name: 'doc-writer', folder: '', description: 'Auto-generate documentation from code', version: '1.0.3', total_size: 3201, is_symlink: false },
    { name: 'translate', folder: 'i18n', description: 'Translate strings to multiple languages', version: '0.5.0', total_size: 2150, is_symlink: false },
    { name: 'locale-check', folder: 'i18n', description: 'Check for missing locale keys', version: null, total_size: 980, is_symlink: false },
    { name: 'api-scaffold', folder: 'backend', description: 'Scaffold REST API endpoints', version: '3.1.0', total_size: 45000, is_symlink: false },
    { name: 'db-migrate', folder: 'backend', description: 'Generate database migration files', version: '1.4.2', total_size: 6700, is_symlink: true },
  ]
  if (platformId === 'codex') return base.slice(0, 5)
  if (platformId === 'cursor') return base.slice(0, 3)
  return base
}

function makeSkillDetail(name: string) {
  return {
    name,
    platform_id: 'claude-code',
    description: `This is a mock description for the "${name}" skill. It provides various automation capabilities.`,
    version: '1.2.0',
    total_size: 12345,
    is_symlink: false,
    files: ['SKILL.md', 'index.ts', 'config.json', 'utils/helper.ts'],
  }
}

const MCP_PLATFORMS = [
  { id: 'codex', display_name: 'Codex', server_count: 3, config_path: '~/.codex/config.toml', format: 'toml' },
  { id: 'claude-code', display_name: 'Claude Code', server_count: 4, config_path: '~/.claude.json', format: 'json' },
  { id: 'cursor', display_name: 'Grok Build IDE', server_count: 2, config_path: '~/.cursor/mcp.json', format: 'json' },
  { id: 'antigravity', display_name: 'Antigravity', server_count: 2, config_path: '~/.gemini/config/mcp_config.json', format: 'json' },
  { id: 'grok-build', display_name: 'Grok Build TUI', server_count: 1, config_path: '~/.grok/config.toml', format: 'toml' },
  { id: 'kimi-code', display_name: 'Kimi Code', server_count: 2, config_path: '~/.kimi-code/mcp.json', format: 'json' },
  { id: 'qwen', display_name: 'Qwen Code', server_count: 1, config_path: '~/.qwen/settings.json', format: 'json' },
  { id: 'zcode', display_name: 'ZCode', server_count: 1, config_path: '~/.zcode/cli/config.json', format: 'json' },
  { id: 'workbuddy', display_name: 'WorkBuddy', server_count: 2, config_path: '~/.workbuddy/mcp.json', format: 'json' },
  { id: 'omp', display_name: 'Oh My Pi', server_count: 1, config_path: '~/.omp/agent/mcp.json', format: 'json' },
  { id: 'opencode', display_name: 'OpenCode', server_count: 1, config_path: '~/.config/opencode/opencode.json', format: 'json' },
]

const CLAUDE_PLUGINS = [
  { id: 'frontend-design@claude-plugins-official', name: 'frontend-design', marketplace: 'claude-plugins-official', version: '1.0.0', scope: 'user', enabled: true, manageable: true, description: 'Frontend design skill for UI/UX implementation', install_path: '~/.claude/plugins/cache/claude-plugins-official/frontend-design/1.0.0' },
  { id: 'rust-analyzer-lsp@claude-plugins-official', name: 'rust-analyzer-lsp', marketplace: 'claude-plugins-official', version: '1.0.0', scope: 'user', enabled: true, manageable: true, description: 'Rust language server for code intelligence and analysis', install_path: '~/.claude/plugins/cache/claude-plugins-official/rust-analyzer-lsp/1.0.0' },
  { id: 'codex@openai-codex', name: 'codex', marketplace: 'openai-codex', version: '1.0.2', scope: 'user', enabled: true, manageable: true, description: 'Use Codex from Claude Code to review code or delegate tasks.', install_path: '~/.claude/plugins/cache/openai-codex/codex/1.0.2' },
  { id: 'claude-mem@thedotmack', name: 'claude-mem', marketplace: 'thedotmack', version: '13.8.0', scope: 'user', enabled: false, manageable: true, description: 'Memory compression system for Claude Code', install_path: '~/.claude/plugins/cache/thedotmack/claude-mem/13.8.0' },
  { id: 'team-review@company', name: 'team-review', marketplace: 'company', version: '2.4.0', scope: 'managed', enabled: true, manageable: false, description: 'Organization-managed review policies and hooks', install_path: '' },
]

const PROJECT_CLAUDE_PLUGINS = [
  { id: 'review-workflow@team-tools', name: 'review-workflow', marketplace: 'team-tools', version: '1.1.0', scope: 'project', enabled: true, manageable: false, description: 'Project-specific review commands and hooks', install_path: '/Users/demo/.claude/plugins/review-workflow' },
]

const ZCODE_PLUGINS = [
  { id: 'superpowers@zcode-plugins-official', name: 'superpowers', marketplace: 'zcode-plugins-official', version: '0.1.0', description: 'A collection of agentic skills and workflows for ZCode.', author: 'z.ai', installed: true, skill_count: 14, command_count: 3, hook_count: 1, install_path: '/Users/demo/.zcode/cli/plugins/cache/zcode-plugins-official/superpowers/0.1.0' },
  { id: 'frontend-design@zcode-plugins-official', name: 'frontend-design', marketplace: 'zcode-plugins-official', version: '1.2.0', description: 'Frontend design skill for UI/UX implementation.', author: 'z.ai', installed: false, skill_count: 2, command_count: 0, hook_count: 0, install_path: '/Users/demo/.zcode/cli/plugins/cache/zcode-plugins-official/frontend-design/1.2.0' },
]

// Qwen Code extensions serialize camelCase (see qwen_plugin.rs).
const QWEN_PLUGINS = [
  { id: 'qwen-web-search', name: 'qwen-web-search', version: '0.3.1', description: 'Web search tools for Qwen Code.', mcpServerCount: 1, skillCount: 0, commandCount: 2, agentCount: 0, installPath: '/Users/demo/.qwen/extensions/qwen-web-search' },
  { id: 'code-helper', name: 'code-helper', version: '1.0.0', description: 'Extra skills, commands and agents for everyday coding.', mcpServerCount: 0, skillCount: 3, commandCount: 1, agentCount: 2, installPath: '/Users/demo/.qwen/extensions/code-helper' },
]

function makeMcpServers(platformId: string) {
  const servers = [
    { name: 'github', summary: 'GitHub API integration' },
    { name: 'filesystem', summary: 'Local filesystem access' },
    { name: 'postgres', summary: 'PostgreSQL database queries' },
    { name: 'web-search', summary: 'Web search via DuckDuckGo' },
  ]
  return platformId === 'cursor' ? servers.slice(0, 2) : servers
}

// Order mirrors platform/registry.rs (session subset).
const SESSION_PLATFORMS = [
  { id: 'codex', display_name: 'Codex', session_count: 5 },
  { id: 'claude-code', display_name: 'Claude Code', session_count: 28 },
  { id: 'cursor', display_name: 'Grok Build IDE', session_count: 3 },
  { id: 'antigravity', display_name: 'Antigravity', session_count: 6 },
  { id: 'grok', display_name: 'Grok Build TUI', session_count: 2 },
  { id: 'kimi', display_name: 'Kimi Code', session_count: 4 },
  { id: 'qwen', display_name: 'Qwen Code', session_count: 2 },
  { id: 'zcode', display_name: 'ZCode', session_count: 3 },
  { id: 'workbuddy', display_name: 'WorkBuddy', session_count: 2 },
  { id: 'kiro', display_name: 'Kiro', session_count: 3 },
  { id: 'dsh', display_name: 'DeepSeek Harness', session_count: 2 },
  { id: 'pi', display_name: 'Pi', session_count: 1 },
  { id: 'omp', display_name: 'Oh My Pi', session_count: 1 },
  { id: 'opencode', display_name: 'OpenCode', session_count: 2 },
]

function makeSessions(offset: number, limit: number, platformId = 'claude-code') {
  const total = SESSION_PLATFORMS.find(p => p.id === platformId)?.session_count ?? 28
  const sessions = []
  for (let i = offset; i < Math.min(offset + limit, total); i++) {
    sessions.push({
      id: `session-${i}`,
      platform_id: platformId,
      title: i === 0 ? 'Vue 3 frontend refactor' : i === 1 ? 'Fix auth token refresh' : `Session #${i + 1}`,
      project_path: i % 3 === 0 ? '/Users/demo/projects/agent-hub' : i % 3 === 1 ? '/Users/demo/projects/api-server' : '',
      model: i % 2 === 0 ? 'claude-sonnet-4' : 'claude-opus-4',
      tokens_used: Math.floor(Math.random() * 50000) + 1000,
      started_at: Date.now() / 1000 - Math.floor(Math.random() * 86400 * 7),
      updated_at: Date.now() / 1000 - Math.floor(Math.random() * 3600 * 24),
    })
  }
  return {
    sessions,
    total,
    offset,
    has_more: offset + limit < total,
    paths: ['all', 'unknown', '/Users/demo/projects/agent-hub', '/Users/demo/projects/api-server'],
  }
}

const SWITCH_PROFILES = {
  profiles: [
    { id: 'prof-1', note: 'Personal account', key: 'sk-ant-...Xm3k', is_active: true, saved_at: '2025-12-01T10:30:00Z' },
    { id: 'prof-2', note: 'Work account', key: 'sk-ant-...9pBz', is_active: false, saved_at: '2025-11-15T08:20:00Z' },
    { id: 'prof-3', note: '', key: 'sk-ant-...qR7n', is_active: false, saved_at: '2025-10-22T14:45:00Z' },
  ],
  current_key: 'sk-ant-...Xm3k',
}

// ---- Simulate async delay ----
function delay(ms = 150): Promise<void> {
  return new Promise(resolve => setTimeout(resolve, ms + Math.random() * 100))
}

// ---- Mock implementations of all API functions ----

// Skills / Platforms
export async function listPlatforms() {
  await delay()
  return PLATFORMS.map(p => ({
    ...p, workspace_skill_dir: p.id === 'antigravity' ? '.agents/skills'
      : p.id === 'opencode' ? '.opencode/skills' : p.skill_dir.replace(/^~\//, '').replace('/agent/', '/'),
  }))
}
export async function getPlatformSkills(platformId: string, workspaceDir?: string) {
  await delay()
  return workspaceDir ? makeSkills(platformId).slice(0, 2) : makeSkills(platformId)
}
export async function getSkillDetail(_platformId: string, skillName: string, _folder: string, workspaceDir?: string) {
  await delay(200); return makeSkillDetail(skillName)
}
export async function openSkillFolder() { await delay(200) }
export async function getSyncTargets(id: string) { await delay(); return PLATFORMS.filter(p => p.id !== id).map(p => ({ id: p.id, display_name: p.display_name })) }
export async function syncSkill(_sourcePlatformId?: string, _targetPlatformId?: string, _skillName?: string, _folder?: string, _overwrite?: boolean, _mode?: 'symlink' | 'copy') { await delay(500); return { success: true } }
export async function syncFolder() { await delay(500); return { success: true } }
export const refreshPlatforms = listPlatforms
export async function refreshPlatformSkills(platformId: string) { await delay(); return makeSkills(platformId) }
export async function getLocale() { return localStorage.getItem('ah-locale') || 'zh-CN' }
export async function setLocale(locale: string) { localStorage.setItem('ah-locale', locale) }
export async function searchSkills(query: string, workspaceDir?: string) {
  await delay()
  return makeSkills('claude-code')
    .filter(s => s.name.includes(query) || (s.description || '').includes(query))
    .map(s => ({ skill_name: s.name, folder: s.folder, platform_id: 'claude-code', platform_name: 'Claude Code', description: s.description }))
}
export async function searchPlugins(query: string, workspaceDir?: string) {
  await delay()
  const q = query.toLowerCase()
  const results: any[] = []
  for (const p of PLATFORMS) {
    const skills = (workspaceDir ? makeSkills(p.id).slice(0, 2) : makeSkills(p.id)).filter(s => s.name.toLowerCase().includes(q) || (s.description || '').toLowerCase().includes(q))
    for (const s of skills) {
      results.push({
        platform_id: p.id,
        platform_name: p.display_name,
        kind: 'skill',
        name: s.name,
        folder: s.folder || null,
        description: s.description || '',
      })
    }
  }
  for (const p of MCP_PLATFORMS) {
    const servers = makeMcpServers(p.id)
    for (const server of (workspaceDir ? servers.slice(0, 1) : servers)) {
      if ([server.name, server.summary].some(value => value.toLowerCase().includes(q))) {
        results.push({ platform_id: p.id, platform_name: p.display_name, kind: 'mcp', name: server.name, description: server.summary })
      }
    }
  }
  return { items: results, failed: [] }
}
export async function readSkillFile(_platformId: string, _skillName: string, _folder: string, filePath: string, _workspaceDir?: string) {
  await delay()
  if (filePath.endsWith('.md')) {
    return `# ${_skillName}\n\nThis is a mock SKILL.md file.\n\n## Usage\n\nRun the skill with:\n\n\`\`\`bash\n/skill ${_skillName}\n\`\`\`\n\n## Configuration\n\nNo configuration required.\n`
  }
  if (filePath.endsWith('.json')) {
    return JSON.stringify({ name: _skillName, version: '1.0.0', description: 'Mock config' }, null, 2)
  }
  return `// Mock content for ${filePath}\nexport function main() {\n  console.log("Hello from ${_skillName}");\n}\n`
}
export async function deleteSkill() { await delay() }

// MCP
export async function listMcpPlatforms(workspaceDir?: string) {
  await delay()
  if (!workspaceDir) return MCP_PLATFORMS
  return MCP_PLATFORMS.map(platform => ({
    ...platform,
    server_count: 1,
    config_path: platform.id === 'claude-code'
      ? `${workspaceDir}/.mcp.json`
      : `${workspaceDir}/.cursor/mcp.json`,
  }))
}
export async function getMcpServers(platformId: string, workspaceDir?: string) {
  await delay()
  return workspaceDir ? makeMcpServers(platformId).slice(0, 1) : makeMcpServers(platformId)
}
export async function getMcpServer(_platformId: string, name: string, _workspaceDir?: string) {
  await delay()
  const configs: Record<string, any> = {
    github: { command: 'npx', args: ['-y', '@modelcontextprotocol/server-github'], env: { GITHUB_TOKEN: 'ghp_xxx' } },
    filesystem: { command: 'npx', args: ['-y', '@modelcontextprotocol/server-filesystem', '/home/user'] },
    postgres: { command: 'npx', args: ['-y', '@modelcontextprotocol/server-postgres', 'postgresql://localhost/mydb'] },
    'web-search': { command: 'npx', args: ['-y', '@anthropic/mcp-server-web-search'] },
  }
  const config = configs[name] || {}
  if (_platformId === 'codex') {
    const text = '[mcp_servers.' + name + ']\ncommand = "npx"\nargs = ' + JSON.stringify(config.args || []) +
      (config.env ? '\n[mcp_servers.' + name + '.env]\nGITHUB_TOKEN = "ghp_xxx"\n' : '')
    return { config_text: text, preview: text.replace('ghp_xxx', '••••'), format: 'toml' }
  }
  return { config_text: JSON.stringify(config, null, 2), preview: JSON.stringify({ command: config.command, args: ['••••'] }, null, 2), format: 'json' }
}
export async function saveMcpServer() { await delay() }
export async function deleteMcpServer() { await delay() }
export async function importMcpServer() { await delay() }

// Claude Code native plugins
export async function listClaudePlugins(workspaceDir?: string) {
  await delay()
  return (workspaceDir ? PROJECT_CLAUDE_PLUGINS : CLAUDE_PLUGINS).map(plugin => ({ ...plugin }))
}
export async function setClaudePluginEnabled(pluginId: string, scope: string, enabled: boolean) {
  await delay(400)
  const plugin = CLAUDE_PLUGINS.find(item => item.id === pluginId && item.scope === scope)
  if (!plugin || !plugin.manageable) throw new Error('Plugin scope is read-only')
  plugin.enabled = enabled
}

// ZCode marketplace plugins (read-only)
export async function getZCodePlugins() {
  await delay()
  return ZCODE_PLUGINS.map(plugin => ({ ...plugin }))
}

// Qwen Code extensions (read-only)
export async function getQwenPlugins() {
  await delay()
  return QWEN_PLUGINS.map(plugin => ({ ...plugin }))
}

// Sessions
export async function listSessionPlatforms(pathFilter?: string) {
  await delay()
  if (pathFilter && pathFilter !== 'all') {
    return SESSION_PLATFORMS.map(p => ({
      ...p,
      session_count: makeSessions(0, p.session_count, p.id).sessions.filter(s => matchesPath(s.project_path, pathFilter)).length,
    }))
  }
  return SESSION_PLATFORMS
}
function matchesPath(path: string, filter: string) {
  return !filter || filter === 'all' || (filter === 'unknown' ? !path : path === filter)
}

export async function listSessions(platformId: string, pathFilter: string, offset: number, limit: number) {
  await delay(200)
  const page = makeSessions(0, 100, platformId)
  const sessions = page.sessions.filter(s => matchesPath(s.project_path, pathFilter))
  return { ...page, sessions: sessions.slice(offset, offset + limit), total: sessions.length, offset, has_more: offset + limit < sessions.length }
}
export async function listSessionTerminals() {
  await delay()
  return [
    { id: 'iterm2', display_name: 'iTerm2', available: true },
    { id: 'terminal-default', display_name: 'Terminal', available: true },
    { id: 'wezterm', display_name: 'WezTerm', available: false },
  ]
}
export async function resumeSession() { await delay(300); return 'claude --resume session-0' }
export async function getSessionResumePreview(platformId: string, sessionId: string) {
  await delay(300)
  const commands: Record<string, string> = {
    codex: `codex resume ${sessionId}`,
    cursor: `cursor-agent --resume=${sessionId}`,
    grok: `grok --resume ${sessionId}`,
    pi: `pi --session ${sessionId}`,
  }
  return {
    command: `cd '/Users/demo/projects/agent-hub' && ${commands[platformId] ?? `claude --resume ${sessionId}`}`,
    last_user_message: '帮我把这个 Vue 3 组件重构成组合式函数,逻辑复用性太差了。',
    last_assistant_message: '已完成重构,逻辑抽到了 useSessionList 里,组件只负责渲染。',
  }
}
export async function getSessionMessages(_platformId?: string, _sessionId?: string, offset = 0, limit = 500) {
  await delay();
  const now = Date.now();
  return [
    { role: 'user', content: '<system-reminder data-role="user-context">\n<user_info>\nOS Version: darwin\nWorkspace Folder: /Users/demo/projects/agent-hub\n</user_info>\n</system-reminder>\n<user_query>关于页面，月亮和太阳，请在亮色下展示太阳，暗色下展示月亮。\n电玩城投篮，不需要保留着篮筐不动的关卡了，直接删除这关吧。还有整体的界面，能不能再优化</user_query>', timestamp: now - 3600 * 1000 },
    { role: 'assistant', content: '- **倒计时紧急态**：剩余 ≤10 秒时数字变红\n- **瞄准角度**：场景右上角实时显示当前角度（如 `90°`）\n- **筐速难度**：关卡卡片右上角用 5 档圆点显示篮筐移动速度\n- **反馈动画**：`READY` / `SHOT` / `+3` / `CLEAR` 等场景反馈文字新增弹出动画（连续相同文案也会重新触发，`globals.css` 新增 `feedback-pop`）\n- **细节**：过关浮层提示「即将进入 L{n}」，按钮文案统一为中文（重新开局 / 重试本关）\n\n另外更新了项目记忆——里面还是旧的 Nuxt 3 技术栈记录，已更正为 Next.js 15。\n\n可以 `npm run dev` 后到 `/game/basketball` 看效果。如果想让第 1 关难度更低一点（比如筐速更慢、振幅更小），告诉我再调。', thinking: '用户要改关于页的日月图标，还要删掉投篮的静止关卡。先定位文件。', timestamp: now - 3540 * 1000 },
    { role: 'assistant', content: '月亮/太阳就是 header 的主题切换按钮。接下来看篮球游戏的关卡和界面代码。', thinking: '关于页的图标已经对上了，接着处理篮球关卡。', timestamp: now - 3480 * 1000 },
    { role: 'assistant', content: '现在看 tailwind 配置了解可用的主题色，然后规划改动。', thinking: '关卡删除点已经找到，再看一下整体配色。', timestamp: now - 3420 * 1000 },
    { role: 'user', content: '首先，当页面滚动条开始滑动后，顶部的导航栏不要这么高了，极致的缩小一点，成小图标，至少高度得减少一半，还有这个 Prompt 的工具，我希望他最好能在一屏上展示完成，不要这么多复杂的东西，这是一个非常实用快速的工具，还有上面这些提示，请你都把它放到边边角角好吗，设置 API Key就不要单独给了，直接在右下角展示配置按钮不就好了', timestamp: now - 3360 * 1000 },
    { role: 'user', content: '先改主题按钮吧。', timestamp: now - 3300 * 1000 },
    { role: 'user', content: '篮筐那关也一起删了。', timestamp: now - 3240 * 1000 },
    { role: 'assistant', content: '主题按钮和静止关卡都改好了。', timestamp: now - 3180 * 1000 },
  ].slice(offset, offset + limit)
}
export async function deleteSession() { await delay(200) }
export async function deleteSessions(_platformId: string, sessionIds: string[]) {
  await delay(300)
  return { deleted: sessionIds.length, failed: [] }
}
export async function exportSessionsHtml(
  platformId: string,
  sessionIds: string[],
  outputPath: string,
  locale: string,
) {
  await delay(300)
  const isZh = locale.toLowerCase().startsWith('zh')
  const title = isZh ? '会话记录' : 'Session Transcript'
  const sessions = sessionIds.map((id, index) => `
    <section>
      <h2>${isZh ? '示例会话' : 'Sample session'} ${index + 1}</h2>
      <p><strong>${isZh ? '用户' : 'User'}：</strong>${id}</p>
      <p><strong>Agent：</strong>${isZh ? '这是浏览器调试模式生成的导出预览。' : 'This export preview was generated in web debug mode.'}</p>
    </section>`).join('')
  const html = `<!doctype html><html lang="${isZh ? 'zh-CN' : 'en'}"><meta charset="utf-8"><title>${title}</title><style>body{max-width:900px;margin:40px auto;padding:0 20px;font:16px/1.7 system-ui;color:#1e2a32}section{margin:20px 0;padding:20px;border:1px solid #ddd;border-radius:4px;background:#fff}</style><body><h1>${title}</h1><p>${platformId}</p>${sessions}</body></html>`
  if (typeof document !== 'undefined') {
    const url = URL.createObjectURL(new Blob([html], { type: 'text/html;charset=utf-8' }))
    const link = document.createElement('a')
    link.href = url
    link.download = outputPath
    document.body.appendChild(link)
    link.click()
    link.remove()
    window.setTimeout(() => URL.revokeObjectURL(url), 0)
  }
  return { path: outputPath, session_count: sessionIds.length, message_count: sessionIds.length * 2 }
}
export async function getSessionMessageStats(_platformId: string, _sessionId: string) {
  await delay()
  return { total: 8, user: 4, assistant: 4 }
}
export async function getSessionStats(days: number, _pathFilter?: string) {
  await delay(300)
  const scale = days <= 1 ? 0.2 : days <= 7 ? 0.6 : 1
  const agents = SESSION_PLATFORMS.map((platform, index) => {
    const sessionCount = Math.max(1, Math.round(platform.session_count * scale))
    const user = sessionCount * (4 + (index % 5))
    const assistant = sessionCount * (4 + ((index + 2) % 5))
    return {
      platform_id: platform.id,
      display_name: platform.display_name,
      session_count: sessionCount,
      messages: { total: user + assistant, user, assistant },
      last_active_at: Date.now() - index * 3600 * 1000,
      failed_sessions: 0,
    }
  })
  const totals = agents.reduce(
    (acc, agent) => ({
      total: acc.total + agent.messages.total,
      user: acc.user + agent.messages.user,
      assistant: acc.assistant + agent.messages.assistant,
    }),
    { total: 0, user: 0, assistant: 0 },
  )
  return {
    days,
    since: Date.now() - days * 86400 * 1000,
    generated_at: Date.now(),
    session_count: agents.reduce((sum, agent) => sum + agent.session_count, 0),
    totals,
    agents: agents.sort((a, b) => b.messages.total - a.messages.total),
    inactive_agents: days <= 1 ? 4 : 1,
  }
}
let generation = 0
export async function cancelSessionSearch() { return ++generation }
export async function searchSessionMessages(platformId: string, query: string, options: SessionSearchOptions, request: number): Promise<SearchPage> {
  const q = query.trim().toLowerCase()
  const messages = await getSessionMessages()
  if (request !== generation) throw new Error('search_cancelled')
  const groups: SearchPage['groups'] = []
  const rows = makeSessions(0, 100, platformId).sessions
  for (const session of rows.slice(options.offset)) {
    if (options.sessionId && session.id !== options.sessionId) continue
    if (!matchesPath(session.project_path, options.pathFilter)) continue
    if (options.days && session.updated_at * 1000 < Date.now() - options.days * 86400000) continue
    const metadata = !options.role && [session.title, session.project_path, session.id, session.model].some(text => text.toLowerCase().includes(q))
    const hits: SearchHit[] = []
    if (!options.titlesOnly) messages.forEach((m, ordinal) => {
      if (options.role && options.role !== m.role) return
      const field = m.content.toLowerCase().includes(q) ? 'content' : options.extras && m.thinking?.toLowerCase().includes(q) ? 'thinking' : null
      if (!field) return
      const body = m[field] || ''
      const pos = body.toLowerCase().indexOf(q)
      hits.push({ field, role: m.role, ordinal, timestamp: m.timestamp, snippet: body.slice(Math.max(0, pos - 60), pos + q.length + 80) })
    })
    if (metadata || hits.length) groups.push({
      platform_id: platformId, session_id: session.id, session_title: session.title, project_path: session.project_path,
      count: hits.length, hits: options.sessionId ? hits.slice(options.hitOffset) : hits.slice(0, 2), metadata,
    })
  }
  return { groups, next: null, failed: 0 }
}

// Trash
export async function listTrash() { await delay(); return [{ id: 'trash-1', name: 'old-skill', platform_id: 'claude-code' }] }
export async function restoreTrashItem() { await delay() }
export async function permanentlyDeleteTrashItem() { await delay() }
export async function emptyTrash() { await delay() }

// Monitor
export async function getActiveSessions() { await delay(); return [] }
export async function getMonitorConfig() { await delay(); return { notificationEnabled: false, notificationCooldownSecs: 300 } }
export async function setMonitorConfig() { await delay() }
export async function setMonitorPolling() { await delay() }
export async function forcePollMonitor() { await delay() }
export async function configureHooks() { await delay() }
export async function removeHooks() { await delay() }
export async function getHooksStatus() { await delay(); return {} }

// Switch
export async function listSwitchProfiles() { await delay(); return SWITCH_PROFILES }
export async function saveCurrentAuthProfile() { await delay() }
export async function addAuthProfile() { await delay() }
export async function switchAuthProfile() { await delay() }
export async function updateAuthProfileNote() { await delay() }
export async function deleteAuthProfile() { await delay() }
export async function getAuthProfileContent() { await delay(); return 'sk-ant-api03-mock-key-content...' }
export async function updateAuthProfileContent() { await delay() }
export async function clearActiveAuth() { await delay() }
export async function deleteActiveAuth() { await delay() }
export async function getCodexUsage() {
  await delay()
  // Simulate a Free plan: only a monthly primary window, no 5h/7d secondary.
  return {
    account_name: 'codex@example.com',
    plan_type: 'free',
    usage_windows: [
      { used_percent: 5, remaining_percent: 95, reset_after_seconds: 2505600, reset_at: 1782799999, window_seconds: 2592000 },
    ],
    primary_window: { used_percent: 5, remaining_percent: 95, reset_after_seconds: 2505600, reset_at: 1782799999, window_seconds: 2592000 },
    secondary_window: null,
    reset_credits: { available_count: 1 },
  }
}
export async function getCodexResetCredits() {
  await delay()
  // Simulate multiple banked credits to exercise the per-card layout:
  //   - one available, expiring in ~28d (the soonest one)
  //   - one already redeemed
  const availGranted = new Date(Date.now() - 2 * 86400_000).toISOString()
  const availExpires = new Date(Date.now() + 28 * 86400_000).toISOString()
  const usedGranted = new Date(Date.now() - 10 * 86400_000).toISOString()
  return {
    available_count: 1,
    next_expires_at: availExpires,
    credits: [
      {
        status: 'available',
        expires_at: availExpires,
        granted_at: availGranted,
        title: 'Full reset (Weekly + 5 hr)',
      },
      {
        status: 'redeemed',
        expires_at: null,
        granted_at: usedGranted,
        title: 'Full reset (Weekly + 5 hr)',
      },
    ],
  }
}
// In-memory mock cache mirrors the real 10-minute backend TTL.
const MOCK_USAGE_TTL_MS = 10 * 60 * 1000
let mockCodexTray: { at: number; data: any } | null = null

function mockCacheFresh(entry: { at: number } | null) {
  return Boolean(entry && Date.now() - entry.at < MOCK_USAGE_TTL_MS)
}

export async function getCodexTrayUsage(force = false) {
  if (!force && mockCacheFresh(mockCodexTray)) {
    return structuredClone(mockCodexTray!.data)
  }
  await delay()
  const now = Math.floor(Date.now() / 1000)
  const expiries = [46, 118, 190, 262].map(hours => new Date(Date.now() + hours * 3600_000).toISOString())
  const payload = {
    usage: {
      account_name: 'codex@example.com',
      plan_type: 'plus',
      usage_windows: [
        { used_percent: 39, remaining_percent: 61, reset_after_seconds: 7740, reset_at: now + 7740, window_seconds: 18000 },
        { used_percent: 61, remaining_percent: 39, reset_after_seconds: 291600, reset_at: now + 291600, window_seconds: 604800 },
        { used_percent: 12, remaining_percent: 88, reset_after_seconds: 1209600, reset_at: now + 1209600, window_seconds: 2592000 },
      ],
      primary_window: { used_percent: 39, remaining_percent: 61, reset_after_seconds: 7740, reset_at: now + 7740, window_seconds: 18000 },
      secondary_window: { used_percent: 61, remaining_percent: 39, reset_after_seconds: 291600, reset_at: now + 291600, window_seconds: 604800 },
      reset_credits: { available_count: 4 },
    },
    reset_credits: {
      available_count: 4,
      next_expires_at: expiries[0],
      credits: expiries.map(expiresAt => ({
        status: 'available',
        expires_at: expiresAt,
        granted_at: null,
        title: 'Full reset (Weekly + 5 hr)',
      })),
    },
    last_query_at: now,
  }
  mockCodexTray = { at: Date.now(), data: payload }
  return structuredClone(payload)
}
export async function getUsageProviderAvailability() {
  return { codex: true, claude_code: true, kiro: true }
}
export async function resizeUsageTray() {}
export async function closeUsageTray() {}
export async function expandUsageTray() {}
export async function collapseUsageTray() {}
export async function resizeUsageTrayDock() {}
export async function setUsageTrayHovered() {}
export async function setUsageTrayOverlay() {}
export async function openUsageTray() {}

// Shared usage-monitor settings mock (backend file in the real app).
const mockUsageMonitorSettings = {
  refreshMinutes: 5,
  monitorLimit: 6,
  selectedAgent: null as string | null,
  listening: {} as Record<string, boolean>,
}
export async function getUsageMonitorSettings() {
  return structuredClone(mockUsageMonitorSettings)
}
export async function setUsageRefreshMinutes(minutes: number) {
  mockUsageMonitorSettings.refreshMinutes = Math.min(10, Math.max(1, Math.round(minutes)))
  return structuredClone(mockUsageMonitorSettings)
}
export async function setUsageMonitorLimit(limit: number) {
  mockUsageMonitorSettings.monitorLimit = Math.min(12, Math.max(6, Math.round(limit)))
  return structuredClone(mockUsageMonitorSettings)
}
export async function setUsageSelectedAgent(agent: string | null) {
  mockUsageMonitorSettings.selectedAgent = agent
  return structuredClone(mockUsageMonitorSettings)
}
export async function setUsageAgentListening(agent: string, enabled: boolean) {
  mockUsageMonitorSettings.listening[agent] = enabled
  return structuredClone(mockUsageMonitorSettings)
}

const mockSupportedAgents: SupportedAgentInfo[] = [
  { id: 'codex', display_name: 'Codex', user_dir_display: '~/.codex', user_dir_resolved: '/Users/mock/.codex', exists: true, enabled: true },
  { id: 'claude-code', display_name: 'Claude Code', user_dir_display: '~/.claude', user_dir_resolved: '/Users/mock/.claude', exists: true, enabled: true },
  { id: 'cursor', display_name: 'Grok Build IDE', user_dir_display: '~/.cursor', user_dir_resolved: '/Users/mock/.cursor', exists: false, enabled: false },
  { id: 'antigravity', display_name: 'Antigravity', user_dir_display: '~/.gemini', user_dir_resolved: '/Users/mock/.gemini', exists: true, enabled: true },
  { id: 'grok-build', display_name: 'Grok Build TUI', user_dir_display: '~/.grok', user_dir_resolved: '/Users/mock/.grok', exists: false, enabled: false },
  { id: 'kimi-code', display_name: 'Kimi Code', user_dir_display: '~/.kimi-code', user_dir_resolved: '/Users/mock/.kimi-code', exists: true, enabled: true },
  { id: 'qwen', display_name: 'Qwen Code', user_dir_display: '~/.qwen', user_dir_resolved: '/Users/mock/.qwen', exists: false, enabled: false },
  { id: 'zcode', display_name: 'ZCode', user_dir_display: '~/.zcode', user_dir_resolved: '/Users/mock/.zcode', exists: false, enabled: false },
  { id: 'workbuddy', display_name: 'WorkBuddy', user_dir_display: '~/.workbuddy', user_dir_resolved: '/Users/mock/.workbuddy', exists: false, enabled: false },
  { id: 'kiro', display_name: 'Kiro', user_dir_display: '~/.kiro', user_dir_resolved: '/Users/mock/.kiro', exists: false, enabled: false },
  { id: 'dsh', display_name: 'DeepSeek Harness', user_dir_display: '~/.dsh', user_dir_resolved: '/Users/mock/.dsh', exists: true, enabled: true },
  { id: 'pi', display_name: 'Pi', user_dir_display: '~/.pi', user_dir_resolved: '/Users/mock/.pi', exists: true, enabled: true },
  { id: 'omp', display_name: 'Oh My Pi', user_dir_display: '~/.omp', user_dir_resolved: '/Users/mock/.omp', exists: false, enabled: false },
  { id: 'opencode', display_name: 'OpenCode', user_dir_display: '~/.config/opencode', user_dir_resolved: '/Users/mock/.config/opencode', exists: true, enabled: true },
]

export async function getSupportedAgents(): Promise<SupportedAgentInfo[]> {
  return structuredClone(mockSupportedAgents)
}

export async function setEnabledAgents(agentIds: string[]): Promise<SupportedAgentInfo[]> {
  for (const agent of mockSupportedAgents) {
    agent.enabled = agentIds.includes(agent.id)
  }
  return structuredClone(mockSupportedAgents)
}

let mockClaudeUsage: { at: number; data: any } | null = null
export async function getClaudeUsage(force = false) {
  if (!force && mockCacheFresh(mockClaudeUsage)) {
    return structuredClone(mockClaudeUsage!.data)
  }
  await delay()
  const now = Math.floor(Date.now() / 1000)
  const window5h = {
    used_percent: 12,
    remaining_percent: 88,
    reset_after_seconds: 3_600 * 2,
    reset_at: now + 3_600 * 2,
    window_seconds: 18_000,
  }
  const windowWeekly = {
    used_percent: 31,
    remaining_percent: 69,
    reset_after_seconds: 86_400 * 5,
    reset_at: now + 86_400 * 5,
    window_seconds: 604_800,
  }
  const payload = {
    account_name: 'demo@anthropic.com',
    plan_type: 'max',
    window_5h: window5h,
    window_weekly: windowWeekly,
    usage_windows: [window5h, windowWeekly],
    fetched_at: now,
  }
  mockClaudeUsage = { at: Date.now(), data: payload }
  return structuredClone(payload)
}


// DeepSeek: key comes from DeepSeek Harness's own credential layering
// (env / ~/.dsh/.credentials.yaml / ~/.dsh/.env); web-debug pretends the
// harness key exists. Balance payload mirrors the official /user/balance
// shape.
let mockDeepseekUsage: { at: number; data: any } | null = null
export async function getDeepseekSettings() {
  return {
    has_key: true,
  }
}
export async function getDeepseekUsage(force = false) {
  if (!force && mockCacheFresh(mockDeepseekUsage)) {
    return structuredClone(mockDeepseekUsage!.data)
  }
  await delay()
  const payload = {
    is_available: true,
    balances: [
      { currency: 'CNY', total_balance: '12.50', granted_balance: '2.50', topped_up_balance: '10.00' },
    ],
    fetched_at: Math.floor(Date.now() / 1000),
  }
  mockDeepseekUsage = { at: Date.now(), data: payload }
  return structuredClone(payload)
}

let mockKiroUsage: { at: number; data: any } | null = null
export async function getKiroUsage(force = false) {
  if (!force && mockCacheFresh(mockKiroUsage)) {
    return structuredClone(mockKiroUsage!.data)
  }
  await delay()
  const now = Math.floor(Date.now() / 1000)
  const windowMonth = {
    used_percent: 20,
    remaining_percent: 80,
    reset_after_seconds: 86_400 * 20,
    reset_at: now + 86_400 * 20,
    window_seconds: 2_592_000,
  }
  const payload = {
    account_name: 'kiro-user',
    plan_type: 'KIRO FREE',
    usage_window: windowMonth,
    usage_windows: [windowMonth],
    credits_used: 10,
    credits_limit: 50,
    free_trial: null,
    add_on_credits: [],
    fetched_at: now,
  }
  mockKiroUsage = { at: Date.now(), data: payload }
  return structuredClone(payload)
}

// Session monitor
let codexHookInstalled = false
let claudeHookInstalled = false
let cursorHookInstalled = false
let grokHookInstalled = false
let kimiHookInstalled = false
let qwenHookInstalled = false
let zcodeHookInstalled = false
let antigravityHookInstalled = false

let codexMonitorSessions = [
  {
    sessionId: '019f85-chatgpt',
    turnId: 'turn-running',
    source: 'chatgpt',
    status: 'running',
    cwd: '/Users/demo/projects/agent-hub',
    userPrompt: '实现 Codex 会话监听，并确保 Hook 安装过程不会影响已有配置。',
    assistantReply: null,
    updatedAt: Date.now() - 12_000,
    unread: true,
  },
  {
    sessionId: '019f84-terminal',
    turnId: 'turn-ended',
    source: 'terminal',
    status: 'ended',
    cwd: '/Users/demo/projects/api-server',
    userPrompt: '检查登录接口偶发 401 的原因，并给出修复建议。',
    assistantReply: '问题来自刷新令牌并发更新，已增加单飞锁并补充回归测试。',
    updatedAt: Date.now() - 180_000,
    unread: false,
  },
]

let claudeMonitorSessions = [
  {
    sessionId: 'c4f2a1-terminal',
    turnId: 'prompt-1',
    source: 'terminal',
    status: 'running',
    cwd: '/Users/demo/projects/web-app',
    userPrompt: '帮我把登录页改成暗色主题。',
    assistantReply: null,
    updatedAt: Date.now() - 30_000,
    unread: true,
  },
  {
    sessionId: 'c4f2a1-waiting',
    turnId: 'prompt-2',
    source: 'terminal',
    status: 'waiting',
    cwd: '/Users/demo/projects/web-app',
    userPrompt: '运行测试并提交这次改动。',
    assistantReply: null,
    updatedAt: Date.now() - 8_000,
    unread: true,
  },
]

let cursorMonitorSessions = [
  {
    sessionId: 'cursor-conversation-28c1',
    turnId: 'cursor-generation-1',
    source: 'cursor',
    status: 'ended',
    cwd: '/Users/demo/projects/desktop-app',
    userPrompt: '检查设置页的键盘导航并修复焦点顺序。',
    assistantReply: '已调整焦点顺序，并补充了键盘导航回归测试。',
    updatedAt: Date.now() - 90_000,
    unread: false,
  },
]

let grokMonitorSessions = [
  {
    sessionId: 'grok-9b3c',
    turnId: 'turn-1',
    source: 'terminal',
    status: 'running',
    cwd: '/Users/demo/projects/recommender',
    userPrompt: '把推荐接口的分页改成游标式，注意兼容旧参数。',
    assistantReply: null,
    updatedAt: Date.now() - 45_000,
    unread: true,
  },
]

let kimiMonitorSessions = [
  {
    sessionId: 'kimi-51af',
    turnId: 'turn-1',
    source: 'terminal',
    status: 'ended',
    cwd: '/Users/demo/projects/notes-app',
    userPrompt: '给设置页加上导出全部笔记的入口。',
    assistantReply: '已在设置页新增导出按钮，支持 Markdown 打包下载。',
    updatedAt: Date.now() - 900_000,
    unread: false,
  },
]

let qwenMonitorSessions = [
  {
    sessionId: 'qwen-3c9a',
    turnId: 'turn-1',
    source: 'terminal',
    status: 'running',
    cwd: '/Users/demo/projects/qwen-app',
    userPrompt: '把侧边栏的平台顺序调整一下，并补上图标。',
    assistantReply: null,
    updatedAt: Date.now() - 40_000,
    unread: true,
  },
]

let zcodeMonitorSessions = [
  {
    sessionId: 'sess-7d2e',
    turnId: 'turn-1',
    source: 'terminal',
    status: 'running',
    cwd: '/Users/demo/projects/zcode-app',
    userPrompt: '把设置页的主题切换改成跟随系统。',
    assistantReply: null,
    updatedAt: Date.now() - 60_000,
    unread: false,
  },
]

function makeHookStatus(installed: boolean, configPath: string, command: string, count = 2) {
  return {
    installed,
    configPath,
    command,
    managedHandlerCount: installed ? count : 0,
    issue: null,
  }
}

function makeHookPreview(action: 'install' | 'uninstall', configPath: string, command: string) {
  const adding = action === 'install'
  const tag = adding ? 'added' : 'removed'
  return {
    action,
    configPath,
    command,
    beforeHash: 'mock-before-hash',
    added: adding ? 14 : 0,
    removed: adding ? 0 : 14,
    changed: true,
    diffLines: [
      { tag: 'context', content: '{' },
      { tag: 'context', content: '  "hooks": {' },
      { tag, content: `    "UserPromptSubmit": [{ "hooks": [{ "type": "command", "command": "…", "timeout": 10 }] }],` },
      { tag, content: `    "Stop": [{ "hooks": [{ "type": "command", "command": "…", "timeout": 10 }] }]` },
      { tag: 'context', content: '  }' },
      { tag: 'context', content: '}' },
    ],
  }
}

function makeCursorHookPreview(action: 'install' | 'uninstall') {
  const adding = action === 'install'
  const tag = adding ? 'added' : 'removed'
  return {
    action,
    configPath: '~/.cursor/hooks.json',
    command: CURSOR_HOOK_COMMAND,
    beforeHash: 'mock-before-hash',
    added: adding ? 8 : 0,
    removed: adding ? 0 : 8,
    changed: true,
    diffLines: [
      { tag: 'context', content: '{' },
      { tag: 'context', content: '  "version": 1,' },
      { tag: 'context', content: '  "hooks": {' },
      { tag, content: '    "beforeSubmitPrompt": [{ "command": "… --agent-hub-cursor-hook" }],' },
      { tag, content: '    "afterAgentResponse": [{ "command": "… --agent-hub-cursor-hook" }],' },
      { tag, content: '    "stop": [{ "command": "… --agent-hub-cursor-hook" }]' },
      { tag: 'context', content: '  }' },
      { tag: 'context', content: '}' },
    ],
  }
}

export async function getCodexSessionMonitorSnapshot() {
  await delay()
  return {
    revision: 2,
    sessions: codexMonitorSessions,
  }
}

export async function deleteCodexSessionMonitorSession(sessionId: string) {
  await delay()
  codexMonitorSessions = codexMonitorSessions.filter(
    session => session.sessionId !== sessionId,
  )
}

const CODEX_HOOK_COMMAND = "'/Applications/Agent Hub.app/Contents/MacOS/agent-hub' --agent-hub-codex-hook"
const CLAUDE_HOOK_COMMAND = "'/Applications/Agent Hub.app/Contents/MacOS/agent-hub' --agent-hub-claude-hook"
const CURSOR_HOOK_COMMAND = "'/Applications/Agent Hub.app/Contents/MacOS/agent-hub' --agent-hub-cursor-hook"

export async function getCodexHookStatus() {
  await delay()
  return makeHookStatus(codexHookInstalled, '~/.codex/hooks.json', CODEX_HOOK_COMMAND)
}

export async function previewCodexHookChange(action: 'install' | 'uninstall') {
  await delay()
  return makeHookPreview(action, '~/.codex/hooks.json', CODEX_HOOK_COMMAND)
}

export async function applyCodexHookChange(action: 'install' | 'uninstall', _expectedBeforeHash: string) {
  await delay(300)
  codexHookInstalled = action === 'install'
  return getCodexHookStatus()
}

export async function getClaudeSessionMonitorSnapshot() {
  await delay()
  return {
    revision: 1,
    sessions: claudeMonitorSessions,
  }
}

export async function deleteClaudeSessionMonitorSession(sessionId: string) {
  await delay()
  claudeMonitorSessions = claudeMonitorSessions.filter(
    session => session.sessionId !== sessionId,
  )
}

export async function getClaudeHookStatus() {
  await delay()
  return makeHookStatus(claudeHookInstalled, '~/.claude/settings.json', CLAUDE_HOOK_COMMAND)
}

export async function previewClaudeHookChange(action: 'install' | 'uninstall') {
  await delay()
  return makeHookPreview(action, '~/.claude/settings.json', CLAUDE_HOOK_COMMAND)
}

export async function applyClaudeHookChange(action: 'install' | 'uninstall', _expectedBeforeHash: string) {
  await delay(300)
  claudeHookInstalled = action === 'install'
  return getClaudeHookStatus()
}

export async function getCursorSessionMonitorSnapshot() {
  await delay()
  return {
    revision: 1,
    sessions: cursorMonitorSessions,
  }
}

export async function deleteCursorSessionMonitorSession(sessionId: string) {
  await delay()
  cursorMonitorSessions = cursorMonitorSessions.filter(
    session => session.sessionId !== sessionId,
  )
}

export async function getCursorHookStatus() {
  await delay()
  return makeHookStatus(cursorHookInstalled, '~/.cursor/hooks.json', CURSOR_HOOK_COMMAND, 3)
}

export async function previewCursorHookChange(action: 'install' | 'uninstall') {
  await delay()
  return makeCursorHookPreview(action)
}

export async function applyCursorHookChange(action: 'install' | 'uninstall', _expectedBeforeHash: string) {
  await delay(300)
  cursorHookInstalled = action === 'install'
  return getCursorHookStatus()
}

const GROK_HOOK_COMMAND = "'/Applications/Agent Hub.app/Contents/MacOS/agent-hub' --agent-hub-grok-hook"
const KIMI_HOOK_COMMAND = "'/Applications/Agent Hub.app/Contents/MacOS/agent-hub' --agent-hub-kimi-hook"

export async function getGrokSessionMonitorSnapshot() {
  await delay()
  return {
    revision: 1,
    sessions: grokMonitorSessions,
  }
}

export async function deleteGrokSessionMonitorSession(sessionId: string) {
  await delay()
  grokMonitorSessions = grokMonitorSessions.filter(
    session => session.sessionId !== sessionId,
  )
}

export async function getGrokHookStatus() {
  await delay()
  return makeHookStatus(grokHookInstalled, '~/.grok/hooks/agent-hub.json', GROK_HOOK_COMMAND)
}

export async function previewGrokHookChange(action: 'install' | 'uninstall') {
  await delay()
  return makeHookPreview(action, '~/.grok/hooks/agent-hub.json', GROK_HOOK_COMMAND)
}

export async function applyGrokHookChange(action: 'install' | 'uninstall', _expectedBeforeHash: string) {
  await delay(300)
  grokHookInstalled = action === 'install'
  return getGrokHookStatus()
}

export async function getKimiSessionMonitorSnapshot() {
  await delay()
  return {
    revision: 1,
    sessions: kimiMonitorSessions,
  }
}

export async function deleteKimiSessionMonitorSession(sessionId: string) {
  await delay()
  kimiMonitorSessions = kimiMonitorSessions.filter(
    session => session.sessionId !== sessionId,
  )
}

export async function getKimiHookStatus() {
  await delay()
  return makeHookStatus(kimiHookInstalled, '~/.kimi-code/config.toml', KIMI_HOOK_COMMAND)
}

export async function previewKimiHookChange(action: 'install' | 'uninstall') {
  await delay()
  return makeHookPreview(action, '~/.kimi-code/config.toml', KIMI_HOOK_COMMAND)
}

export async function applyKimiHookChange(action: 'install' | 'uninstall', _expectedBeforeHash: string) {
  await delay(300)
  kimiHookInstalled = action === 'install'
  return getKimiHookStatus()
}

const QWEN_HOOK_COMMAND = "'/Applications/Agent Hub.app/Contents/MacOS/agent-hub' --agent-hub-qwen-hook"

export async function getQwenSessionMonitorSnapshot() {
  await delay()
  return {
    revision: 1,
    sessions: qwenMonitorSessions,
  }
}

export async function deleteQwenSessionMonitorSession(sessionId: string) {
  await delay()
  qwenMonitorSessions = qwenMonitorSessions.filter(
    session => session.sessionId !== sessionId,
  )
}

export async function getQwenHookStatus() {
  await delay()
  return makeHookStatus(qwenHookInstalled, '~/.qwen/settings.json', QWEN_HOOK_COMMAND)
}

export async function previewQwenHookChange(action: 'install' | 'uninstall') {
  await delay()
  return makeHookPreview(action, '~/.qwen/settings.json', QWEN_HOOK_COMMAND)
}

export async function applyQwenHookChange(action: 'install' | 'uninstall', _expectedBeforeHash: string) {
  await delay(300)
  qwenHookInstalled = action === 'install'
  return getQwenHookStatus()
}

const ZCODE_HOOK_COMMAND = "'/Applications/Agent Hub.app/Contents/MacOS/agent-hub' --agent-hub-zcode-hook"

export async function getZCodeSessionMonitorSnapshot() {
  await delay()
  return {
    revision: 1,
    sessions: zcodeMonitorSessions,
  }
}

export async function deleteZCodeSessionMonitorSession(sessionId: string) {
  await delay()
  zcodeMonitorSessions = zcodeMonitorSessions.filter(
    session => session.sessionId !== sessionId,
  )
}

export async function getZCodeHookStatus() {
  await delay()
  return makeHookStatus(zcodeHookInstalled, '~/.zcode/cli/config.json', ZCODE_HOOK_COMMAND)
}

export async function previewZCodeHookChange(action: 'install' | 'uninstall') {
  await delay()
  return makeHookPreview(action, '~/.zcode/cli/config.json', ZCODE_HOOK_COMMAND)
}

export async function applyZCodeHookChange(action: 'install' | 'uninstall', _expectedBeforeHash: string) {
  await delay(300)
  zcodeHookInstalled = action === 'install'
  return getZCodeHookStatus()
}

const ANTIGRAVITY_HOOK_COMMAND = "'/Applications/Agent Hub.app/Contents/MacOS/agent-hub' --agent-hub-antigravity-hook"
let antigravityMonitorSessions = [
  {
    sessionId: 'agy-mock-1',
    turnId: 'turn-1',
    source: 'terminal',
    status: 'running',
    cwd: '/Users/demo/projects/agent-hub',
    userPrompt: '给 Antigravity 加上会话监听与会话浏览。',
    assistantReply: null,
    updatedAt: Date.now() - 20_000,
    unread: true,
  },
]

export async function getAntigravitySessionMonitorSnapshot() {
  await delay()
  return {
    revision: 1,
    sessions: antigravityMonitorSessions,
  }
}

export async function deleteAntigravitySessionMonitorSession(sessionId: string) {
  await delay()
  antigravityMonitorSessions = antigravityMonitorSessions.filter(
    session => session.sessionId !== sessionId,
  )
}

export async function getAntigravityHookStatus() {
  await delay()
  return makeHookStatus(
    antigravityHookInstalled,
    '~/.gemini/config/hooks.json',
    ANTIGRAVITY_HOOK_COMMAND,
  )
}

export async function previewAntigravityHookChange(action: 'install' | 'uninstall') {
  await delay()
  return makeHookPreview(action, '~/.gemini/config/hooks.json', ANTIGRAVITY_HOOK_COMMAND)
}

export async function applyAntigravityHookChange(action: 'install' | 'uninstall', _expectedBeforeHash: string) {
  await delay(300)
  antigravityHookInstalled = action === 'install'
  return getAntigravityHookStatus()
}

const KIRO_HOOK_COMMAND = "'/Applications/Agent Hub.app/Contents/MacOS/agent-hub' --agent-hub-kiro-hook"
let kiroHookInstalled = false
let kiroMonitorSessions = [
  {
    sessionId: 'kiro-mock-1',
    turnId: 'turn-1',
    source: 'terminal',
    status: 'running',
    cwd: '/Users/demo/projects/agent-hub',
    userPrompt: '给 Kiro 加上会话监听。',
    assistantReply: null,
    updatedAt: Date.now() - 15_000,
    unread: false,
  },
]

export async function getKiroSessionMonitorSnapshot() {
  await delay()
  return {
    revision: 1,
    sessions: kiroMonitorSessions,
  }
}

export async function deleteKiroSessionMonitorSession(sessionId: string) {
  await delay()
  kiroMonitorSessions = kiroMonitorSessions.filter(session => session.sessionId !== sessionId)
}

export async function getKiroHookStatus() {
  await delay()
  return makeHookStatus(kiroHookInstalled, '~/.kiro/hooks/agent-hub.json', KIRO_HOOK_COMMAND)
}

export async function previewKiroHookChange(action: 'install' | 'uninstall') {
  await delay()
  return makeHookPreview(action, '~/.kiro/hooks/agent-hub.json', KIRO_HOOK_COMMAND)
}

export async function applyKiroHookChange(action: 'install' | 'uninstall', _expectedBeforeHash: string) {
  await delay(300)
  kiroHookInstalled = action === 'install'
  return getKiroHookStatus()
}

const WORKBUDDY_HOOK_COMMAND = "'/Applications/Agent Hub.app/Contents/MacOS/agent-hub' --agent-hub-workbuddy-hook"
let workbuddyHookInstalled = false
let workbuddyMonitorSessions = [
  {
    sessionId: 'workbuddy-mock-1',
    turnId: 'turn-1',
    source: 'terminal',
    status: 'running',
    cwd: '/Users/demo/projects/agent-hub',
    userPrompt: '为 WorkBuddy 编写自动化脚本。',
    assistantReply: null,
    updatedAt: Date.now() - 12_000,
    unread: true,
  },
]

export async function getWorkbuddySessionMonitorSnapshot() {
  await delay()
  return {
    revision: 1,
    sessions: workbuddyMonitorSessions,
  }
}

export async function deleteWorkbuddySessionMonitorSession(sessionId: string) {
  await delay()
  workbuddyMonitorSessions = workbuddyMonitorSessions.filter(session => session.sessionId !== sessionId)
}

export async function getWorkbuddyHookStatus() {
  await delay()
  return makeHookStatus(workbuddyHookInstalled, '~/.workbuddy/settings.json', WORKBUDDY_HOOK_COMMAND)
}

export async function previewWorkbuddyHookChange(action: 'install' | 'uninstall') {
  await delay()
  return makeHookPreview(action, '~/.workbuddy/settings.json', WORKBUDDY_HOOK_COMMAND)
}

export async function applyWorkbuddyHookChange(action: 'install' | 'uninstall', _expectedBeforeHash: string) {
  await delay(300)
  workbuddyHookInstalled = action === 'install'
  return getWorkbuddyHookStatus()
}

const DSH_PLUGIN_COMMAND = 'agent-hub-dsh-monitor'
let dshHookInstalled = false
let dshMonitorSessions = [
  {
    sessionId: 'dsh-mock-1',
    turnId: 'turn-1',
    source: 'terminal',
    status: 'running',
    cwd: '/Users/demo/projects/agent-hub',
    userPrompt: '给 DeepSeek Harness 加上会话监听插件。',
    assistantReply: null,
    updatedAt: Date.now() - 8_000,
    unread: true,
  },
]

export async function getDshSessionMonitorSnapshot() {
  await delay()
  return {
    revision: 1,
    sessions: dshMonitorSessions,
  }
}

export async function deleteDshSessionMonitorSession(sessionId: string) {
  await delay()
  dshMonitorSessions = dshMonitorSessions.filter(session => session.sessionId !== sessionId)
}

export async function getDshHookStatus() {
  await delay()
  return makeHookStatus(dshHookInstalled, '~/.dsh/profiles/web/cordis.patch.yml', DSH_PLUGIN_COMMAND, 1)
}

export async function previewDshHookChange(action: 'install' | 'uninstall') {
  await delay()
  const adding = action === 'install'
  return {
    action,
    configPath: '~/.dsh/profiles/web/cordis.patch.yml',
    command: DSH_PLUGIN_COMMAND,
    beforeHash: 'mock-before-hash',
    added: adding ? 3 : 1,
    removed: adding ? 1 : 3,
    changed: true,
    diffLines: adding
      ? [
          { tag: 'removed', content: '[]' },
          { tag: 'added', content: '- insert:' },
          { tag: 'added', content: '    - id: agent-hub-monitor' },
          { tag: 'added', content: '      name: agent-hub-dsh-monitor' },
          { tag: 'context', content: '# Also copies agent-hub-dsh-monitor into ~/.dsh/profiles/web/node_modules/ and ~/.dsh/profiles/node_modules/' },
        ]
      : [
          { tag: 'removed', content: '- insert:' },
          { tag: 'removed', content: '    - id: agent-hub-monitor' },
          { tag: 'removed', content: '      name: agent-hub-dsh-monitor' },
          { tag: 'added', content: '[]' },
          { tag: 'context', content: '# Also removes agent-hub-dsh-monitor from ~/.dsh/profiles/web/node_modules/ and ~/.dsh/profiles/node_modules/' },
        ],
  }
}

export async function applyDshHookChange(action: 'install' | 'uninstall', _expectedBeforeHash: string) {
  await delay(300)
  dshHookInstalled = action === 'install'
  return getDshHookStatus()
}

const PI_PLUGIN_COMMAND = 'agent-hub-pi-monitor'
const PI_EXTENSION_DIR = '~/.pi/agent/extensions/agent-hub-pi-monitor.ts'
let piHookInstalled = false
let piMonitorSessions = [
  {
    sessionId: 'pi-mock-1',
    turnId: 'turn-1',
    source: 'terminal',
    status: 'running',
    cwd: '/Users/demo/projects/agent-hub',
    userPrompt: '把 Pi 的会话监听接进来。',
    assistantReply: null,
    updatedAt: Date.now() - 12_000,
    unread: false,
  },
]

export async function getPiSessionMonitorSnapshot() {
  await delay()
  return {
    revision: 1,
    sessions: piMonitorSessions,
  }
}

export async function deletePiSessionMonitorSession(sessionId: string) {
  await delay()
  piMonitorSessions = piMonitorSessions.filter(session => session.sessionId !== sessionId)
}

const OMP_PLUGIN_COMMAND = 'agent-hub-omp-monitor'
const OMP_EXTENSION_DIR = '~/.omp/agent/extensions/agent-hub-omp-monitor'
let ompHookInstalled = false
let ompMonitorSessions = [
  {
    sessionId: 'omp-mock-1',
    turnId: 'turn-1',
    source: 'terminal',
    status: 'running',
    cwd: '/Users/demo/projects/agent-hub',
    userPrompt: '把 Oh My Pi 的会话监听接进来。',
    assistantReply: null,
    updatedAt: Date.now() - 12_000,
    unread: false,
  },
]

export async function getOmpSessionMonitorSnapshot() {
  await delay()
  return {
    revision: 1,
    sessions: ompMonitorSessions,
  }
}

export async function deleteOmpSessionMonitorSession(sessionId: string) {
  await delay()
  ompMonitorSessions = ompMonitorSessions.filter(session => session.sessionId !== sessionId)
}

const OPENCODE_PLUGIN_COMMAND = 'agent-hub-opencode-monitor'
const OPENCODE_PLUGIN_DIR = '~/.config/opencode/plugins/agent-hub-opencode-monitor'
let opencodeHookInstalled = false
let opencodeMonitorSessions = [
  {
    sessionId: 'opencode-mock-1',
    turnId: 'turn-1',
    source: 'terminal',
    status: 'running',
    cwd: '/Users/demo/projects/agent-hub',
    userPrompt: '把 OpenCode 的会话监听与技能管理接进来。',
    assistantReply: null,
    updatedAt: Date.now() - 15_000,
    unread: false,
  },
]

export async function getOpencodeSessionMonitorSnapshot() {
  await delay()
  return {
    revision: 1,
    sessions: opencodeMonitorSessions,
  }
}

export async function deleteOpencodeSessionMonitorSession(sessionId: string) {
  await delay()
  opencodeMonitorSessions = opencodeMonitorSessions.filter(session => session.sessionId !== sessionId)
}

type MockMonitorSession = { sessionId: string; updatedAt: number; unread: boolean }

function mockMonitorSessionList(agent: string): MockMonitorSession[] {
  switch (agent) {
    case 'codex': return codexMonitorSessions
    case 'claude': return claudeMonitorSessions
    case 'cursor': return cursorMonitorSessions
    case 'antigravity': return antigravityMonitorSessions
    case 'grok': return grokMonitorSessions
    case 'kimi': return kimiMonitorSessions
    case 'qwen': return qwenMonitorSessions
    case 'zcode': return zcodeMonitorSessions
    case 'workbuddy': return workbuddyMonitorSessions
    case 'kiro': return kiroMonitorSessions
    case 'dsh': return dshMonitorSessions
    case 'pi': return piMonitorSessions
    case 'omp': return ompMonitorSessions
    case 'opencode': return opencodeMonitorSessions
    default: return []
  }
}

export async function markSessionMonitorSessionRead(
  agent: string,
  sessionId: string,
  observedUpdatedAt: number,
) {
  await delay()
  const session = mockMonitorSessionList(agent).find(item => item.sessionId === sessionId)
  if (session?.unread && session.updatedAt === observedUpdatedAt) {
    session.unread = false
  }
}

export async function getPiHookStatus() {
  return makeHookStatus(piHookInstalled, PI_EXTENSION_DIR, PI_PLUGIN_COMMAND, 1)
}

export async function previewPiHookChange(action: 'install' | 'uninstall') {
  return makeHookPreview(action, PI_EXTENSION_DIR, PI_PLUGIN_COMMAND)
}

export async function applyPiHookChange(action: 'install' | 'uninstall', _expectedBeforeHash: string) {
  piHookInstalled = action === 'install'
  return getPiHookStatus()
}

export async function getOmpHookStatus() {
  await delay()
  return makeHookStatus(ompHookInstalled, OMP_EXTENSION_DIR, OMP_PLUGIN_COMMAND, 1)
}

export async function previewOmpHookChange(action: 'install' | 'uninstall') {
  await delay()
  const adding = action === 'install'
  return {
    action,
    configPath: OMP_EXTENSION_DIR,
    command: OMP_PLUGIN_COMMAND,
    beforeHash: 'mock-before-hash',
    added: adding ? 2 : 1,
    removed: adding ? 1 : 2,
    changed: true,
    diffLines: adding
      ? [
          { tag: 'removed', content: 'missing' },
          { tag: 'added', content: 'current' },
          { tag: 'context', content: `# Also writes ${OMP_PLUGIN_COMMAND}/ (index.js + package.json) into ~/.omp/agent/extensions` },
        ]
      : [
          { tag: 'removed', content: 'current' },
          { tag: 'added', content: 'missing' },
          { tag: 'context', content: `# Also removes ${OMP_PLUGIN_COMMAND}/ from ~/.omp/agent/extensions` },
        ],
  }
}

export async function applyOmpHookChange(action: 'install' | 'uninstall', _expectedBeforeHash: string) {
  await delay(300)
  ompHookInstalled = action === 'install'
  return getOmpHookStatus()
}

export async function getOpencodeHookStatus() {
  await delay()
  return makeHookStatus(opencodeHookInstalled, OPENCODE_PLUGIN_DIR, OPENCODE_PLUGIN_COMMAND, 1)
}

export async function previewOpencodeHookChange(action: 'install' | 'uninstall') {
  await delay()
  const adding = action === 'install'
  return {
    action,
    configPath: OPENCODE_PLUGIN_DIR,
    command: OPENCODE_PLUGIN_COMMAND,
    beforeHash: 'mock-before-hash',
    added: adding ? 2 : 1,
    removed: adding ? 1 : 2,
    changed: true,
    diffLines: adding
      ? [
          { tag: 'removed', content: 'missing' },
          { tag: 'added', content: 'current' },
          { tag: 'context', content: `# Also writes ${OPENCODE_PLUGIN_COMMAND}/ (index.js + package.json) into ~/.config/opencode/plugins` },
        ]
      : [
          { tag: 'removed', content: 'current' },
          { tag: 'added', content: 'missing' },
          { tag: 'context', content: `# Also removes ${OPENCODE_PLUGIN_COMMAND}/ from ~/.config/opencode/plugins` },
        ],
  }
}

export async function applyOpencodeHookChange(action: 'install' | 'uninstall', _expectedBeforeHash: string) {
  await delay(300)
  opencodeHookInstalled = action === 'install'
  return getOpencodeHookStatus()
}

let dshWebState: 'stopped' | 'starting' | 'running' = 'stopped'

export async function getDshWebStatus() {
  await delay()
  return {
    state: dshWebState,
    url: dshWebState === 'running' ? 'http://127.0.0.1:3080' : null,
    error: null,
  }
}

export async function startDshWeb() {
  await delay(300)
  dshWebState = 'running'
  return getDshWebStatus()
}

export async function stopDshWeb() {
  await delay(200)
  dshWebState = 'stopped'
  return getDshWebStatus()
}

// Browser preview shows every monitor agent (no real home directory to probe).
export async function listAvailableMonitorAgents() {
  await delay()
  return ['codex', 'claude', 'cursor', 'antigravity', 'grok', 'kimi', 'qwen', 'zcode', 'workbuddy', 'kiro', 'dsh', 'pi', 'omp', 'opencode']
}

let mockPendingLocateSession: any = null

export async function locateMonitorSession(agent: string, sessionId: string, turnId?: string | null) {
  mockPendingLocateSession = { agent, sessionId, turnId }
}

export async function takePendingLocateSession() {
  const pending = mockPendingLocateSession
  mockPendingLocateSession = null
  return pending
}

// App
export async function getAppVersion() { return '0.9.3-dev' }

