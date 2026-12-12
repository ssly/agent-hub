/**
 * API layer — auto-detects Tauri vs browser environment.
 *
 * In Tauri: uses `@tauri-apps/api/core` invoke() for real IPC.
 * In browser (npm run dev:web): uses mock data from mock-api.ts.
 */

// Static imports — Vite tree-shakes unused chunks in production
import { invoke as tauriInvoke } from '@tauri-apps/api/core'

// Check if we're running inside Tauri
export const isTauri = typeof window !== 'undefined' && !!(window as any).__TAURI_INTERNALS__

if (typeof window !== 'undefined' && !isTauri) {
  console.log('%c🎨 Agent Hub — Web Debug Mode (mock data)', 'color: #3A6B8C; font-weight: bold; font-size: 14px')
}

function snakeToCamel(s: string): string {
  return s.replace(/_([a-z])/g, (_, c: string) => c.toUpperCase())
}

async function invoke<T>(cmd: string, args?: Record<string, unknown>): Promise<T> {
  if (isTauri) {
    return tauriInvoke<T>(cmd, args)
  }
  // Mock mode — dispatch to matching mock function
  const mockApi = await import('./mock-api')
  const fnName = snakeToCamel(cmd).replace('Zcode', 'ZCode')
  const fn = (mockApi as Record<string, unknown>)[fnName] as ((...a: unknown[]) => Promise<T>) | undefined
      || (mockApi as Record<string, unknown>)[fnName.replace(/Cmd$/, '')] as ((...a: unknown[]) => Promise<T>) | undefined
      || (mockApi as Record<string, unknown>)[cmd] as ((...a: unknown[]) => Promise<T>) | undefined
  if (fn) {
    const params = args ? Object.values(args) : []
    return fn(...params)
  }
  console.warn(`[mock-api] No mock for command: ${cmd}`)
  return Promise.resolve(null as T)
}

// Skills / Platforms
export const listPlatforms = () => invoke<any[]>('list_platforms')
export const getPlatformSkills = (platformId: string, workspaceDir = '') =>
  invoke<any[]>('get_platform_skills', { platformId, workspaceDir: workspaceDir || null })
export const getSkillDetail = (platformId: string, skillName: string, folder: string, workspaceDir = '', entry?: string) =>
  invoke<any>('get_skill_detail', { platformId, skillName, folder, workspaceDir: workspaceDir || null, entry })
export const openSkillFolder = (platformId: string, skillName: string, folder: string, workspaceDir = '', entry?: string) =>
  invoke<void>('open_skill_folder', { platformId, skillName, folder, workspaceDir: workspaceDir || null, entry })
export const getSyncTargets = (platformId: string, skillName: string, folder: string) =>
  invoke<any[]>('get_sync_targets', { platformId, skillName, folder })
export const syncSkill = (
  sourcePlatformId: string,
  targetPlatformId: string,
  skillName: string,
  folder: string,
  overwrite: boolean,
  mode: 'symlink' | 'copy' = 'copy',
  entry?: string
) =>
  invoke<any>('sync_skill_cmd', { sourcePlatformId, targetPlatformId, skillName, folder, overwrite, mode, entry })
export const syncFolder = (
  sourcePlatformId: string,
  targetPlatformId: string,
  folder: string,
  mode: 'symlink' | 'copy' = 'symlink'
) =>
  invoke<any>('sync_folder_cmd', { sourcePlatformId, targetPlatformId, folder, mode })
export const refreshPlatforms = () => invoke<any[]>('refresh_platforms')
export const refreshPlatformSkills = (platformId: string, workspaceDir = '') =>
  invoke<any[]>('refresh_platform_skills', { platformId, workspaceDir: workspaceDir || null })
export const getLocale = () => invoke<string>('get_locale')
export const setLocale = (locale: string) => invoke<void>('set_locale', { locale })
export interface PluginSearchResult {
  platform_id: string
  platform_name: string
  kind: 'skill' | 'mcp' | 'native'
  name: string
  folder?: string | null
  description: string
}

