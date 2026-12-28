<script setup lang="ts">
import { useI18n } from 'vue-i18n'
import { useSessionsStore } from '@/stores/sessions'
import { formatInt, formatSessionTime, isPlatformResumable, highlightText } from '@/lib/utils'
import { useToast } from '@/composables/useToast'
import { useHoverResetBool } from '@/composables/useHoverReset'
import type { SearchGroup, SearchHit } from '@/lib/api'
import { compactSessionPreview } from '@/lib/session-display'
import * as api from '@/lib/api'
import { computed, onMounted, onUnmounted, ref, watch } from 'vue'
import AppLoading from '@/components/ui/AppLoading.vue'
import { CheckCheck, Folder, MessagesSquare, PanelRightClose, PanelRightOpen, Play, Search, X } from 'lucide-vue-next'
import AppSelect from '@/components/ui/AppSelect.vue'
import AgentIcon from '@/components/agents/AgentIcon.vue'
import MonitorHookModal from '@/components/monitor/MonitorHookModal.vue'
import MonitorHookPill from '@/components/monitor/MonitorHookPill.vue'
import SessionCard from '@/components/sessions/SessionCard.vue'
import SessionClientIcon from '@/components/sessions/SessionClientIcon.vue'
import SessionLiveView from '@/components/sessions/SessionLiveView.vue'
import SessionMessagesModal from '@/components/sessions/SessionMessagesModal.vue'
import SessionMessagesPanel from '@/components/sessions/SessionMessagesPanel.vue'
import SessionResumeModal from '@/components/sessions/SessionResumeModal.vue'
import SessionStatsView from '@/components/sessions/SessionStatsView.vue'
import {
  formatExactMonitorTime,
  formatRelativeMonitorTime,
  isPluginMonitorAgent,
  monitorSessionPreviewText,
} from '@/lib/monitor-helpers'
import {
  MONITOR_AGENT_PLATFORM,
  platformToMonitorAgent,
  useSessionMonitorStore,
  type AgentSessionState,
  type HookAgent,
} from '@/stores/session-monitor'

const { t, locale } = useI18n()
const store = useSessionsStore()
const monitorStore = useSessionMonitorStore()
const { showToast } = useToast()

const pathFilterModel = computed({
  get: () => store.selectedPathFilter,
  set: (val: string) => store.changePathFilter(val),
})

const pathSelectOptions = computed(() =>
  store.pathOptions.map(p => ({
    value: p,
    label:
      p === 'all'
        ? t('session.path_filter_all')
        : p === 'unknown'
          ? t('session.path_filter_unknown')
          : p,
  })),
)

const loadMoreSentinel = ref<HTMLElement | null>(null)
const listBody = ref<HTMLElement | null>(null)
let observer: IntersectionObserver | null = null

// ---------------------------------------------------------------------------
// Wide-screen master–detail. A split only earns its keep when BOTH panes still
// fit what they are for, so the threshold is the sum of their comfortable
// widths rather than "whatever is left over":
//   list  30rem — a full badge/time row plus a title that is not chopped short
//   pane  44rem — a transcript measure you can actually read
// Below that, one full-width column beats two cramped ones (see the fluid /
// roomy content modifiers below). Keep these numbers in step with the
// --session-* variables in the style block.
// Measured on the page element, not the viewport: the sidebar can collapse (or
// be a different width) without the window changing size.
// ---------------------------------------------------------------------------
const SPLIT_MIN_WIDTH = 480 + 704 // 30rem list + 44rem pane
const PANE_COLLAPSED_KEY = 'ah-session-pane-collapsed'

const pageRoot = ref<HTMLElement | null>(null)
const isSplit = ref(false)
const paneCollapsed = ref(localStorage.getItem(PANE_COLLAPSED_KEY) === '1')
let pageObserver: ResizeObserver | null = null

function measurePage() {
  isSplit.value = (pageRoot.value?.clientWidth || 0) >= SPLIT_MIN_WIDTH
}

function togglePane() {
  paneCollapsed.value = !paneCollapsed.value
  try {
    localStorage.setItem(PANE_COLLAPSED_KEY, paneCollapsed.value ? '1' : '0')
  } catch {
    /* Preference only — a blocked storage must not break the toggle. */
  }
}

/** Card click: preview in the pane when it is open, modal otherwise. */
function handleOpen(session: any) {
  if (isSplit.value && !paneCollapsed.value) store.openPreview(session)
  else store.openMessages(session)
}

function previewTitle(session: any): string {
  return compactSessionPreview(session?.title) || t('session.untitled')
}

/** Same badge resolution as the list cards, so the pane names the client the
 *  same way the selected row does. */
const previewBadge = computed(() => sessionBadge(store.previewSession || {}))
const previewBadgeAgentId = computed(() => sessionBadgeAgentId(store.previewSession || {}) || '')
const previewBadgeIcon = computed(() => sessionBadgeIcon(store.previewSession || {}) || '')

/** Empty-pane copy. When the list itself is empty the pane only echoes the
 *  list's own message (one quiet line, no illustration, no second paragraph). */
const paneEmptyTitle = computed(() => {
  if (store.sessions.length > 0 || pinnedLiveItems.value.length > 0) return t('session.preview_empty')
  return store.searchScope !== 'all' ? t('session.path_filter_empty') : t('session.no_sessions')
})
const paneEmptyHint = computed(() =>
  (store.sessions.length > 0 || pinnedLiveItems.value.length > 0) ? t('session.preview_empty_hint') : '',
)

function setupObserver() {
  if (observer) observer.disconnect()
  if (typeof IntersectionObserver === 'undefined') return

  observer = new IntersectionObserver(
    entries => {
      if (entries[0]?.isIntersecting && store.hasMore && !store.loadingMore && !store.isLoading) {
        store.loadMore()
      }
    },
    { root: listBody.value, rootMargin: '300px' },
  )

  if (loadMoreSentinel.value) {
    observer.observe(loadMoreSentinel.value)
  }
}

const selectAnchorId = ref<string | null>(null)

const allLoadedSelected = computed(() =>
  store.sessions.length > 0 && store.sessions.every(session => store.selectedMap[session.id]),
)

function isTypingTarget(target: EventTarget | null) {
  if (!(target instanceof HTMLElement)) return false
  return Boolean(target.closest('input, textarea, select, [contenteditable="true"]'))
}

