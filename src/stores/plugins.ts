import { computed, ref } from 'vue'
import { defineStore } from 'pinia'
import * as api from '@/lib/api'
import { useSkillsStore } from './skills'
import { useMcpStore } from './mcp'
import { useClaudePluginsStore } from './claude-plugins'
import { useZCodePluginsStore } from './zcode-plugins'
import { useQwenPluginsStore } from './qwen-plugins'

export const usePluginsStore = defineStore('plugins', () => {
  const skillsStore = useSkillsStore()
  const mcpStore = useMcpStore()
  const claudePluginsStore = useClaudePluginsStore()
  const zcodePluginsStore = useZCodePluginsStore()
  const qwenPluginsStore = useQwenPluginsStore()
  // Migrate pre-rename platform id so the last selection still opens.
  const storedPlatformId = localStorage.getItem('ah-plugin-platform')
  const initialPlatformId =
    storedPlatformId === 'shared-pool' || storedPlatformId === 'shared' ? 'codex' : (storedPlatformId || 'codex')
  if (storedPlatformId === 'shared-pool' || storedPlatformId === 'shared') {
    localStorage.setItem('ah-plugin-platform', 'codex')
  }
  const selectedPlatformId = ref<string | null>(initialPlatformId)
  const workspaceDirectory = ref(localStorage.getItem('ah-plugin-workspace-dir') || '')
  const isLoading = ref(false)
  const loadError = ref('')

  const isGlobalScope = computed(() => !workspaceDirectory.value)

  function workspaceSkillPath(platformId: string) {
    const relative = skillsStore.platforms.find(p => p.id === platformId)?.workspace_skill_dir
    if (!relative || !workspaceDirectory.value) return ''
    const separator = workspaceDirectory.value.includes('\\') ? '\\' : '/'
    return `${workspaceDirectory.value.replace(/[\\/]+$/, '')}${separator}${relative.replaceAll('/', separator)}`
  }

  const platforms = computed(() => {
    const merged = new Map<string, any>()

    for (const platform of skillsStore.platforms) {
      merged.set(platform.id, {
        ...platform,
        skill_count: platform.skill_count ?? 0,
        server_count: 0,
        supports_skills: true,
        supports_mcp: false,
      })
    }

    for (const platform of mcpStore.platforms) {
      const existing = merged.get(platform.id)
      merged.set(platform.id, {
        ...existing,
        ...platform,
        skill_count: existing?.skill_count ?? 0,
        server_count: platform.server_count ?? 0,
        supports_skills: Boolean(existing?.supports_skills),
        supports_mcp: true,
      })
    }

    return Array.from(merged.values())
  })

  const selectedPlatform = computed(() => {
    const platform = platforms.value.find(item => item.id === selectedPlatformId.value)
    if (!platform || isGlobalScope.value) return platform
    return {
      ...platform,
      skill_dir: platform.supports_skills ? workspaceSkillPath(platform.id) : '',
    }
  })

  const sharedSkillDir = computed(() => {
    const codex = platforms.value.find(item => item.id === 'codex')
    if (!codex) return ''
    return isGlobalScope.value ? codex.skill_dir : workspaceSkillPath('codex')
  })

  // Global search across all plugins (skills + MCP)
  const searchQuery = ref('')
  const searchResults = ref<api.PluginSearchResult[]>([])
  const isSearching = ref(false)

  const platformMatchCounts = computed<Record<string, number>>(() => {
    const counts: Record<string, number> = {}
    if (!searchQuery.value.trim()) return counts
    for (const r of searchResults.value) {
      counts[r.platform_id] = (counts[r.platform_id] || 0) + 1
    }
    return counts
  })

  let revision = 0
  let loadRevision = 0
  let catalog: ReturnType<typeof buildCatalog> | undefined
  const searchFailed = ref<string[]>([])
  const searchError = ref('')

  async function buildCatalog(dir: string) {
    const failed: string[] = []
    const native = async (id: string, load: () => Promise<any[]>): Promise<api.PluginSearchResult[]> => {
      const platform = platforms.value.find(p => p.id === id)
      if (!platform) return []
      const items = await load().catch(() => {
        failed.push(platform.display_name)
        return []
      })
      return items.map(item => ({
        platform_id: id, platform_name: platform.display_name, kind: 'native',
        name: item.name, description: item.description || '',
      }))
    }
    const [base, ...groups] = await Promise.all([
      api.searchPlugins('', dir),
      native('claude-code', () => api.listClaudePlugins(dir)),
      ...(dir ? [] : [native('zcode', api.getZCodePlugins), native('qwen', api.getQwenPlugins)]),
    ])
    return { rows: [...base.items, ...groups.flat()], failed: [...new Set([...base.failed, ...failed])] }
  }

  async function doSearch(query: string) {
    const trimmed = query.trim()
    if (!trimmed) return clearSearch()
    const request = ++revision
    const dir = workspaceDirectory.value
    searchQuery.value = trimmed
    searchError.value = ''
    searchFailed.value = []
    searchResults.value = []
    isSearching.value = true
    const q = trimmed.toLowerCase()
    try {
      catalog ??= buildCatalog(dir)
      const { rows, failed } = await catalog
      if (request !== revision || dir !== workspaceDirectory.value) return
      searchFailed.value = failed
      const results = rows.filter(r => [r.name, r.description, r.folder].some(value => value?.toLowerCase().includes(q)))
      searchResults.value = results
      if (results.length && !results.some(r => r.platform_id === selectedPlatformId.value)) {
        const first = platforms.value.find(p => results.some(r => r.platform_id === p.id))
        if (first) await selectPlatform(first.id)
      }
    } catch (e: any) {
      if (request !== revision) return
      catalog = undefined
      searchError.value = e?.General || e?.NotFound || e?.SyncError || e?.message || String(e)
    } finally {
      if (request === revision) isSearching.value = false
    }
  }

  function clearSearch() {
    revision++
    searchQuery.value = ''
    searchError.value = ''
    searchFailed.value = []
    searchResults.value = []
    isSearching.value = false
  }

  async function invalidateSearch() {
    catalog = undefined
    if (searchQuery.value) await doSearch(searchQuery.value)
  }

  async function loadPlatform(id: string) {
    selectedPlatformId.value = id
    localStorage.setItem('ah-plugin-platform', id)

    const hasSkills = skillsStore.platforms.some(platform => platform.id === id)
    const hasMcp = mcpStore.platforms.some(platform => platform.id === id)

    await Promise.all([
      hasSkills
        ? skillsStore.selectPlatform(id, workspaceDirectory.value)
        : skillsStore.clearPlatform(id, workspaceDirectory.value),
      hasMcp
        ? mcpStore.selectPlatform(id, workspaceDirectory.value)
        : mcpStore.clearPlatform(id, workspaceDirectory.value),
      id === 'claude-code'
        ? claudePluginsStore.loadPlugins(workspaceDirectory.value)
        : Promise.resolve(claudePluginsStore.clear()),
      // ZCode 插件市场只有用户级数据，项目目录范围不展示。
      id === 'zcode' && !workspaceDirectory.value
        ? zcodePluginsStore.loadPlugins()
        : Promise.resolve(zcodePluginsStore.clear()),
      // Qwen Code 扩展同理：只有用户级（~/.qwen/extensions）。
      id === 'qwen' && !workspaceDirectory.value
        ? qwenPluginsStore.loadPlugins()
        : Promise.resolve(qwenPluginsStore.clear()),
    ])
  }

  async function refreshPlatforms() {
    const request = ++loadRevision
    revision++
    catalog = undefined
    isLoading.value = true
    isSearching.value = false
    loadError.value = ''
    try {
      await Promise.all([
        skillsStore.refreshPlatforms(),
        mcpStore.refreshPlatforms(workspaceDirectory.value),
      ])

      if (request !== loadRevision) return
      const nextId = platforms.value.some(platform => platform.id === selectedPlatformId.value)
        ? selectedPlatformId.value
        : platforms.value[0]?.id ?? null

      if (nextId) await loadPlatform(nextId)
      if (request === loadRevision) await invalidateSearch()
    } catch (e: any) {
      if (request !== loadRevision) return
      loadError.value = e?.General || e?.NotFound || e?.SyncError || e?.message || String(e)
    } finally {
      if (request === loadRevision) isLoading.value = false
    }
  }

  async function selectPlatform(id: string) {
    if (id === selectedPlatformId.value
      && skillsStore.selectedPlatformId === id
      && (mcpStore.selectedPlatformId === id || !selectedPlatform.value?.supports_mcp)) return
    await loadPlatform(id)
  }

  async function setWorkspaceDirectory(directory: string | null) {
    const next = directory?.trim() || ''
    if (next === workspaceDirectory.value) return
    workspaceDirectory.value = next
    if (next) localStorage.setItem('ah-plugin-workspace-dir', next)
    else localStorage.removeItem('ah-plugin-workspace-dir')

    const id = selectedPlatformId.value || ''
    skillsStore.clearPlatform(id, next)
    mcpStore.clearPlatform(id, next)
    claudePluginsStore.clear()
    zcodePluginsStore.clear()
    qwenPluginsStore.clear()
    searchResults.value = []
    await refreshPlatforms()
  }

  return {
    platforms,
    selectedPlatformId,
    selectedPlatform,
    sharedSkillDir,
    workspaceDirectory,
    isGlobalScope,
    isLoading, loadError,
    searchQuery, searchError, searchFailed, invalidateSearch,
    searchResults,
    isSearching,
    platformMatchCounts,
    doSearch,
    clearSearch,
    refreshPlatforms,
    selectPlatform,
    setWorkspaceDirectory,
  }
})