export const searchSkills = (query: string, workspaceDir = '') =>
  invoke<any[]>('search_skills', { query, workspaceDir: workspaceDir || null })
export const searchPlugins = (query: string, workspaceDir = '') =>
  invoke<{ items: PluginSearchResult[]; failed: string[] }>('search_plugins', { query, workspaceDir: workspaceDir || null })
export const readSkillFile = (platformId: string, skillName: string, folder: string, filePath: string, workspaceDir = '', entry?: string) =>
  invoke<string>('read_skill_file', { platformId, skillName, folder, filePath, workspaceDir: workspaceDir || null, entry })
export const deleteSkill = (platformId: string, skillName: string, folder: string, entry?: string) =>
  invoke<void>('delete_skill_cmd', { platformId, skillName, folder, entry })

// MCP
export const listMcpPlatforms = (workspaceDir = '') =>
  invoke<any[]>('list_mcp_platforms', { workspaceDir: workspaceDir || null })
export const getMcpServers = (platformId: string, workspaceDir = '') =>
  invoke<any[]>('get_mcp_servers', { platformId, workspaceDir: workspaceDir || null })
export const getMcpServer = (platformId: string, name: string, workspaceDir = '') =>
  invoke<any>('get_mcp_server', { platformId, name, workspaceDir: workspaceDir || null })
export const saveMcpServer = (platformId: string, name: string, configJson: string) =>
  invoke<void>('save_mcp_server_cmd', { platformId, name, configJson })
export const deleteMcpServer = (platformId: string, name: string, expected?: string) =>
  invoke<void>('delete_mcp_server_cmd', { platformId, name, expected })
export const importMcpServer = (platformId: string, name: string, configText: string, expected?: string) =>
  invoke<void>('import_mcp_server_cmd', { platformId, name, configText, expected })

// Claude Code native plugins
export const listClaudePlugins = (workspaceDir = '') =>
  invoke<any[]>('list_claude_plugins', { workspaceDir: workspaceDir || null })
export const setClaudePluginEnabled = (pluginId: string, scope: string, enabled: boolean) =>
  invoke<void>('set_claude_plugin_enabled', { pluginId, scope, enabled })

// ZCode marketplace plugins (read-only)
export const getZCodePlugins = () => invoke<any[]>('get_zcode_plugins')

// Qwen Code extensions (read-only)
export const getQwenPlugins = () => invoke<any[]>('get_qwen_plugins')

export async function pickPluginDirectory(): Promise<string | null> {
  if (!isTauri) return '/Users/demo/projects/agent-hub'
  const { open } = await import('@tauri-apps/plugin-dialog')
  const selected = await open({ directory: true, multiple: false })
  return typeof selected === 'string' ? selected : null
}

// Sessions
export const listSessionPlatforms = (pathFilter?: string | null) =>
  invoke<any[]>('list_session_platforms', { pathFilter: pathFilter || null })
export const listSessions = (platformId: string, pathFilter: string, offset: number, limit: number) =>
  invoke<any>('list_sessions', { platformId, pathFilter, offset, limit })
export const listSessionTerminals = () => invoke<any[]>('list_session_terminals')
export const resumeSession = (platformId: string, sessionId: string, projectPath: string, terminalId: string) =>
  invoke<string>('resume_session', { platformId, sessionId, projectPath, terminalId })
export interface SessionResumePreview {
  command: string
  last_user_message: string | null
  last_assistant_message: string | null
}
export const getSessionResumePreview = (platformId: string, sessionId: string, projectPath: string) =>
  invoke<SessionResumePreview>('get_session_resume_preview', { platformId, sessionId, projectPath })
export const getSessionMessages = (platformId: string, sessionId: string, offset: number, limit: number) =>
  invoke<any[]>('get_session_messages', { platformId, sessionId, offset, limit })
export const deleteSession = (platformId: string, sessionId: string) =>
  invoke<void>('delete_session', { platformId, sessionId })