function onKeydown(event: KeyboardEvent) {
  if (store.searchQuery || store.messagesModalOpen || store.resumeModalOpen) return
  if (isTypingTarget(event.target)) return
  if (event.key === 'Escape' && store.selectedCount > 0) {
    event.preventDefault()
    store.clearSelection()
    selectAnchorId.value = null
    return
  }
  if ((event.metaKey || event.ctrlKey) && event.key.toLowerCase() === 'a') {
    event.preventDefault()
    store.selectAllLoaded()
  }
}

const relativeNow = ref(Date.now())
let relativeClock: ReturnType<typeof window.setInterval> | null = null
const locatedSessionId = ref<string | null>(null)
let locateHighlightTimer: ReturnType<typeof setTimeout> | null = null

const currentMonitorAgent = computed(() => platformToMonitorAgent(store.selectedPlatformId))
const hasMonitorAgent = computed(() => Boolean(currentMonitorAgent.value && monitorStore.isAgentAvailable(currentMonitorAgent.value)))
const currentHookStatus = computed(() => currentMonitorAgent.value ? monitorStore.hookStatuses[currentMonitorAgent.value] : null)
const currentHookOutdated = computed(() => Boolean(currentHookStatus.value && !currentHookStatus.value.installed && currentHookStatus.value.managedHandlerCount > 0))

const platformMonitorNotice = computed<{ kind: 'warning' | 'error'; text: string; outdatedAgent: HookAgent | null } | null>(() => {
  if (monitorStore.error) return { kind: 'error', text: monitorStore.error, outdatedAgent: null }
  if (currentHookStatus.value?.issue) {
    return {
      kind: 'warning',
      text: currentHookStatus.value.issue,
      outdatedAgent: currentHookOutdated.value ? currentMonitorAgent.value : null,
    }
  }
  if (currentHookOutdated.value && currentMonitorAgent.value) {
    const agent = currentMonitorAgent.value
    const agentName = t(`session_monitor.agent_${agent}`)
    return {
      kind: 'warning',
      text: t(
        isPluginMonitorAgent(agent) ? 'session_monitor.plugin_upgrade_hint' : 'session_monitor.hook_upgrade_hint',
        { agents: agentName },
      ),
      outdatedAgent: agent,
    }
  }
  return null
})

function matchesActivePathFilter(cwd: string | null | undefined, filter: string): boolean {
  const normalizedCwd = (cwd || '').trim().toLowerCase()
  if (filter === 'unknown') return !normalizedCwd
  const normalizedFilter = filter.trim().toLowerCase()
  return normalizedCwd === normalizedFilter
    || normalizedCwd.startsWith(normalizedFilter + '/')
    || normalizedCwd.startsWith(normalizedFilter + '\\')
}

const pinnedLiveItems = computed(() => {
  const platformId = store.selectedPlatformId
  if (!platformId || store.isLiveView || store.isStatsView) return []
  const liveList = monitorStore.getPlatformLiveSessions(platformId)
  if (liveList.length === 0) return []
  const activeFilter = store.directoryFilter || (store.selectedPathFilter !== 'all' ? store.selectedPathFilter : null)
  const diskById = new Map(store.sessions.map(s => [s.id, s]))

  return liveList
    .filter(live => !activeFilter || matchesActivePathFilter(live.cwd, activeFilter))
    .map(live => {
      const disk = diskById.get(live.sessionId)
      const mergedSession = disk
        ? {
            ...disk,
            title: disk.title || live.userPrompt || '',
            project_path: disk.project_path || live.cwd || '',
            source: disk.source || live.source,
            updated_at: disk.updated_at || (live.updatedAt ? live.updatedAt / 1000 : undefined),
          }
        : {
            id: live.sessionId,
            platform_id: platformId,
            title: live.userPrompt || '',
            project_path: live.cwd || '',
            source: live.source,
            updated_at: live.updatedAt ? live.updatedAt / 1000 : 0,
            started_at: live.updatedAt ? live.updatedAt / 1000 : 0,
          }
      return { live, mergedSession: { ...mergedSession, monitorSession: live } }
    })
})

const pinnedLiveIdSet = computed(() => new Set(pinnedLiveItems.value.map(item => item.live.sessionId)))
const regularSessions = computed(() => store.sessions.filter(s => !pinnedLiveIdSet.value.has(s.id)))
const hasPinnedUnread = computed(() => pinnedLiveItems.value.some(item => item.live.unread))

function liveCardPreviewText(live: AgentSessionState): string {
  const agentName = currentMonitorAgent.value ? t(`session_monitor.agent_${currentMonitorAgent.value}`) : platformName(store.selectedPlatformId || undefined)
  return monitorSessionPreviewText(live, agentName, t)
}

function handleOpenLiveItem(item: { live: AgentSessionState; mergedSession: any }) {
  if (item.live.unread) {
    void monitorStore.markSessionRead(item.live)
  }
  if (isSplit.value && !paneCollapsed.value) {
    store.openPreview(item.mergedSession)
  } else {
    store.openMessages(item.mergedSession)
  }
}

async function handleMarkPlatformAllRead() {
  if (!currentMonitorAgent.value) return
  await monitorStore.markAllRead(currentMonitorAgent.value)
  showToast(t('session_monitor.all_read_success'), 'success')
}

function tryLocateInSessions() {
  const target = monitorStore.pendingLocateSession
  if (!target || store.isLiveView || store.isStatsView || store.isLoading) return
  if (MONITOR_AGENT_PLATFORM[target.agent] !== store.selectedPlatformId) return

  const pinned = pinnedLiveItems.value.find(item => item.live.sessionId === target.sessionId)
  const disk = store.sessions.find(s => s.id === target.sessionId)
  if (pinned) {
    handleOpenLiveItem(pinned)
  } else if (disk) {
    handleOpen(disk)
  }

  monitorStore.pendingLocateSession = null
  locatedSessionId.value = target.sessionId
  if (locateHighlightTimer) clearTimeout(locateHighlightTimer)
  locateHighlightTimer = setTimeout(() => {
    if (locatedSessionId.value === target.sessionId) locatedSessionId.value = null
  }, 2500)

  requestAnimationFrame(() => {
    const el = document.querySelector(`[data-session-id="${target.sessionId}"]`) as HTMLElement | null
    el?.scrollIntoView({ behavior: 'smooth', block: 'center' })
  })
}

watch(
  [() => monitorStore.pendingLocateSession, () => store.selectedPlatformId, () => store.isLoading, pinnedLiveItems, () => store.sessions],
  () => {
    if (monitorStore.pendingLocateSession) {
      tryLocateInSessions()
    }
  },
  { immediate: true },
)

