import { defineStore } from 'pinia'
import { ref, computed, reactive } from 'vue'
import * as api from '@/lib/api'

/** Pseudo-platform of the Sessions sidebar: "Live Activity" aggregates
 *  real-time running/waiting/unread and recently monitored sessions. */
export const LIVE_PLATFORM_ID = 'live'

/** Pseudo-platform of the Sessions sidebar: "All" shows aggregate statistics
 *  only — no session list, no per-platform search. */
export const STATS_PLATFORM_ID = 'all'

export type SessionStatsRange = '1d' | '7d' | '31d'

const STATS_RANGE_KEY = 'ah-session-stats-range'
const STATS_RANGE_DAYS: Record<SessionStatsRange, number> = { '1d': 1, '7d': 7, '31d': 31 }

function readStatsRange(): SessionStatsRange {
  try {
    const stored = localStorage.getItem(STATS_RANGE_KEY)
    if (stored === '1d' || stored === '7d' || stored === '31d') return stored
  } catch {
    /* Private mode: fall through to the default window. */
  }
  return '7d'
}

export const useSessionsStore = defineStore('sessions', () => {
  const platforms = ref<any[]>([])
  const sessions = ref<any[]>([])
  const selectedPlatformId = ref<string | null>(null)
  const selectedPathFilter = ref('all')
  const pathOptions = ref<string[]>(['all', 'unknown'])
  const searchedDirs = ref<string[]>([])
  const sessionTotal = ref(0)
  const sessionOffset = ref(0)
  const hasMore = ref(false)
  const isLoading = ref(false)
  const loadingMore = ref(false)
  const loadError = ref('')
  const pageSize = 150

  const searchQuery = ref('')
  const searchResults = ref<api.SearchGroup[]>([])
  const searchRole = ref('')
  const searchDays = ref(0)
  const searchExtras = ref(false)
  const searchNext = ref<number | null>(null)
  const searchFailed = ref(0)
  const searchScope = computed(() => directoryFilter.value || selectedPathFilter.value || 'all')
  let searchRequest = 0
  let scopeRevision = 0
  let loadingRequest = 0
  let listRequest = 0
  let statsRequest = 0
  let platformRequest = 0
  const isSearching = ref(false)
  const searchError = ref('')

  // Per-id map so toggling one card only invalidates that card's selected
  // binding, not the whole Set. No explicit selection mode — checkboxes are
  // always on the list, and bulk actions appear when anything is checked.
  const selectedMap = reactive<Record<string, true>>({})
  const isBulkDeleting = ref(false)
  const isBulkExporting = ref(false)

  // Directory filter for path-first session exploration (mirrors plugins workspace)
  const directoryFilter = ref<string | null>(localStorage.getItem('ah-sessions-directory-filter') || null)

  // ---------------------------------------------------------------------------
  // Statistics ("All" view)
  // ---------------------------------------------------------------------------
  // Counted by the backend (one transcript pass per session, memoized there),
  // so range switches reuse everything the previous window already counted.
  // Kept in the store rather than the view: entering the Sessions tab remounts
  // the view, and the tallies should not flash away in between.
  const statsRange = ref<SessionStatsRange>(readStatsRange())
  const stats = ref<api.SessionStatsReport | null>(null)
  const statsLoading = ref(false)
  const statsError = ref('')

  const isLiveView = computed(() => selectedPlatformId.value === LIVE_PLATFORM_ID)
  const isStatsView = computed(() => selectedPlatformId.value === STATS_PLATFORM_ID)

  async function loadStats() {
    const request = ++statsRequest
    statsLoading.value = true
    statsError.value = ''
    try {
      const report = await api.getSessionStats(STATS_RANGE_DAYS[statsRange.value], directoryFilter.value)
      if (request === statsRequest) stats.value = report
    } catch (e: any) {
      if (request !== statsRequest) return
      statsError.value = e?.SyncError || e?.message || String(e)
    } finally {
      if (request === statsRequest) statsLoading.value = false
    }
  }

  async function setStatsRange(range: SessionStatsRange) {
    if (range === statsRange.value && stats.value) return
    statsRange.value = range
    try {
      localStorage.setItem(STATS_RANGE_KEY, range)
    } catch {
      /* Preference only — a blocked storage must not break the switch. */
    }
    await loadStats()
  }

  /** Enter the "Live Activity" real-time monitor view inside Sessions. */
  function selectLive() {
    selectedPlatformId.value = LIVE_PLATFORM_ID
    selectedPathFilter.value = 'all'
    resetScope()
    sessions.value = []
    sessionTotal.value = 0
    hasMore.value = false
    previewSession.value = null
    loadError.value = ''
    loadingRequest++
    isLoading.value = false
    clearSelection()
  }

  /** Enter the "All" statistics view. */
  async function selectStats() {
    selectedPlatformId.value = STATS_PLATFORM_ID
    selectedPathFilter.value = 'all'
    resetScope()
    clearSelection()
    await withLoading(loadStats)
  }

  async function withLoading(load: () => Promise<void>) {
    const request = ++loadingRequest
    isLoading.value = true
    try {
      await load()
    } finally {
      if (request === loadingRequest) isLoading.value = false
    }
  }

  async function refreshPlatforms(keepPathFilter = false) {
    await withLoading(() => refreshScope(keepPathFilter))
  }

  async function refreshScope(keepPathFilter: boolean) {
    loadError.value = ''
    const scope = scopeRevision
    const request = ++platformRequest
    try {
      const rows = await api.listSessionPlatforms(directoryFilter.value)
      if (request !== platformRequest) return
      platforms.value = rows
    } catch (e: any) {
      if (request !== platformRequest) return
      platforms.value = []
      loadError.value = e?.SyncError || e?.message || String(e)
    }
    if (scope !== scopeRevision) return
    if (platforms.value.length === 0) {
      const error = loadError.value
      resetScope()
      loadError.value = error
      if (selectedPlatformId.value !== LIVE_PLATFORM_ID) {
        selectedPlatformId.value = null
      }
      sessions.value = []
      previewSession.value = null
      previewPlatformId.value = null
      return
    }
    // "Live" and "All" are pseudo-platforms that remain selectable even when not in platforms[].
    if (selectedPlatformId.value !== STATS_PLATFORM_ID && selectedPlatformId.value !== LIVE_PLATFORM_ID) {
      const exists = platforms.value.some(p => p.id === selectedPlatformId.value)
      if (!exists) {
        resetScope()
        selectedPlatformId.value = platforms.value[0].id
      }
    }
    if (!keepPathFilter) {
      selectedPathFilter.value = directoryFilter.value || 'all'
    }
    if (isLiveView.value) {
      sessions.value = []
      return
    }
    if (isStatsView.value) {
      await loadStats()
      return
    }
    await loadSessions(false)
    if (request === platformRequest && scope === scopeRevision && searchQuery.value) await doSearch(searchQuery.value)
  }

  // Modal open state only — fetching lives in the shared SessionMessagesModal /
  // SessionResumeModal components, which load through the sessions backend by
  // platform/session identity. The Monitor view reuses the same components.
  const messagesModalOpen = ref(false)
  const activeSession = ref<any | null>(null)

  function openMessages(session: any) {
    activeSession.value = session
    messagesModalOpen.value = true
    rememberPreview(selectedPlatformId.value || session?.platform_id, session?.id)
  }

  // ---------------------------------------------------------------------------
  // Preview session — the wide-screen reading pane of the Sessions browser
  // ---------------------------------------------------------------------------
  // A third kind of "current session", deliberately kept apart from selectedMap
  // (batch checkboxes) and from the messages modal, which stays the narrow-window
  // path. Nothing here fetches: the pane and the modal share SessionMessagesPanel,
  // which loads messages itself. The last previewed session per platform is
  // remembered so coming back to a platform lands where you left off.
  const PREVIEW_MEMORY_KEY = 'ah-session-preview'
  const previewSession = ref<any | null>(null)
  // Platform the current preview was picked for. Session ids are only unique
  // per platform, so "is this row still the preview?" must be asked per
  // platform — otherwise switching platforms can silently keep the old row.
  const previewPlatformId = ref<string | null>(null)

  function readPreviewMemory(): Record<string, string> {
    try {
      const parsed = JSON.parse(localStorage.getItem(PREVIEW_MEMORY_KEY) || '{}')
      return parsed && typeof parsed === 'object' ? parsed : {}
    } catch {
      return {}
    }
  }

  function rememberPreview(platformId: string | null | undefined, sessionId: string | null | undefined) {
    if (!platformId || !sessionId) return
    try {
      const memory = readPreviewMemory()
      memory[platformId] = sessionId
      localStorage.setItem(PREVIEW_MEMORY_KEY, JSON.stringify(memory))
    } catch {
      /* Private mode / quota: the memory is a nicety, never a requirement. */
    }
  }

  /** Decide what the pane shows after the list changed: keep the current preview
   *  while it is still listed, else restore this platform's remembered session,
   *  else fall back to the newest one (the list is updated_at DESC). Never pulls
   *  extra pages to hunt for a remembered id that is not loaded yet. */
  function ensurePreview() {
    const list = sessions.value
    const platformId = selectedPlatformId.value
    if (list.length === 0 || !platformId) {
      previewSession.value = null
      previewPlatformId.value = null
      return
    }
    const currentId = previewSession.value?.id
    const kept =
      previewPlatformId.value === platformId && currentId
        ? list.find((session: any) => session.id === currentId)
        : null
    if (kept) {
      // Re-point at the freshly loaded row so title/time/metadata stay current.
      previewSession.value = kept
      return
    }
    const rememberedId = readPreviewMemory()[platformId]
    previewSession.value = (rememberedId && list.find((session: any) => session.id === rememberedId)) || list[0]
    previewPlatformId.value = platformId
  }

  function openPreview(session: any) {
    previewSession.value = session
    // Keyed by the browsed platform, not by the row's own platform_id: the
    // memory is read back with selectedPlatformId, and the two can differ
    // (a client-source row, a platform whose adapter relabels sessions).
    const platformId = selectedPlatformId.value || session?.platform_id || null
    previewPlatformId.value = platformId
    rememberPreview(platformId, session?.id)
  }

  async function loadSessions(append: boolean) {
    if (!selectedPlatformId.value || isLiveView.value || isStatsView.value) return
    const request = ++listRequest
    const offset = append ? sessionOffset.value : 0
    const filter = directoryFilter.value || selectedPathFilter.value || 'all'
    try {
      const page = await api.listSessions(selectedPlatformId.value, filter, offset, pageSize)
      if (request !== listRequest) return
      const pagePaths = Array.isArray(page?.paths) && page.paths.length > 0 ? page.paths : ['all', 'unknown']
      if (directoryFilter.value && !pagePaths.includes(directoryFilter.value)) {
        pagePaths.push(directoryFilter.value)
      }
      pathOptions.value = pagePaths
      searchedDirs.value = Array.isArray(page?.searched_dirs) ? page.searched_dirs : []
      const pageSessions = Array.isArray(page?.sessions) ? page.sessions : []
      sessions.value = append ? [...sessions.value, ...pageSessions] : pageSessions
      sessionTotal.value = Number(page?.total) || sessions.value.length
      sessionOffset.value = (Number(page?.offset ?? offset)) + pageSessions.length
      hasMore.value = Boolean(page?.has_more) && sessionOffset.value < sessionTotal.value
      loadError.value = ''
    } catch (e: any) {
      if (request !== listRequest) return
      if (!append) {
        sessions.value = []
        searchedDirs.value = []
        sessionTotal.value = 0
        hasMore.value = false
        loadError.value = e?.SyncError || e?.message || String(e)
      }
    }
    ensurePreview()
  }

  async function setDirectoryFilter(directory: string | null) {
    directoryFilter.value = directory || null
    if (directory) {
      localStorage.setItem('ah-sessions-directory-filter', directory)
      selectedPathFilter.value = directory
    } else {
      localStorage.removeItem('ah-sessions-directory-filter')
      selectedPathFilter.value = 'all'
    }
    resetScope()
    clearSelection()
    await refreshPlatforms(true)
  }

  async function selectPlatform(id: string) {
    if (id === LIVE_PLATFORM_ID) {
      selectLive()
      return
    }
    if (id === STATS_PLATFORM_ID) {
      await selectStats()
      return
    }
    selectedPlatformId.value = id
    selectedPathFilter.value = directoryFilter.value || 'all'
    resetScope()
    clearSelection()
    await withLoading(() => loadSessions(false))
  }

  // Resume modal open state (SessionResumeModal fetches the preview itself).
  const resumeModalOpen = ref(false)
  const resumeTarget = ref<any | null>(null)

  function openResume(session: any) {
    resumeTarget.value = session
    resumeModalOpen.value = true
  }

  async function changePathFilter(filter: string) {
    selectedPathFilter.value = filter
    const previous = searchQuery.value
    resetScope(Boolean(previous))
    clearSelection()
    if (previous) void doSearch(previous)
    await withLoading(() => loadSessions(false))
  }

  function cancelSearch() {
    searchRequest++
    if (isSearching.value) void api.cancelSessionSearch().catch(() => {})
    isSearching.value = false
  }

  function clearSearch() {
    cancelSearch()
    searchQuery.value = ''
    searchError.value = ''
    searchResults.value = []
    searchNext.value = null
    searchFailed.value = 0
  }

  function resetScope(keepFilters = false) {
    scopeRevision++
    loadingMore.value = false
    sessionTotal.value = 0
    loadError.value = ''
    listRequest++
    statsRequest++
    statsLoading.value = false
    clearSearch()
    sessions.value = []
    searchedDirs.value = []
    previewSession.value = null
    messagesModalOpen.value = false
    resumeModalOpen.value = false
    sessionOffset.value = 0
    hasMore.value = false
    if (!keepFilters) {
      searchRole.value = ''
      searchDays.value = 0
      searchExtras.value = false
    }
  }

  async function doSearch(query: string, append = false, expand?: api.SearchGroup) {
    const q = query.trim()
    const platform = selectedPlatformId.value
    if (!q || !platform || isStatsView.value || isLiveView.value) return clearSearch()
    const request = ++searchRequest
    const pathFilter = searchScope.value
    const valid = () => request === searchRequest && platform === selectedPlatformId.value && pathFilter === searchScope.value
    searchQuery.value = q
    if (!append && !expand) {
      searchResults.value = []
      searchFailed.value = 0
      searchNext.value = null
    }
    searchError.value = ''
    isSearching.value = true
    const options = {
      pathFilter, days: searchDays.value, extras: searchExtras.value,
      role: searchRole.value === 'title' ? '' : searchRole.value,
      titlesOnly: searchRole.value === 'title',
      offset: append ? (searchNext.value ?? 0) : 0,
      sessionId: expand?.session_id, hitOffset: expand?.hits.length ?? 0,
    }
    try {
      const token = await api.cancelSessionSearch()
      if (!valid()) return
      const page = await api.searchSessionMessages(platform, q, options, token)
      if (!valid()) return
      searchFailed.value += page.failed
      if (expand) {
        const row = page.groups.find(group => group.session_id === expand.session_id)
        if (row) expand.hits.push(...row.hits)
        expand.count = row?.count ?? expand.hits.length
      } else {
        const seen = new Set(append ? searchResults.value.map(group => group.session_id) : [])
        searchResults.value = append ? [...searchResults.value, ...page.groups.filter(group => !seen.has(group.session_id))] : page.groups
        searchNext.value = page.next
      }
    } catch (e: any) {
      if (valid()) searchError.value = e?.message || e?.SyncError || String(e)
    } finally {
      if (request === searchRequest) isSearching.value = false
    }
  }

  async function loadMore() {
    if (loadingMore.value || !hasMore.value) return
    const scope = scopeRevision
    loadingMore.value = true
    try {
      await loadSessions(true)
    } finally {
      if (scope === scopeRevision) loadingMore.value = false
    }
  }

  function clearSelection() {
    for (const id of Object.keys(selectedMap)) delete selectedMap[id]
  }

  function toggleSelected(id: string) {
    if (selectedMap[id]) delete selectedMap[id]
    else selectedMap[id] = true
  }

  function selectAllLoaded() {
    for (const session of sessions.value) selectedMap[session.id] = true
  }

  function selectRange(fromId: string, toId: string) {
    const ids = sessions.value.map(session => session.id as string)
    const from = ids.indexOf(fromId)
    const to = ids.indexOf(toId)
    if (from < 0 || to < 0) {
      toggleSelected(toId)
      return
    }
    const start = Math.min(from, to)
    const end = Math.max(from, to)
    for (let i = start; i <= end; i++) selectedMap[ids[i]] = true
  }

  function isSelected(id: string) {
    return selectedMap[id] === true
  }

  const selectedCount = computed(() => Object.keys(selectedMap).length)

  async function bulkDelete(): Promise<{ deleted: number; failed: Array<{ session_id: string; error: string }> }> {
    const platformId = selectedPlatformId.value
    const ids = Object.keys(selectedMap)
    if (!platformId || ids.length === 0) {
      return { deleted: 0, failed: [] }
    }
    const scope = scopeRevision
    isBulkDeleting.value = true
    try {
      const result = await api.deleteSessions(platformId, ids)
      // Refresh once (not per-item). Reuse the path-filter-preserving refresh.
      if (scope === scopeRevision) await refreshPlatforms(true)
      if (scope === scopeRevision) {
        clearSelection()
        for (const failure of result.failed) selectedMap[failure.session_id] = true
      }
      return result
    } finally {
      isBulkDeleting.value = false
    }
  }

  async function bulkExport(locale: string): Promise<api.SessionExportResult | null> {
    const platformId = selectedPlatformId.value
    const ids = Object.keys(selectedMap)
    if (!platformId || ids.length === 0) return null
    isBulkExporting.value = true
    try {
      return await api.exportSessionsHtml(platformId, ids, locale)
    } finally {
      isBulkExporting.value = false
    }
  }

  return {
    platforms, sessions, selectedPlatformId, selectedPathFilter, pathOptions, searchedDirs,
    sessionTotal, sessionOffset, hasMore,
    isLoading, loadingMore, loadError,
    directoryFilter, setDirectoryFilter,
    statsRange, stats, statsLoading, statsError, isLiveView, isStatsView,
    selectLive, selectStats, setStatsRange, loadStats,
    messagesModalOpen, activeSession,
    previewSession, openPreview, ensurePreview,
    resumeModalOpen, resumeTarget,
    searchQuery, searchResults, isSearching, searchError, clearSearch, cancelSearch,
    searchRole, searchDays, searchExtras, searchScope, searchNext, searchFailed,
    selectedMap, selectedCount, isBulkDeleting, isBulkExporting, isSelected,
    refreshPlatforms, loadSessions, selectPlatform, openResume,
    changePathFilter, loadMore, openMessages, doSearch,
    toggleSelected, selectAllLoaded, selectRange, clearSelection, bulkDelete, bulkExport,
  }
})