export const deleteSessions = (platformId: string, sessionIds: string[]) =>
  invoke<{ deleted: number; failed: Array<{ session_id: string; error: string }> }>(
    'delete_sessions',
    { platformId, sessionIds },
  )
export interface SessionExportResult {
  path: string
  session_count: number
  message_count: number
}
export async function exportSessionsHtml(
  platformId: string,
  sessionIds: string[],
  locale: string,
): Promise<SessionExportResult | null> {
  const date = new Date().toISOString().slice(0, 10).replace(/-/g, '')
  const filename = `Agent-Hub-Sessions-${date}.html`
  let outputPath = filename
  if (isTauri) {
    const { save } = await import('@tauri-apps/plugin-dialog')
    const selected = await save({
      defaultPath: filename,
      filters: [{ name: 'HTML', extensions: ['html'] }],
    })
    if (!selected) return null
    outputPath = selected
  }
  return invoke<SessionExportResult>('export_sessions_html', {
    platformId,
    sessionIds,
    outputPath,
    locale,
  })
}
export interface SearchHit {
  ordinal: number
  role: string
  field: 'content' | 'thinking' | 'system'
  timestamp: number
  snippet: string
}
export interface SearchGroup {
  platform_id: string
  session_id: string
  session_title: string
  project_path: string
  metadata: boolean
  stats?: SessionMessageStats
  count: number
  hits: SearchHit[]
}
export interface SessionSearchOptions {
  pathFilter: string
  role: string
  days: number
  extras: boolean
  titlesOnly: boolean
  offset: number
  sessionId?: string
  hitOffset?: number
}
export interface SearchPage {
  groups: SearchGroup[]
  next: number | null
  failed: number
}
export const cancelSessionSearch = () => invoke<number>('cancel_session_search')
export const searchSessionMessages = (platformId: string, query: string, options: SessionSearchOptions, generation: number) =>
  invoke<SearchPage>('search_session_messages', { platformId, query, options, generation })

/** Message tally as the transcript renders it: `user` counts every prompt,
 *  `assistant` counts turns (consecutive assistant records are one reply). */
export interface SessionMessageStats {
  total: number
  user: number
  assistant: number
}

export interface AgentSessionStats {
  platform_id: string
  display_name: string
  session_count: number
  messages: SessionMessageStats
  last_active_at: number
  failed_sessions: number
}

export interface SessionStatsReport {
  days: number
  since: number
  generated_at: number
  session_count: number
  totals: SessionMessageStats
  agents: AgentSessionStats[]
  inactive_agents: number
}

export const getSessionMessageStats = (platformId: string, sessionId: string) =>
  invoke<SessionMessageStats>('get_session_message_stats', { platformId, sessionId })

export const getSessionStats = (days: number, pathFilter?: string | null) =>
  invoke<SessionStatsReport>('get_session_stats', { days, pathFilter: pathFilter || null })

// Trash
export const listTrash = () => invoke<any[]>('list_trash_cmd')
export const restoreTrashItem = (id: string, overwrite = false, newName?: string) =>
  invoke<void>('restore_trash_item_cmd', { id, overwrite, newName })
export const permanentlyDeleteTrashItem = (id: string) => invoke<void>('permanently_delete_trash_item_cmd', { id })
export const emptyTrash = () => invoke<void>('empty_trash_cmd')

// Monitor
export const getActiveSessions = () => invoke<any[]>('get_active_sessions')
export const getMonitorConfig = () => invoke<any>('get_monitor_config')
export const setMonitorConfig = (opts: { notificationEnabled?: boolean; notificationCooldownSecs?: number }) =>
  invoke<any>('set_monitor_config', opts)
export const setMonitorPolling = (enabled: boolean) => invoke<void>('set_monitor_polling', { enabled })
export const forcePollMonitor = () => invoke<void>('force_poll_monitor')
export const configureHooks = (agentType: string) => invoke<void>('configure_hooks', { agentType })
export const removeHooks = (agentType: string) => invoke<void>('remove_hooks', { agentType })
export const getHooksStatus = () => invoke<Record<string, boolean>>('get_hooks_status')