onMounted(() => {
  relativeNow.value = Date.now()
  relativeClock = window.setInterval(() => {
    relativeNow.value = Date.now()
  }, 30_000)
  monitorStore.initialize()
  setupObserver()
  measurePage()
  if (typeof ResizeObserver !== 'undefined') {
    pageObserver = new ResizeObserver(measurePage)
    if (pageRoot.value) pageObserver.observe(pageRoot.value)
  }
  window.addEventListener('keydown', onKeydown)
})

watch([loadMoreSentinel, listBody], () => {
  setupObserver()
})

onUnmounted(() => {
  store.cancelSearch()
  observer?.disconnect()
  pageObserver?.disconnect()
  window.removeEventListener('keydown', onKeydown)
  if (searchDebounceTimer) clearTimeout(searchDebounceTimer)
  if (relativeClock != null) window.clearInterval(relativeClock)
  if (locateHighlightTimer) clearTimeout(locateHighlightTimer)
})

function handleSelect(sessionId: string, event: MouseEvent) {
  if (event.shiftKey && selectAnchorId.value) {
    store.selectRange(selectAnchorId.value, sessionId)
    return
  }
  store.toggleSelected(sessionId)
  selectAnchorId.value = sessionId
}

function toggleSelectAll() {
  if (store.sessions.length === 0) return
  store.selectAllLoaded()
}

function clearSelection() {
  store.clearSelection()
  selectAnchorId.value = null
}

// Batch delete uses the same two-step confirm pattern as single delete: first
// click arms the chip, a second click fires bulkDelete. The chip disarms as
// soon as the pointer leaves the button.
const { armed: confirmBatch, arm: armBatch, reset: resetBatch } = useHoverResetBool()

watch(() => store.selectedCount, count => {
  if (count === 0) resetBatch()
})

async function handleBulkExport() {
  if (store.selectedCount === 0) {
    showToast(t('session.batch_select_none'), 'error')
    return
  }
  try {
    const result = await store.bulkExport(locale.value)
    if (result) {
      showToast(
        t('session.batch_exported', { sessions: result.session_count, messages: result.message_count }),
        'success',
        6000,
      )
    }
  } catch (e: any) {
    showToast(t('session.batch_export_failed', { error: e?.SyncError || e?.message || e }), 'error')
  }
}

async function handleBulkDelete() {
  if (store.selectedCount === 0) {
    showToast(t('session.batch_select_none'), 'error')
    return
  }
  if (!confirmBatch.value) {
    armBatch()
    return
  }
  resetBatch()
  const count = store.selectedCount
  try {
    const result = await store.bulkDelete()
    if (result.failed.length === 0) {
      showToast(t('session.batch_deleted', { deleted: result.deleted }), 'success')
    } else {
      showToast(
        t('session.batch_deleted_with_failed', { deleted: result.deleted, failed: result.failed.length }),
        result.deleted > 0 ? 'warning' : 'error',
        6000,
      )
    }
  } catch (e: any) {
    showToast(t('session.batch_delete_failed', { error: e?.SyncError || e?.message || e }), 'error')
  }
}

// Display name for the card's agent badge, resolved from the platforms list.
function platformName(platformId: string | undefined): string {
  const id = platformId || store.selectedPlatformId || ''
  return store.platforms.find(p => p.id === id)?.display_name || id
}

/** Badge with client-source refinement: Codex threads recorded as created by
 *  the ChatGPT desktop/IDE client (threads.source = "vscode") are marked as
 *  such; Kiro sessions all come from the kiro-cli transcript directory, so
 *  they are marked "Kiro CLI"; Antigravity splits CLI / desktop / IDE via
 *  app_data_dir; anything else keeps the plain platform name. */
function sessionBadge(session: { platform_id?: string; source?: string | null }): string {
  const id = session.platform_id || store.selectedPlatformId || ''
  if (id === 'codex' && session.source === 'chatgpt') {
    return t('session_monitor.source_chatgpt')
  }
  if (id === 'kiro' && session.source === 'terminal') {
    return t('session.source_kiro_cli')
  }
  if (id === 'cursor' && session.source === 'terminal') {
    return t('session.source_cursor_cli')
  }
  if (id === 'antigravity') {
    if (session.source === 'terminal') return t('session.source_antigravity_cli')
    if (session.source === 'antigravity-ide') return t('session.source_antigravity_ide')
    if (session.source === 'antigravity') return t('session.source_antigravity_app')
  }
  return platformName(session.platform_id)
}

/** ChatGPT is a concrete Codex client source, not a standalone platform.
 *  Its icon is therefore scoped to session cards only. */
function sessionBadgeIcon(session: { platform_id?: string; source?: string | null }): string | undefined {
  const id = session.platform_id || store.selectedPlatformId || ''
  return id === 'codex' && session.source === 'chatgpt' ? 'chatgpt' : undefined
}

/** Platform id for AgentIcon. ChatGPT badge uses SessionClientIcon instead. */
function sessionBadgeAgentId(session: { platform_id?: string; source?: string | null }): string | undefined {
  if (sessionBadgeIcon(session)) return undefined
  return session.platform_id || store.selectedPlatformId || undefined
}

// Single delete: the card already ran its two-step confirm, so this fires the
// real delete straight away (removes the on-disk session record).
async function handleDelete(session: any) {
  try {
    if (store.selectedMap[session.id]) store.toggleSelected(session.id)
    await api.deleteSession(session.platform_id || store.selectedPlatformId!, session.id)
    await store.refreshPlatforms(true)
    showToast(t('session.deleted'), 'success')
  } catch (e: any) {
    showToast(t('session.delete_failed', { error: e?.SyncError || e?.message || e }), 'error')
  }
}

const currentPlatformName = computed(() => {
  const p = store.platforms.find(p => p.id === store.selectedPlatformId)
  return p?.display_name || ''
})

const searchInputRef = ref<HTMLInputElement | null>(null)
const searchInputValue = ref(store.searchQuery)
let searchDebounceTimer: ReturnType<typeof setTimeout> | undefined

watch(() => store.searchQuery, (newVal) => {
  searchInputValue.value = newVal
})

watch([() => store.selectedPlatformId, () => store.searchScope], () => {
  clearTimeout(searchDebounceTimer)
  searchInputValue.value = store.searchQuery
})

const hitCount = computed(() => store.searchResults.reduce((sum, row) => sum + row.count, 0))

function runSearch() {
  clearTimeout(searchDebounceTimer)
  void store.doSearch(searchInputValue.value)
}
function handleSearchInput(e: Event) {
  clearTimeout(searchDebounceTimer)
  searchInputValue.value = (e.target as HTMLInputElement).value
  store.cancelSearch()
  if ((e as InputEvent).isComposing) return
  if (!searchInputValue.value.trim()) return store.clearSearch()
  searchDebounceTimer = setTimeout(runSearch, 250)
}
function clearSessionSearch() {
  clearTimeout(searchDebounceTimer)
  searchInputValue.value = ''
  store.clearSearch()
  searchInputRef.value?.focus()
}
function handleSearchKeydown(e: KeyboardEvent) {
  if (e.isComposing) return
  if (e.key === 'Enter') runSearch()
  if (e.key === 'Escape') {
    e.preventDefault()
    clearSessionSearch()
    searchInputRef.value?.blur()
  }
}
function handleOpenSearchResult(result: SearchGroup, hit?: SearchHit) {
  store.openMessages({
    id: result.session_id,
    title: result.session_title,
    project_path: result.project_path,
    platform_id: result.platform_id,
    stats: result.stats,
    target_ordinal: hit?.ordinal,
    target_field: hit?.field,
    target_timestamp: hit?.timestamp,
    search_query: hit ? store.searchQuery : undefined,
  })
}
</script>