// Session monitor
export const markSessionMonitorSessionRead = (
  agent: string,
  sessionId: string,
  observedUpdatedAt: number,
) => invoke<void>('mark_session_monitor_session_read', { agent, sessionId, observedUpdatedAt })
export const getCodexSessionMonitorSnapshot = () =>
  invoke<any>('get_codex_session_monitor_snapshot')
export const deleteCodexSessionMonitorSession = (sessionId: string) =>
  invoke<void>('delete_codex_session_monitor_session', { sessionId })
export const getCodexHookStatus = () => invoke<any>('get_codex_hook_status')
export const previewCodexHookChange = (action: 'install' | 'uninstall') =>
  invoke<any>('preview_codex_hook_change', { action })
export const applyCodexHookChange = (action: 'install' | 'uninstall', expectedBeforeHash: string) =>
  invoke<any>('apply_codex_hook_change', { action, expectedBeforeHash })

export const getClaudeSessionMonitorSnapshot = () =>
  invoke<any>('get_claude_session_monitor_snapshot')
export const deleteClaudeSessionMonitorSession = (sessionId: string) =>
  invoke<void>('delete_claude_session_monitor_session', { sessionId })
export const getClaudeHookStatus = () => invoke<any>('get_claude_hook_status')
export const previewClaudeHookChange = (action: 'install' | 'uninstall') =>
  invoke<any>('preview_claude_hook_change', { action })
export const applyClaudeHookChange = (action: 'install' | 'uninstall', expectedBeforeHash: string) =>
  invoke<any>('apply_claude_hook_change', { action, expectedBeforeHash })

export const getCursorSessionMonitorSnapshot = () =>
  invoke<any>('get_cursor_session_monitor_snapshot')
export const deleteCursorSessionMonitorSession = (sessionId: string) =>
  invoke<void>('delete_cursor_session_monitor_session', { sessionId })
export const getCursorHookStatus = () => invoke<any>('get_cursor_hook_status')
export const previewCursorHookChange = (action: 'install' | 'uninstall') =>
  invoke<any>('preview_cursor_hook_change', { action })
export const applyCursorHookChange = (action: 'install' | 'uninstall', expectedBeforeHash: string) =>
  invoke<any>('apply_cursor_hook_change', { action, expectedBeforeHash })

export const getGrokSessionMonitorSnapshot = () =>
  invoke<any>('get_grok_session_monitor_snapshot')
export const deleteGrokSessionMonitorSession = (sessionId: string) =>
  invoke<void>('delete_grok_session_monitor_session', { sessionId })
export const getGrokHookStatus = () => invoke<any>('get_grok_hook_status')
export const previewGrokHookChange = (action: 'install' | 'uninstall') =>
  invoke<any>('preview_grok_hook_change', { action })
export const applyGrokHookChange = (action: 'install' | 'uninstall', expectedBeforeHash: string) =>
  invoke<any>('apply_grok_hook_change', { action, expectedBeforeHash })

export const getKimiSessionMonitorSnapshot = () =>
  invoke<any>('get_kimi_session_monitor_snapshot')
export const deleteKimiSessionMonitorSession = (sessionId: string) =>
  invoke<void>('delete_kimi_session_monitor_session', { sessionId })
export const getKimiHookStatus = () => invoke<any>('get_kimi_hook_status')
export const previewKimiHookChange = (action: 'install' | 'uninstall') =>
  invoke<any>('preview_kimi_hook_change', { action })
export const applyKimiHookChange = (action: 'install' | 'uninstall', expectedBeforeHash: string) =>
  invoke<any>('apply_kimi_hook_change', { action, expectedBeforeHash })

export const getQwenSessionMonitorSnapshot = () =>
  invoke<any>('get_qwen_session_monitor_snapshot')
export const deleteQwenSessionMonitorSession = (sessionId: string) =>
  invoke<void>('delete_qwen_session_monitor_session', { sessionId })