<template>
  <div ref="pageRoot" class="session-page view-enter" :class="{ 'session-page--split': isSplit }">
      <!-- "Live": cross-agent real-time activity feed -->
      <SessionLiveView v-if="store.isLiveView" />

      <!-- "All": aggregate statistics only — no list, no reading pane. -->
      <SessionStatsView v-else-if="store.isStatsView" />

      <AppLoading v-else-if="store.isLoading" class="py-16">{{ t('session.loading_messages') }}</AppLoading>

      <div v-else-if="store.loadError" class="p-6" style="color: var(--danger)">{{ store.loadError }}</div>

      <div v-else-if="!store.selectedPlatformId" class="flex flex-col items-center justify-center py-20">
        <p style="color: var(--ink-3)">{{ t('session.select_platform') }}</p>
      </div>

      <template v-else>
        <!-- Filter / Action bar: integrated search and actions -->
        <div
          class="ah-filter-bar ah-filter-bar--list"
          :class="{ 'ah-filter-bar--selecting': !store.searchQuery && store.selectedCount > 0 }"
        >
          <div class="ah-filter-bar__inner flex items-center justify-between gap-3">
            <div class="flex items-center gap-2 min-w-0">
              <template v-if="store.searchQuery">
                <span class="text-sm font-medium truncate" style="color: var(--ink-2)">
                  {{ t('session.search_summary', { groups: store.searchResults.length, count: hitCount }) }}
                </span>
              </template>
              <template v-else>
                <span v-if="store.selectedCount > 0" class="ah-filter-bar__count">
                  {{ t('session.selected_count', { n: formatInt(store.selectedCount) }) }}
                </span>
                <span class="ah-filter-bar__stats">
                  {{ t('session.loaded_summary', { loaded: formatInt(store.sessions.length), total: formatInt(store.sessionTotal) }) }}
                </span>
              </template>
            </div>

            <div class="flex items-center gap-2 flex-none">
              <!-- Path filter (standard list only) -->
              <div
                v-if="!store.searchQuery && store.selectedCount === 0 && !store.directoryFilter && pathSelectOptions.length > 2"
                class="ah-path-select"
              >
                <AppSelect
                  v-model="pathFilterModel"
                  :options="pathSelectOptions"
                  searchable
                  :search-placeholder="t('session.path_filter_search')"
                  :search-empty="t('session.path_filter_search_empty')"
                  :search-clear-label="t('session.path_filter_search_clear')"
                >
                  <template #prefix>
                    <Folder :size="13" :stroke-width="2" />
                  </template>
                </AppSelect>
              </div>

              <!-- Search in action bar -->
              <div class="ah-session-search">
                <Search :size="13" :stroke-width="2" class="ah-session-search-icon" />
                <input
                  ref="searchInputRef"
                  type="text"
                  class="ah-session-search-input"
                  :placeholder="t('session.search_placeholder', { agent: currentPlatformName })"
                  :value="searchInputValue"
                  autocomplete="off"
                  spellcheck="false"
                  @input="handleSearchInput" @compositionend="handleSearchInput"
                  @keydown="handleSearchKeydown"
                />
                <button
                  v-if="searchInputValue"
                  type="button"
                  class="ah-session-search-clear"
                  :aria-label="t('session.clear_search')"
                  @mousedown.prevent
                  @click="clearSessionSearch"
                >
                  <X :size="12" :stroke-width="2.25" />
                </button>
              </div>

              <!-- Clear button when searching -->
              <button
                v-if="store.searchQuery"
                class="btn btn-secondary btn-sm"
                @click="clearSessionSearch"
              >
                {{ t('session.clear_search') }}
              </button>

              <!-- Standard action buttons -->
              <template v-else>
                <button
                  v-if="store.selectedCount > 0"
                  class="btn btn-secondary btn-sm"
                  @click="clearSelection"
                >
                  {{ t('session.batch_deselect') }}
                </button>
                <button
                  class="btn btn-secondary btn-sm"
                  :disabled="store.sessions.length === 0 || allLoadedSelected"
                  @click="toggleSelectAll"
                >
                  {{ t('session.batch_select_all') }}
                </button>
                <MonitorHookPill
                  v-if="store.selectedCount === 0 && hasMonitorAgent && currentMonitorAgent"
                  :agent="currentMonitorAgent"
                />
                <template v-if="store.selectedCount > 0">
                  <button
                    class="btn btn-primary btn-sm"
                    :disabled="store.isBulkExporting || store.isBulkDeleting"
                    @click="handleBulkExport"
                  >
                    {{ store.isBulkExporting
                      ? t('session.batch_exporting')
                      : t('session.batch_export_n', { n: store.selectedCount }) }}
                  </button>
                  <button
                    class="btn btn-sm"
                    :class="confirmBatch ? 'session-card__delete is-confirming' : 'btn-danger'"
                    :style="confirmBatch ? { width: 'auto' } : null"
                    :disabled="store.isBulkDeleting || store.isBulkExporting"
                    :title="confirmBatch ? t('session.batch_delete_confirm', { n: store.selectedCount }) : ''"
                    @click="handleBulkDelete"
                    @mouseleave="resetBatch()"
                  >
                    {{ store.isBulkDeleting
                      ? t('session.deleting')
                      : confirmBatch
                        ? t('session.confirm_delete')
                        : t('session.batch_delete_n', { n: store.selectedCount }) }}
                  </button>
                </template>
                <button
                  v-if="isSplit"
                  v-tooltip="paneCollapsed ? t('session.preview_show') : t('session.preview_hide')"
                  type="button"
                  class="btn btn-secondary btn-sm btn-icon"
                  :aria-label="paneCollapsed ? t('session.preview_show') : t('session.preview_hide')"
                  :aria-pressed="!paneCollapsed"
                  @click="togglePane"
                >
                  <PanelRightOpen v-if="paneCollapsed" :size="14" />
                  <PanelRightClose v-else :size="14" />
                </button>
              </template>
            </div>
          </div>
        </div>

        <template v-if="store.searchQuery">
          <div class="flex gap-3 items-center flex-wrap py-2 px-5 text-xs" style="color: var(--ink-2)">
            <select v-model="store.searchRole" :aria-label="t('session.search_scope')" @change="runSearch">
              <option value="">{{ t('session.search_all') }}</option>
              <option value="user">{{ t('session.search_user') }}</option>
              <option value="assistant">{{ t('session.search_ai') }}</option>
              <option value="title">{{ t('session.search_title') }}</option>
            </select>
            <select v-model.number="store.searchDays" :aria-label="t('session.search_time')" @change="runSearch">
              <option :value="0">{{ t('session.search_time') }}</option>
              <option v-for="d in [1, 7, 30]" :key="d" :value="d">{{ t('session.active_days', { n: d }) }}</option>
            </select>
            <label v-if="store.searchRole !== 'title'" class="flex gap-1 items-center">
              <input v-model="store.searchExtras" type="checkbox" @change="runSearch" />
              {{ t('session.search_extras') }}
            </label>
            <span v-if="store.directoryFilter" class="truncate max-w-60" :title="store.searchScope">{{ store.searchScope }}</span>
            <div v-else-if="pathSelectOptions.length > 2" class="ah-path-select">
              <AppSelect v-model="pathFilterModel" :options="pathSelectOptions" searchable
                :search-placeholder="t('session.path_filter_search')" :search-empty="t('session.path_filter_search_empty')"
                :search-clear-label="t('session.path_filter_search_clear')" />
            </div>
          </div>
          <div class="session-page__body session-page__body--single">
            <div class="ah-view-content space-y-3">
              <div v-if="store.searchError" role="alert" style="color: var(--danger)">
                {{ store.searchError }} <button class="btn btn-secondary" @click="runSearch">{{ t('action.refresh') }}</button>
              </div>
              <div v-if="store.searchFailed" class="text-xs">{{ t('session.search_failed_rows', { n: store.searchFailed }) }}</div>
              <div v-if="!store.searchError && !store.isSearching && !store.searchResults.length" class="py-12 text-center" style="color: var(--ink-3)">
                {{ t('session.no_search_results', { query: store.searchQuery }) }}
              </div>
              <article v-for="result in store.searchResults" :key="result.session_id"
                class="ah-session-card ah-search-result-card flex flex-col gap-2">
                <div class="flex items-center gap-2">
                  <button class="text-sm font-semibold truncate text-left flex-1" @click="handleOpenSearchResult(result, result.hits[0])"
                    v-html="highlightText(compactSessionPreview(result.session_title) || t('session.untitled'), store.searchQuery)"></button>
                  <span class="text-xs">{{ result.count ? t('session.search_match_count', { count: result.count }) : t('session.search_metadata') }}</span>
                  <button class="btn btn-secondary btn-sm" @click="handleOpenSearchResult(result, result.hits[0])">{{ t('session.view_messages') }}</button>
                  <button v-if="isPlatformResumable(result.platform_id)" class="btn btn-primary btn-sm"
                    @click="store.openResume({ id: result.session_id, title: result.session_title, project_path: result.project_path, platform_id: result.platform_id })">
                    {{ t('session.resume') }}
                  </button>
                </div>
                <div class="text-xs truncate" style="color: var(--ink-3)" v-html="highlightText(result.project_path || t('session.no_project'), store.searchQuery)"></div>
                <button v-for="hit in result.hits" :key="hit.ordinal"
                  class="ah-search-snippet rounded p-2.5 text-left flex flex-col gap-1 border hover:border-[color:var(--accent)]"
                  style="background: var(--sunken); border-color: var(--hairline)" @click="handleOpenSearchResult(result, hit)">
                  <span class="text-xs" style="color: var(--ink-3)">
                    {{ t(hit.role === 'user' ? 'session.role_user' : 'session.role_assistant') }}
                    {{ hit.field === 'content' ? '' : t(hit.field === 'thinking' ? 'session.thinking' : 'session.system_reminder') }}
                    {{ hit.timestamp ? formatSessionTime(hit.timestamp, locale) : '' }}
                  </span>
                  <span class="text-sm break-all" v-html="highlightText(hit.snippet, store.searchQuery)"></span>
                </button>
                <button v-if="result.count > result.hits.length" class="btn btn-secondary btn-sm self-start" :disabled="store.isSearching"
                  @click="store.doSearch(store.searchQuery, false, result)">
                  {{ t('session.search_more_hits', { n: result.count - result.hits.length }) }}
                </button>
              </article>
              <AppLoading v-if="store.isSearching" class="py-6">{{ t('session.loading_messages') }}</AppLoading>
              <button v-else-if="store.searchNext != null" class="btn btn-secondary" @click="store.doSearch(store.searchQuery, true)">{{ t('session.search_more') }}</button>
            </div>
          </div>
        </template>

        <!-- Standard session list view -->
        <template v-else>
          <div
            class="session-page__body"
            :class="{ 'session-page__body--split': isSplit && !paneCollapsed }"
          >
          <div ref="listBody" class="session-page__list">
          <div class="ah-view-content" :class="{
            'ah-view-content--fluid': !isSplit,
            'ah-view-content--roomy': isSplit && paneCollapsed,
          }">
          <!-- Monitor status / outdated hook notice (single compact banner when relevant) -->
          <div
            v-if="platformMonitorNotice"
            class="session-monitor-banner ah-notice"
            :class="platformMonitorNotice.kind === 'error' ? 'ah-notice--error' : 'ah-notice--warning'"
          >
            <span>{{ platformMonitorNotice.text }}</span>
            <button
              v-if="platformMonitorNotice.outdatedAgent"
              type="button"
              class="btn btn-secondary btn-sm"
              @click="monitorStore.openHookPreview(platformMonitorNotice.outdatedAgent, 'reset')"
            >
              {{ t(isPluginMonitorAgent(platformMonitorNotice.outdatedAgent) ? 'session_monitor.reset_plugin' : 'session_monitor.reset_hook') }}
            </button>
          </div>

          <!-- Pinned live & unread sessions from Monitor -->
          <section v-if="pinnedLiveItems.length > 0" class="session-live-strip">
            <div class="session-live-strip__head">
              <div class="session-live-strip__title">
                <span class="session-live-strip__dot" />
                <span>{{ t('session.live_section_title') }}</span>
                <span class="session-live-strip__count">{{ pinnedLiveItems.length }}</span>
              </div>
              <button
                v-if="hasPinnedUnread"
                type="button"
                class="btn btn-secondary btn-sm"
                @click="handleMarkPlatformAllRead"
              >
                <CheckCheck :size="13" />
                <span>{{ t('session_monitor.mark_all_read') }}</span>
              </button>
            </div>
            <div class="session-list-grid">
              <SessionCard
                v-for="item in pinnedLiveItems"
                :key="`live-${item.live.sessionId}`"
                :data-session-id="item.live.sessionId"
                :class="{ 'session-card--located': locatedSessionId === item.live.sessionId }"
                :badge="sessionBadge(item.mergedSession)"
                :badge-agent-id="sessionBadgeAgentId(item.mergedSession)"
                :badge-icon="sessionBadgeIcon(item.mergedSession)"
                :status="item.live.status"
                :unread="item.live.unread"
                :time="formatRelativeMonitorTime(item.live.updatedAt, relativeNow, t)"
                :time-tooltip="formatExactMonitorTime(item.live.updatedAt, locale)"
                :delete-note="t('session.live_dismiss_note')"
                :title="item.live.userPrompt || item.mergedSession.title || t('session.untitled')"
                :subtitle="item.live.cwd || item.mergedSession.project_path || t('session.no_project')"
                :active="isSplit && !paneCollapsed && !store.isStatsView && store.previewSession?.id === item.live.sessionId"
                :resumable="isPlatformResumable(item.mergedSession.platform_id || store.selectedPlatformId)"
                @open="handleOpenLiveItem(item)"
                @read="monitorStore.markSessionRead(item.live)"
                @resume="store.openResume(item.mergedSession)"
                @delete="monitorStore.deleteSession(item.live.sessionId, item.live.agent)"
              >
                <div class="session-row__line">
                  <p>{{ liveCardPreviewText(item.live) }}</p>
                </div>
              </SessionCard>
            </div>
          </section>

          <!-- Session Cards -->
          <div v-if="regularSessions.length === 0 && (!pinnedLiveItems.length || store.searchedDirs.length)" class="py-8 text-center" style="color: var(--ink-3)">
            <template v-if="store.searchScope !== 'all'">{{ t('session.path_filter_empty') }}</template>
            <template v-else-if="store.searchedDirs.length">
              <p>{{ t('session.claude_no_history') }}</p>
              <ul class="my-2 px-4 text-xs font-mono select-text break-all" style="color: var(--ink-2)">
                <li v-for="dir in store.searchedDirs" :key="dir">{{ dir }}</li>
              </ul>
              <p class="px-4 text-xs">{{ t('session.claude_history_hint') }}</p>
            </template>
            <template v-else>{{ t('session.no_sessions') }}</template>
          </div>

          <div v-if="regularSessions.length > 0" class="session-list-grid">
            <SessionCard
              v-for="session in regularSessions"
              :key="session.id"
              :data-session-id="session.id"
              :class="{ 'session-card--located': locatedSessionId === session.id }"
              :badge="sessionBadge(session)"
              :badge-agent-id="sessionBadgeAgentId(session)"
              :badge-icon="sessionBadgeIcon(session)"
              :updated-at="session.updated_at"
              :title="session.title || t('session.untitled')"
              :subtitle="session.project_path || t('session.no_project')"
              :selectable="true"
              :selected="!!store.selectedMap[session.id]"
              :active="isSplit && !paneCollapsed && !store.isStatsView && store.previewSession?.id === session.id"
              :resumable="isPlatformResumable(session.platform_id || store.selectedPlatformId)"
              @open="handleOpen(session)"
              @resume="store.openResume(session)"
              @delete="handleDelete(session)"
              @select="handleSelect(session.id, $event)"
            />
          </div>

          <!-- Infinite scroll sentinel & status -->
          <div ref="loadMoreSentinel" class="py-4 flex justify-center">
            <AppLoading v-if="store.loadingMore" class="py-2">{{ t('session.loading_more') }}</AppLoading>
            <span
              v-else-if="!store.hasMore && store.sessions.length > 20"
              class="text-xs"
              style="color: var(--ink-4)"
            >
              {{ t('session.no_more_sessions') }}
            </span>
          </div>
          </div>
          </div>

          <!-- Reading pane. The store keeps it filled (newest session, or the
               last one previewed on this platform), so the empty state below
               only appears when the platform/filter really has no session. -->
          <aside
            v-if="isSplit && !paneCollapsed && !store.isStatsView"
            class="session-preview"
          >
            <template v-if="store.previewSession">
              <!-- Reading column: past a certain width a full-bleed transcript
                   is as unreadable as a full-bleed list row, so the pane keeps
                   a measure and lets its background carry the rest. -->
              <div class="session-preview__inner">
              <header class="session-preview__head">
                <span class="session-preview__badge">
                  <SessionClientIcon
                    v-if="previewBadgeIcon === 'chatgpt'"
                    client-id="chatgpt"
                    :size="12"
                  />
                  <AgentIcon v-else-if="previewBadgeAgentId" :agent-id="previewBadgeAgentId" :size="12" />
                  {{ previewBadge }}
                </span>
                <h3
                  v-tooltip.clamp="previewTitle(store.previewSession)"
                  class="session-preview__title truncate"
                >
                  {{ previewTitle(store.previewSession) }}
                </h3>
                <div class="session-preview__actions">
                  <button
                    v-if="isPlatformResumable(store.previewSession?.platform_id || store.selectedPlatformId)"
                    class="btn btn-secondary btn-sm"
                    @click="store.openResume(store.previewSession)"
                  >
                    <Play :size="12" />
                    {{ t('session.resume') }}
                  </button>
                  <button
                    v-tooltip="t('session.preview_hide')"
                    type="button"
                    class="btn btn-secondary btn-sm btn-icon"
                    :aria-label="t('session.preview_hide')"
                    @click="togglePane"
                  >
                    <PanelRightClose :size="14" />
                  </button>
                </div>
              </header>

              <SessionMessagesPanel
                :active="true"
                :platform-id="store.previewSession.platform_id || store.selectedPlatformId"
                :session-id="store.previewSession.id"
                :monitor-session="store.previewSession.monitorSession"
                :project-path="store.previewSession.project_path"
                :model="store.previewSession.model"
                :tokens="store.previewSession.tokens_used"
                :started-at="store.previewSession.started_at"
                :target-timestamp="store.previewSession.target_timestamp"
                :target-content="store.previewSession.target_content"
                :search-query="store.previewSession.search_query"
              />
              </div>
            </template>

            <!-- No illustration on purpose: this pane is part of a list view,
                 and the list next to it already states the same thing. -->
            <div v-else class="session-preview__empty">
              <MessagesSquare :size="26" />
              <strong>{{ paneEmptyTitle }}</strong>
              <span v-if="paneEmptyHint">{{ paneEmptyHint }}</span>
            </div>
          </aside>
          </div>
        </template>

        <SessionMessagesModal
          :show="store.messagesModalOpen"
          :platform-id="store.activeSession?.platform_id || store.selectedPlatformId"
          :session-id="store.activeSession?.id"
          :monitor-session="store.activeSession?.monitorSession"
          :title="store.activeSession?.title"
          :project-path="store.activeSession?.project_path"
          :model="store.activeSession?.model"
          :tokens="store.activeSession?.tokens_used"
          :started-at="store.activeSession?.started_at"
          :known-stats="store.activeSession?.stats"
          :target-ordinal="store.activeSession?.target_ordinal"
          :target-field="store.activeSession?.target_field"
          :target-timestamp="store.activeSession?.target_timestamp"
          :target-content="store.activeSession?.target_content"
          :search-query="store.activeSession?.search_query"
          @close="store.messagesModalOpen = false"
        />

        <SessionResumeModal
          :show="store.resumeModalOpen"
          :platform-id="store.resumeTarget?.platform_id || store.selectedPlatformId"
          :session-id="store.resumeTarget?.id"
          :project-path="store.resumeTarget?.project_path"
          :title="store.resumeTarget?.title"
          @close="store.resumeModalOpen = false"
        />
      </template>

      <MonitorHookModal />
  </div>
</template>

<style scoped>
.session-page {
  height: 100%;
  display: flex;
  flex-direction: column;
  overflow: hidden;
  min-height: 0;
  /* List gutter + column widths, shared by the filter bar and the split body so
     the toolbar's left edge stays on the cards' left edge in both layouts.
     The split minimum (see SPLIT_MIN_WIDTH) is --session-list-min +
     --session-pane-min: 480 + 704 = 1184px of content. */
  --session-list-min: 30rem;
  --session-list-col: 34rem;
  --session-pane-min: 44rem;
  --session-list-pad: 24px;
}
.session-page--split {
  --session-list-pad: 20px;
}
/* The body never scrolls itself: the list (and, in split mode, the reading
   pane) own their scrollbars, so the two panes scroll independently. */
.session-page__body {
  flex: 1;
  min-height: 0;
  display: flex;
}
.session-page__list {
  flex: 1;
  min-width: 0;
  overflow-y: auto;
  padding: 14px var(--session-list-pad) 24px;
}
/* Split layout: the list starts at its comfortable minimum and grows to
   --session-list-col; the pane keeps at least --session-pane-min and takes the
   rest. Both sides are therefore always usable — the split is only allowed to
   happen once those two minimums fit side by side. */
.session-page__body--split {
  display: grid;
  grid-template-columns: minmax(var(--session-list-min), var(--session-list-col)) minmax(var(--session-pane-min), 1fr);
}
/* Search results keep the pre-split shape: one scrolling column. */
.session-page__body--single {
  display: block;
  overflow-y: auto;
  padding: 14px 24px 24px;
}
/* Session cards. One column while the pane is open (that column is only
   30–34rem wide anyway), a responsive grid whenever the list owns the window:
   one row stretched over 1000px+ wastes exactly the space it just reclaimed.
   auto-fill drops back to a single column as soon as a card would go under
   24rem, which also covers the narrow and search layouts. */