export const getQwenHookStatus = () => invoke<any>('get_qwen_hook_status')
export const previewQwenHookChange = (action: 'install' | 'uninstall') =>
  invoke<any>('preview_qwen_hook_change', { action })
export const applyQwenHookChange = (action: 'install' | 'uninstall', expectedBeforeHash: string) =>
  invoke<any>('apply_qwen_hook_change', { action, expectedBeforeHash })

export const getZCodeSessionMonitorSnapshot = () =>
  invoke<any>('get_zcode_session_monitor_snapshot')
export const deleteZCodeSessionMonitorSession = (sessionId: string) =>
  invoke<void>('delete_zcode_session_monitor_session', { sessionId })
export const getZCodeHookStatus = () => invoke<any>('get_zcode_hook_status')
export const previewZCodeHookChange = (action: 'install' | 'uninstall') =>
  invoke<any>('preview_zcode_hook_change', { action })
export const applyZCodeHookChange = (action: 'install' | 'uninstall', expectedBeforeHash: string) =>
  invoke<any>('apply_zcode_hook_change', { action, expectedBeforeHash })

export const getAntigravitySessionMonitorSnapshot = () =>
  invoke<any>('get_antigravity_session_monitor_snapshot')
export const deleteAntigravitySessionMonitorSession = (sessionId: string) =>
  invoke<void>('delete_antigravity_session_monitor_session', { sessionId })
export const getAntigravityHookStatus = () => invoke<any>('get_antigravity_hook_status')
export const previewAntigravityHookChange = (action: 'install' | 'uninstall') =>
  invoke<any>('preview_antigravity_hook_change', { action })
export const applyAntigravityHookChange = (action: 'install' | 'uninstall', expectedBeforeHash: string) =>
  invoke<any>('apply_antigravity_hook_change', { action, expectedBeforeHash })

export const getKiroSessionMonitorSnapshot = () =>
  invoke<any>('get_kiro_session_monitor_snapshot')
export const deleteKiroSessionMonitorSession = (sessionId: string) =>
  invoke<void>('delete_kiro_session_monitor_session', { sessionId })
export const getKiroHookStatus = () => invoke<any>('get_kiro_hook_status')
export const previewKiroHookChange = (action: 'install' | 'uninstall') =>
  invoke<any>('preview_kiro_hook_change', { action })
export const applyKiroHookChange = (action: 'install' | 'uninstall', expectedBeforeHash: string) =>
  invoke<any>('apply_kiro_hook_change', { action, expectedBeforeHash })

export const getWorkbuddySessionMonitorSnapshot = () =>
  invoke<any>('get_workbuddy_session_monitor_snapshot')
export const deleteWorkbuddySessionMonitorSession = (sessionId: string) =>
  invoke<void>('delete_workbuddy_session_monitor_session', { sessionId })
export const getWorkbuddyHookStatus = () => invoke<any>('get_workbuddy_hook_status')
export const previewWorkbuddyHookChange = (action: 'install' | 'uninstall') =>
  invoke<any>('preview_workbuddy_hook_change', { action })
export const applyWorkbuddyHookChange = (action: 'install' | 'uninstall', expectedBeforeHash: string) =>
  invoke<any>('apply_workbuddy_hook_change', { action, expectedBeforeHash })

export const getDshSessionMonitorSnapshot = () =>
  invoke<any>('get_dsh_session_monitor_snapshot')
export const deleteDshSessionMonitorSession = (sessionId: string) =>
  invoke<void>('delete_dsh_session_monitor_session', { sessionId })
export const getDshHookStatus = () => invoke<any>('get_dsh_hook_status')
export const previewDshHookChange = (action: 'install' | 'uninstall') =>
  invoke<any>('preview_dsh_hook_change', { action })
export const applyDshHookChange = (action: 'install' | 'uninstall', expectedBeforeHash: string) =>
  invoke<any>('apply_dsh_hook_change', { action, expectedBeforeHash })

export const getPiSessionMonitorSnapshot = () =>
  invoke<any>('get_pi_session_monitor_snapshot')