.session-list-grid {
  display: grid;
  grid-template-columns: repeat(auto-fill, minmax(min(24rem, 100%), 1fr));
  gap: 8px 12px;
}
/* The list branch's toolbar tracks the list column in every layout: it starts
   on the cards' left edge and uses the full row (the right-hand group — path
   filter, batch actions — needs the room). The search branch has its own bar
   and keeps the centred readable column. */
.ah-filter-bar--list {
  padding-left: var(--session-list-pad);
  padding-right: var(--session-list-pad);
}
.ah-filter-bar--list .ah-filter-bar__inner {
  max-width: none;
  margin-left: 0;
  margin-right: 0;
  flex-wrap: wrap;
  row-gap: 8px;
}
/* The right-hand group must also wrap. At 800px even a single
   selection can make the translated action labels wider than the list. */
.ah-filter-bar__inner > .flex-none {
  width: max-content;
  max-width: 100%;
  flex-wrap: wrap;
  margin-left: auto;
  justify-content: flex-end;
}
.ah-filter-bar__inner .ah-path-select {
  flex: none;
  width: clamp(8rem, 14vw, 14rem);
}
.ah-filter-bar__inner > .min-w-0 {
  flex-wrap: wrap;
}
.session-monitor-banner {
  display: flex;
  align-items: center;
  justify-content: space-between;
  flex-wrap: wrap;
  gap: 8px 12px;
  margin-bottom: 12px;
}
.session-live-strip {
  margin-bottom: 16px;
  padding-bottom: 14px;
  border-bottom: 1px solid var(--hairline);
}
.session-live-strip__head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 10px;
  margin-bottom: 8px;
}
.session-live-strip__title {
  display: inline-flex;
  align-items: center;
  gap: 7px;
  font-size: 12px;
  font-weight: 600;
  color: var(--ink-2);
}
.session-live-strip__dot {
  width: 7px;
  height: 7px;
  border-radius: 999px;
  background: var(--signal-green);
  box-shadow: 0 0 6px color-mix(in srgb, var(--signal-green) 60%, transparent);
}
.session-live-strip__count {
  padding: 0 6px;
  border-radius: var(--radius-pill);
  background: var(--accent-soft);
  color: var(--accent);
  font-size: 12px;
  font-weight: 600;
}
.session-row__line {
  min-width: 0;
  margin-top: 3px;
  font-size: 12.5px;
  line-height: 1.45;
}
.session-row__line > p {
  min-width: 0;
  overflow: hidden;
  color: var(--ink-2);
  text-overflow: ellipsis;
  white-space: nowrap;
}
:deep(.session-card--located) {
  outline: 2px solid var(--accent);
  outline-offset: -1px;
  box-shadow: 0 0 16px var(--accent-mid, rgba(29, 68, 54, 0.22)) !important;
  animation: session-locate-pulse 2.5s ease-out forwards;
}
@keyframes session-locate-pulse {
  70% {
    outline-color: var(--accent);
    box-shadow: 0 0 16px var(--accent-mid, rgba(29, 68, 54, 0.22));
  }
  100% {
    outline-color: transparent;
    box-shadow: none;
  }
}
/* No room for two panes: one column, and it fills the window (the list is the
   only thing on screen, so capping it would just move the emptiness inward). */
.ah-view-content--fluid {
  max-width: none;
}
/* Two panes but the reader collapsed the second one: keep a generous measure
   instead of stretching rows across an ultrawide display. */
.ah-view-content--roomy {
  max-width: 72rem;
}

/* ---- Reading pane -------------------------------------------------------- */
.session-preview {
  min-width: 0;
  display: flex;
  flex-direction: column;
  overflow: hidden;
  padding: 12px 18px 16px;
  border-left: 1px solid var(--hairline);
  background: var(--surface);
}
/* Readable measure, hugging the list column: past a certain width a full-bleed
   transcript is as unreadable as a full-bleed list row, so the pane keeps a
   measure and lets the leftover space fall at the window edge instead of
   splitting it into two voids around the text. */
.session-preview__inner {
  flex: 1;
  min-height: 0;
  display: flex;
  flex-direction: column;
  width: 100%;
  max-width: 60rem;
  margin-right: auto;
}
.session-preview__head {
  flex: none;
  display: flex;
  align-items: center;
  gap: 10px;
  padding: 0 2px 10px;
}
.session-preview__badge {
  flex: none;
  display: inline-flex;
  align-items: center;
  gap: 5px;
  font-size: 12px;
  font-weight: 600;
  color: var(--ink-3);
  white-space: nowrap;
}
.session-preview__title {
  flex: 1;
  min-width: 0;
  margin: 0;
  font-size: 14px;
  font-weight: 500;
  color: var(--ink);
}
.session-preview__actions {
  flex: none;
  display: flex;
  align-items: center;
  gap: 6px;
}
/* Same shape as the Monitor's empty state: icon + one line (+ one hint). */
.session-preview__empty {
  flex: 1;
  min-height: 0;
  display: flex;
  flex-direction: column;
  align-items: center;
  justify-content: center;
  gap: 8px;
  color: var(--ink-4);
  text-align: center;
}
.session-preview__empty strong { color: var(--ink-2); font-size: 14px; font-weight: 500; }
.session-preview__empty span { font-size: 12px; }

/* Batch-mode confirm chip reuses the card delete styling; it lives outside
   SessionCard so the classes are duplicated here. */
.session-card__delete {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  height: 28px;
  width: 28px;
  padding: 0;
  color: var(--ink-4);
  background: transparent;
  border: 1px solid transparent;
  border-radius: var(--radius-sm);
  cursor: pointer;
  white-space: nowrap;
}
.session-card__delete.is-confirming {
  width: auto;
  padding: 0 10px;
  color: var(--on-accent);
  background: var(--danger);
  border-color: var(--danger);
}

.ah-search-result-card {
  cursor: pointer;
  transition: border-color var(--dur-fast) var(--ease-soft), box-shadow var(--dur-fast) var(--ease-soft);
}
.ah-search-result-card:hover {
  border-color: var(--accent);
}
.ah-search-snippet {
  cursor: pointer;
  transition: border-color var(--dur-fast) var(--ease-soft), background-color var(--dur-fast) var(--ease-soft);
}
.ah-search-snippet:hover {
  border-color: var(--accent);
  background: var(--accent-soft);
}

/* Session search in action bar */
.ah-session-search {
  position: relative;
  display: flex;
  align-items: center;
  width: clamp(10rem, 20vw, 14rem);
  min-width: 0;
}

@media (max-width: 959px) {
  .session-page { --session-list-pad: 16px; }
  .ah-filter-bar--selecting .ah-filter-bar__inner {
    display: grid;
    grid-template-columns: repeat(4, auto);
    justify-content: stretch;
    gap: 8px;
  }
  .ah-filter-bar--selecting .ah-filter-bar__inner > .flex-none { display: contents; }
  .ah-filter-bar--selecting .ah-filter-bar__inner > .min-w-0 { grid-column: 1 / 3; }
  .ah-filter-bar--selecting .ah-session-search { grid-column: 3 / 5; width: 100%; }
  .ah-filter-bar--selecting .btn-sm { padding-inline: 8px; }
}

.ah-session-search-icon {
  position: absolute;
  left: 8px;
  color: var(--ink-4);
  pointer-events: none;
  transition: color var(--dur-fast) var(--ease-soft);
}

.ah-session-search:focus-within .ah-session-search-icon {
  color: var(--accent);
}

.ah-session-search-input {
  width: 100%;
  height: 28px;
  padding: 0 28px 0 26px;
  font-size: 12px;
  color: var(--ink);
  background: var(--surface);
  border: 1px solid var(--border);
  border-radius: var(--radius-sm);
  outline: none;
  transition: border-color var(--dur-fast) var(--ease-soft),
              box-shadow var(--dur-fast) var(--ease-soft);
}

.ah-session-search-input::placeholder {
  color: var(--ink-4);
  font-size: 12px;
}

.ah-session-search-input:focus {
  border-color: var(--accent);
  box-shadow: 0 0 0 3px var(--accent-soft);
}

.ah-session-search-clear {
  position: absolute;
  right: 3px;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  width: 24px;
  height: 24px;
  padding: 0;
  border: none;
  border-radius: var(--radius-sm);
  background: transparent;
  color: var(--ink-4);
  cursor: pointer;
  transition: color var(--dur-fast) var(--ease-soft), background var(--dur-fast) var(--ease-soft);
}

.ah-session-search-clear:hover {
  color: var(--ink);
  background: var(--hover);
}
</style>