export const deletePiSessionMonitorSession = (sessionId: string) =>
  invoke<void>('delete_pi_session_monitor_session', { sessionId })
export const getPiHookStatus = () => invoke<any>('get_pi_hook_status')
export const previewPiHookChange = (action: 'install' | 'uninstall') =>
  invoke<any>('preview_pi_hook_change', { action })
export const applyPiHookChange = (action: 'install' | 'uninstall', expectedBeforeHash: string) =>
  invoke<any>('apply_pi_hook_change', { action, expectedBeforeHash })

export const getOmpSessionMonitorSnapshot = () =>
  invoke<any>('get_omp_session_monitor_snapshot')
export const deleteOmpSessionMonitorSession = (sessionId: string) =>
  invoke<void>('delete_omp_session_monitor_session', { sessionId })
export const getOmpHookStatus = () => invoke<any>('get_omp_hook_status')
export const previewOmpHookChange = (action: 'install' | 'uninstall') =>
  invoke<any>('preview_omp_hook_change', { action })
export const applyOmpHookChange = (action: 'install' | 'uninstall', expectedBeforeHash: string) =>
  invoke<any>('apply_omp_hook_change', { action, expectedBeforeHash })

export const getOpencodeSessionMonitorSnapshot = () =>
  invoke<any>('get_opencode_session_monitor_snapshot')
export const deleteOpencodeSessionMonitorSession = (sessionId: string) =>
  invoke<void>('delete_opencode_session_monitor_session', { sessionId })
export const getOpencodeHookStatus = () => invoke<any>('get_opencode_hook_status')
export const previewOpencodeHookChange = (action: 'install' | 'uninstall') =>
  invoke<any>('preview_opencode_hook_change', { action })
export const applyOpencodeHookChange = (action: 'install' | 'uninstall', expectedBeforeHash: string) =>
  invoke<any>('apply_opencode_hook_change', { action, expectedBeforeHash })

export interface DshWebStatus {
  state: 'stopped' | 'starting' | 'running'
  url?: string | null
  error?: string | null
}

export const getDshWebStatus = () => invoke<DshWebStatus>('get_dsh_web_status')
export const startDshWeb = () => invoke<DshWebStatus>('start_dsh_web')
export const stopDshWeb = () => invoke<DshWebStatus>('stop_dsh_web')
/** Monitor tab filter: ids of agents whose platform presence directory exists. */
export const listAvailableMonitorAgents = () => invoke<string[]>('list_available_monitor_agents')

export interface LocateSessionPayload {
  agent: string
  sessionId: string
  turnId?: string
}

export const locateMonitorSession = (agent: string, sessionId: string, turnId?: string | null) =>
  invoke<void>('locate_monitor_session', { agent, sessionId, turnId })

export const takePendingLocateSession = () =>
  invoke<LocateSessionPayload | null>('take_pending_locate_session')


// Switch
export const listSwitchProfiles = (agentType: string) => invoke<any>('list_switch_profiles', { agentType })
export const saveCurrentAuthProfile = (agentType: string, note: string) =>
  invoke<void>('save_current_auth_profile', { agentType, note })
export const addAuthProfile = (agentType: string, content: string, note: string) =>
  invoke<void>('add_auth_profile', { agentType, content, note })
export const switchAuthProfile = (agentType: string, id: string) =>
  invoke<void>('switch_auth_profile', { agentType, id })
export const updateAuthProfileNote = (agentType: string, id: string, note: string) =>
  invoke<void>('update_auth_profile_note', { agentType, id, note })
export const deleteAuthProfile = (agentType: string, id: string) =>
  invoke<void>('delete_auth_profile', { agentType, id })
export const getAuthProfileContent = (agentType: string, id: string) =>
  invoke<string>('get_auth_profile_content', { agentType, id })
export const updateAuthProfileContent = (agentType: string, id: string, content: string) =>
  invoke<void>('update_auth_profile_content', { agentType, id, content })
export const clearActiveAuth = (agentType: string) => invoke<void>('clear_active_auth', { agentType })
// Delete the live auth file (e.g. ~/.codex/auth.json) WITHOUT backing it up.
// The account pool (~/.agent-hub/switch/<agent>/) is left untouched.
export const deleteActiveAuth = (agentType: string) => invoke<void>('delete_active_auth', { agentType })

// Codex usage windows for the currently active account.
// Window presence and ordering vary by account. Use window_seconds to label
// each returned window as 5h, 7d, 30d, or another duration.
export interface UsageWindow {
  used_percent: number
  remaining_percent: number
  reset_after_seconds: number
  reset_at: number
  // Duration of the window in seconds (5h=18000, 7d=604800, 30d=2592000).
  window_seconds: number
}
// "Rate-limit reset" credits — the one-click window reset button on the
// ChatGPT web UI draws from this pool. `available_count` = resets remaining.
export interface ResetCredits {
  available_count: number
}
export interface CodexUsage {
  // Email derived from the currently logged-in Codex CLI account.
  account_name: string | null
  plan_type: string
  // All returned quota windows, sorted by duration. New tray UI uses this so
  // 5h/7d/30d can coexist without being capped at primary + secondary.
  usage_windows: UsageWindow[]
  primary_window: UsageWindow | null
  secondary_window: UsageWindow | null
  reset_credits: ResetCredits | null
}
export const getCodexUsage = () => invoke<CodexUsage>('get_codex_usage')

// Codex rate-limit reset credits with validity period.
// Comes from a SEPARATE endpoint (/wham/rate-limit-reset-credits) because the
// usage endpoint only carries `available_count`, not the per-credit expiry.
// Each credit is valid ~30 days from grant; `next_expires_at` is the soonest.
export interface ResetCreditEntry {
  status: string                 // "available" | "redeemed" | ...
  expires_at: string | null      // ISO-8601, e.g. "2026-07-31T20:03:43Z"
  granted_at: string | null      // ISO-8601
  title: string | null           // e.g. "Full reset (Weekly + 5 hr)"
}
export interface CodexResetCredits {
  available_count: number
  next_expires_at: string | null // soonest-expiring available credit
  credits: ResetCreditEntry[]
}
export const getCodexResetCredits = () =>
  invoke<CodexResetCredits>('get_codex_reset_credits')

// Shared Codex quota snapshot used by both the Accounts view and tray popup.
// Backend caches for 10 minutes unless `force` is true (manual refresh).
export interface CodexTraySnapshot {
  usage: CodexUsage
  reset_credits: CodexResetCredits | null
  last_query_at: number
}
export const getCodexTrayUsage = (force = false) =>
  invoke<CodexTraySnapshot>('get_codex_tray_usage', { force })
export const resizeUsageTray = (height: number, width?: number) =>
  invoke<void>('resize_usage_tray', { height, width: width ?? null })
export const closeUsageTray = () => invoke<void>('close_usage_tray')
export const expandUsageTray = () => invoke<void>('expand_usage_tray')
export const collapseUsageTray = () => invoke<void>('collapse_usage_tray')
export const resizeUsageTrayDock = (height: number) =>
  invoke<void>('resize_usage_tray_dock', { height })
export const setUsageTrayHovered = (hovered: boolean) =>
  invoke<void>('set_usage_tray_hovered', { hovered })
export const setUsageTrayOverlay = (open: boolean) =>
  invoke<void>('set_usage_tray_overlay', { open })
export const openUsageTray = () => invoke<void>('open_usage_tray')


// Claude Code official-login (OAuth subscription) usage. The backend reads
// the CLI's own credentials read-only (CLAUDE_CODE_OAUTH_TOKEN env → macOS
// Keychain "Claude Code-credentials" → ~/.claude/.credentials.json) and calls
// the same /api/oauth/usage endpoint as Claude Code's /usage. Tokens are never
// refreshed by us — an expired login surfaces a re-login hint instead.
// Backend caches for 10 minutes unless `force` is true (manual refresh).
export interface ClaudeUsage {
  account_name: string | null
  // subscriptionType from the OAuth credentials (pro / max / …), "unknown" fallback.
  plan_type: string
  window_5h: UsageWindow | null
  window_weekly: UsageWindow | null
  // Windows in ascending order, for generic iteration.
  usage_windows: UsageWindow[]
  fetched_at: number
}
export const getClaudeUsage = (force = false) =>
  invoke<ClaudeUsage>('get_claude_usage', { force })

// DeepSeek key resolution mirrors DeepSeek Harness's own layering:
// env DEEPSEEK_API_KEY → ~/.dsh/.credentials.yaml → ~/.dsh/.env. There is no
// manual entry in Agent Hub. The active key is only ever sent as the Bearer
// token of the official balance endpoint. /user/balance is a control-plane
// API — it consumes no tokens.
export interface DeepSeekBalanceInfo {
  currency: string
  total_balance: string
  granted_balance: string
  topped_up_balance: string
}
export interface DeepSeekUsage {
  is_available: boolean
  balances: DeepSeekBalanceInfo[]
  fetched_at: number
}
export interface DeepSeekSettings {
  has_key: boolean
}
export const getDeepseekSettings = () =>
  invoke<DeepSeekSettings>('get_deepseek_settings')
export const getDeepseekUsage = (force = false) =>
  invoke<DeepSeekUsage>('get_deepseek_usage', { force })

// Kiro / Kiro CLI plan limits and credit usage via official control plane API.
export interface KiroFreeTrial {
  current_usage: number
  usage_limit: number
  status: string
  expiry: number | null
}

export interface KiroAddOnCredit {
  used: number
  total: number
  expires_at: number | null
  is_active: boolean
}

export interface KiroUsage {
  account_name: string | null
  plan_type: string
  usage_window: UsageWindow
  usage_windows: UsageWindow[]
  credits_used: number
  credits_limit: number
  free_trial: KiroFreeTrial | null
  add_on_credits: KiroAddOnCredit[]
  fetched_at: number
}
export const getKiroUsage = (force = false) =>
  invoke<KiroUsage>('get_kiro_usage', { force })

export interface UsageProviderAvailability {
  codex: boolean
  claude_code: boolean
  kiro?: boolean
}
export const getUsageProviderAvailability = () =>
  invoke<UsageProviderAvailability>('get_usage_provider_availability')

// Shared usage-monitor settings (backend file ~/.agent-hub/usage-monitor.json,
// both windows sync via `usage-monitor-settings-changed`). refreshMinutes is
// clamped to 1–10, monitorLimit is clamped to 6–12; a missing `listening` key means the agent is paused.
export interface UsageMonitorSettings {
  refreshMinutes: number
  monitorLimit: number
  selectedAgent: string | null
  listening: Record<string, boolean>
}
export const getUsageMonitorSettings = () =>
  invoke<UsageMonitorSettings>('get_usage_monitor_settings')
export const setUsageRefreshMinutes = (minutes: number) =>
  invoke<UsageMonitorSettings>('set_usage_refresh_minutes', { minutes })
export const setUsageMonitorLimit = (limit: number) =>
  invoke<UsageMonitorSettings>('set_usage_monitor_limit', { limit })
export const setUsageSelectedAgent = (agent: string | null) =>
  invoke<UsageMonitorSettings>('set_usage_selected_agent', { agent })
export const setUsageAgentListening = (agent: string, enabled: boolean) =>
  invoke<UsageMonitorSettings>('set_usage_agent_listening', { agent, enabled })

export interface SupportedAgentInfo {
  id: string
  display_name: string
  user_dir_display: string
  user_dir_resolved: string
  exists: boolean
  enabled: boolean
}

export const getSupportedAgents = () =>
  invoke<SupportedAgentInfo[]>('get_supported_agents')

export const setEnabledAgents = (agentIds: string[]) =>
  invoke<SupportedAgentInfo[]>('set_enabled_agents', { agentIds })

// App
export const getAppVersion = () => invoke<string>('get_app_version')
