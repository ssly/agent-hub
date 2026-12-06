<script setup lang="ts">
import { computed, ref } from 'vue'
import { useI18n } from 'vue-i18n'
import { Activity, Blocks, ChartColumn, FolderOpen, Gauge, Globe2, MessagesSquare, Settings, Trash2, UserRound, X } from 'lucide-vue-next'
import { useAppStore } from '@/stores/app'
import { useSkillsStore } from '@/stores/skills'
import { usePluginsStore } from '@/stores/plugins'
import { LIVE_PLATFORM_ID, STATS_PLATFORM_ID, useSessionsStore } from '@/stores/sessions'
import {
  isMonitorSessionActiveOrUnread,
  platformToMonitorAgent,
  useSessionMonitorStore,
  type AgentSessionState,
  type MonitorAgent,
} from '@/stores/session-monitor'
import { useSwitchStore } from '@/stores/switch'
import { useToast } from '@/composables/useToast'
import { openUsageTray, pickPluginDirectory } from '@/lib/api'
import { compactSessionPreview } from '@/lib/session-display'
import AgentIcon from '@/components/agents/AgentIcon.vue'
import SettingsModal from '@/components/settings/SettingsModal.vue'

const { t } = useI18n()
const appStore = useAppStore()
const skillsStore = useSkillsStore()
const pluginsStore = usePluginsStore()
const sessionsStore = useSessionsStore()
const sessionMonitorStore = useSessionMonitorStore()
const switchStore = useSwitchStore()
const { showToast } = useToast()
const isPickingDirectory = ref(false)

const settingsModalOpen = ref(false)

function openSettings() {
  settingsModalOpen.value = true
}

async function handleSettingsChange() {
  await handleRefresh()
  if (appStore.currentTab === 'plugins') {
    await skillsStore.refreshPlatforms()
  } else if (appStore.currentTab === 'sessions') {
    await Promise.all([
      sessionsStore.refreshPlatforms(true),
      sessionMonitorStore.loadAvailability(true),
      sessionMonitorStore.refresh({ background: true }),
    ])
  } else if (appStore.currentTab === 'accounts') {
    if (switchStore.selectedAgent) await switchStore.loadSelectedAgent()
  }
}

const workspaceName = computed(() => {
  if (!pluginsStore.workspaceDirectory) return t('plugin.scope_select_dir')
  const parts = pluginsStore.workspaceDirectory.split(/[\\/]/).filter(Boolean)
  return parts[parts.length - 1] || pluginsStore.workspaceDirectory
})

async function handlePickDirectory() {
  if (isPickingDirectory.value) return
  isPickingDirectory.value = true
  try {
    const directory = await pickPluginDirectory()
    if (!directory) return
    await pluginsStore.setWorkspaceDirectory(directory)
    appStore.setView('plugins')
  } catch (error: any) {
    showToast(t('plugin.scope_pick_failed', { error: error?.message || String(error) }), 'error')
  } finally {
    isPickingDirectory.value = false
  }
}

async function handleUseGlobalDirectory() {
  await pluginsStore.setWorkspaceDirectory(null)
  appStore.setView('plugins')
}

const isPickingSessionDirectory = ref(false)

const sessionDirectoryName = computed(() => {
  if (!sessionsStore.directoryFilter) return t('session.scope_select_dir')
  const parts = sessionsStore.directoryFilter.split(/[\\/]/).filter(Boolean)
  return parts[parts.length - 1] || sessionsStore.directoryFilter
})

async function handlePickSessionDirectory() {
  if (isPickingSessionDirectory.value) return
  isPickingSessionDirectory.value = true
  try {
    const directory = await pickPluginDirectory()
    if (!directory) return
    await sessionsStore.setDirectoryFilter(directory)
  } catch (error: any) {
    showToast(t('session.scope_pick_failed', { error: error?.message || String(error) }), 'error')
  } finally {
    isPickingSessionDirectory.value = false
  }
}

async function handleClearSessionDirectory() {
  await sessionsStore.setDirectoryFilter(null)
}

const tabs = [
  { id: 'plugins' as const, labelKey: 'ui.plugins_tab', icon: Blocks },
  { id: 'sessions' as const, labelKey: 'ui.sessions_tab', icon: MessagesSquare },
  { id: 'accounts' as const, labelKey: 'ui.accounts_tab', icon: UserRound },
]

async function handleTabClick(tabId: typeof tabs[number]['id']) {
  appStore.switchTab(tabId)
  if (tabId === 'sessions') {
    sessionMonitorStore.initialize()
    sessionsStore.isLoading = true
    sessionsStore.refreshPlatforms().finally(() => {
      sessionsStore.isLoading = false
    })
  } else if (tabId === 'accounts') {
    const validAgents = ['codex', 'claude-code', 'kiro', 'deepseek']
    const stored = localStorage.getItem('ah-switch-agent')
    if (!switchStore.selectedAgent || !validAgents.includes(switchStore.selectedAgent)) {
      await switchStore.selectAgent((stored && validAgents.includes(stored)) ? stored : 'codex')
    } else {
      // Entering Accounts reloads profiles and, for Codex, performs a fresh
      // quota query through the same snapshot command as the tray popup.
      await switchStore.loadSelectedAgent()
    }
  }
}

async function handleRefresh() {
  if (appStore.currentTab === 'plugins') {
    await pluginsStore.refreshPlatforms()
  } else if (appStore.currentTab === 'sessions') {
    sessionsStore.isLoading = true
    try {
      await Promise.all([
        sessionsStore.refreshPlatforms(true),
        sessionMonitorStore.refresh({ background: true }),
      ])
    } finally {
      sessionsStore.isLoading = false
    }
  } else if (appStore.currentTab === 'accounts') {
    if (switchStore.selectedAgent) await switchStore.loadSelectedAgent()
  }
}

function getSidebarItems() {
  if (appStore.currentTab === 'sessions') {
    const liveItem = { id: LIVE_PLATFORM_ID, display_name: t('session.live_tab') }
    if (sessionsStore.platforms.length === 0) {
      return [liveItem]
    }
    const total = sessionsStore.platforms.reduce(
      (sum, platform) => sum + (Number(platform.session_count) || 0),
      0,
    )
    return [
      liveItem,
      { id: STATS_PLATFORM_ID, display_name: t('session.stats_all'), session_count: total },
      ...sessionsStore.platforms,
    ]
  }
  if (appStore.currentTab === 'accounts') return [
    { id: 'codex', display_name: 'Codex' },
    { id: 'claude-code', display_name: 'Claude Code' },
    { id: 'kiro', display_name: 'Kiro' },
    { id: 'deepseek', display_name: 'DeepSeek Harness' },
  ]
  return pluginsStore.platforms
}

function platformLabel(item: { id: string; display_name?: string }) {
  if (item.id === 'shared') return t('plugin.platform_shared')
  return item.display_name || item.id
}

function getSelectedId() {
  if (appStore.currentTab === 'sessions') return sessionsStore.selectedPlatformId
  if (appStore.currentTab === 'accounts') return switchStore.selectedAgent
  return pluginsStore.selectedPlatformId
}

function getSidebarLatestLiveSession(itemId: string): AgentSessionState | undefined {
  if (itemId === LIVE_PLATFORM_ID) {
    return sessionMonitorStore.allSessions.find(isMonitorSessionActiveOrUnread)
  }
  const agent = platformToMonitorAgent(itemId)
  if (!agent) return undefined
  return sessionMonitorStore.getPlatformLiveSessions(itemId)[0]
}

function getSidebarLiveStatus(itemId: string): 'running' | 'waiting' | 'unread' | null {
  if (itemId === LIVE_PLATFORM_ID) return sessionMonitorStore.overallLatestStatus
  const agent = platformToMonitorAgent(itemId)
  if (!agent) return null
  return sessionMonitorStore.getAgentActiveStatus(agent)
}

function getSidebarStatusTooltip(itemId: string): string {
  const session = getSidebarLatestLiveSession(itemId)
  if (!session) return ''
  const status = getSidebarLiveStatus(itemId)
  let statusText = ''
  if (status === 'running') {
    statusText = t('session_monitor.status_running')
  } else if (status === 'waiting') {
    statusText = t('session_monitor.status_waiting')
  } else if (status === 'unread') {
    const unread = itemId === LIVE_PLATFORM_ID
      ? sessionMonitorStore.liveSummary.unread
      : sessionMonitorStore.unreadForAgent(session.agent as MonitorAgent)
    statusText = unread > 1
      ? `${t('session_monitor.status_unread')} (${unread})`
      : t('session_monitor.status_unread')
  }
  const promptText = compactSessionPreview(session.userPrompt)
  const prompt = promptText ? ` · ${promptText}` : ''
  return `${statusText}${prompt}`
}

async function handleItemClick(id: string) {
  if (appStore.currentTab === 'sessions') await sessionsStore.selectPlatform(id)
  else if (appStore.currentTab === 'accounts') await switchStore.selectAgent(id)
  else {
    await pluginsStore.selectPlatform(id)
    appStore.setView('plugins')
  }
}

function isItemMuted(id: string) {
  if (appStore.currentTab === 'plugins' && pluginsStore.searchQuery) {
    if (pluginsStore.searchResults.length === 0) return false
    if (getSelectedId() === id) return false
    return (pluginsStore.platformMatchCounts[id] || 0) === 0
  }
  return false
}
</script>

<template>
  <aside :class="['ah-sidebar', appStore.sidebarCollapsed ? 'ah-sidebar--collapsed' : 'ah-sidebar--expanded']">
    <!-- Header (window drag region) -->
    <div class="ah-sidebar__header" data-tauri-drag-region="deep">
      <span v-show="!appStore.sidebarCollapsed" class="ah-sidebar__brand">
        {{ t('ui.title') }}
      </span>
      <div class="flex items-center gap-0.5 shrink-0 ml-auto">
        <button
          v-show="!appStore.sidebarCollapsed"
          v-tooltip="t('ui.refresh')"
          class="ah-sidebar__header-btn"
          @click="handleRefresh"
        >
          <svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><polyline points="23 4 23 10 17 10"/><path d="M20.49 15a9 9 0 1 1-2.12-9.36L23 10"/></svg>
        </button>
      </div>
    </div>

    <!-- Content (hidden when collapsed) -->
    <template v-if="!appStore.sidebarCollapsed">
      <!-- Vertical nav (language-agnostic widths, matches platform list) -->
      <nav class="ah-nav">
        <button
          v-for="tab in tabs"
          :key="tab.id"
          :class="['ah-nav-item', appStore.currentTab === tab.id ? 'is-active' : '']"
          @click="handleTabClick(tab.id)"
        >
          <component :is="tab.icon" :size="15" class="ah-nav-item__icon" />
          <span>{{ t(tab.labelKey) }}</span>
        </button>
      </nav>

      <!-- Scope picker (Plugins tab) -->
      <div v-if="appStore.currentTab === 'plugins'" class="ah-scope-picker">
        <div class="ah-scope-picker__control">
          <button
            type="button"
            class="ah-scope-picker__main"
            :disabled="isPickingDirectory"
            :title="pluginsStore.workspaceDirectory || t('plugin.scope_global_hint')"
            @click="handlePickDirectory"
          >
            <FolderOpen :size="13" class="ah-scope-picker__icon shrink-0" />
            <span class="ah-scope-picker__text">
              {{ workspaceName }}
            </span>
          </button>
          <button
            v-if="!pluginsStore.isGlobalScope"
            type="button"
            class="ah-scope-picker__reset"
            :title="t('plugin.scope_use_global')"
            :aria-label="t('plugin.scope_use_global')"
            @click="handleUseGlobalDirectory"
          >
            <X :size="12" />
          </button>
        </div>
      </div>

      <!-- Scope picker (Sessions tab) -->
      <div v-if="appStore.currentTab === 'sessions'" class="ah-scope-picker">
        <div class="ah-scope-picker__control">
          <button
            type="button"
            class="ah-scope-picker__main"
            :disabled="isPickingSessionDirectory"
            :title="sessionsStore.directoryFilter || t('session.scope_all_hint')"
            @click="handlePickSessionDirectory"
          >
            <FolderOpen :size="13" class="ah-scope-picker__icon shrink-0" />
            <span class="ah-scope-picker__text">
              {{ sessionDirectoryName }}
            </span>
          </button>
          <button
            v-if="sessionsStore.directoryFilter"
            type="button"
            class="ah-scope-picker__reset"
            :title="t('session.scope_clear')"
            :aria-label="t('session.scope_clear')"
            @click="handleClearSessionDirectory"
          >
            <X :size="12" />
          </button>
        </div>
      </div>

      <!-- Platform List -->
      <div class="ah-platform-list flex-1 overflow-y-auto space-y-0.5">
        <button
          v-for="item in getSidebarItems()"
          :key="item.id"
          :class="[
            'ah-platform-item',
            getSelectedId() === item.id ? 'is-active' : '',
            isItemMuted(item.id) ? 'is-search-muted' : ''
          ]"
          @click="handleItemClick(item.id)"
        >
          <div class="flex items-center justify-between w-full">
            <span class="ah-platform-item__label">
              <Activity
                v-if="item.id === LIVE_PLATFORM_ID"
                :size="15"
                class="ah-platform-item__icon"
              />
              <ChartColumn
                v-else-if="item.id === STATS_PLATFORM_ID"
                :size="15"
                class="ah-platform-item__icon"
              />
              <AgentIcon v-else :agent-id="item.id" class="ah-platform-item__icon" />
              <span class="ah-platform-item__name">{{ platformLabel(item) }}</span>
            </span>
            <div v-if="appStore.currentTab === 'sessions'" class="flex items-center gap-1.5 shrink-0">
              <span
                v-if="getSidebarLiveStatus(item.id)"
                class="ah-platform-item__status-dot"
                :class="`is-${getSidebarLiveStatus(item.id)}`"
                v-tooltip:right.clamp="getSidebarStatusTooltip(item.id)"
                :aria-label="getSidebarStatusTooltip(item.id)"
              />
              <span
                v-if="item.id === LIVE_PLATFORM_ID && sessionMonitorStore.liveSummary.unread > 0"
                class="ah-platform-item__count"
              >
                {{ sessionMonitorStore.liveSummary.unread }}
              </span>
              <span v-else-if="item.session_count != null" class="ah-platform-item__count">
                {{ item.session_count }}
              </span>
            </div>
            <span
              v-else-if="appStore.currentTab === 'plugins' && pluginsStore.searchQuery && (pluginsStore.platformMatchCounts[item.id] || 0) > 0"
              class="ah-platform-item__count ah-platform-item__count--search"
            >
              {{ pluginsStore.platformMatchCounts[item.id] }}
            </span>
          </div>
        </button>
        <p v-if="getSidebarItems().length === 0" class="text-sm p-3" style="color: var(--ink-3)">
          {{ t('ui.no_platforms') }}
        </p>
      </div>

      <!-- Version (+ footer shortcuts: settings, usage, trash, language, theme) -->
      <div
        class="sidebar-footer cursor-pointer select-none transition-colors hover:bg-[color:var(--sunken)]"
        style="border-top: 1px solid var(--hairline)"
        @click="appStore.openAbout"
        :title="appStore.isDownloading ? t('about.downloading_title', { percent: appStore.updateProgress }) : (appStore.availableUpdate ? `发现新版本 v${appStore.availableUpdate.version}，点击查看` : t('about.title'))"
      >
        <div class="sidebar-footer-actions">
          <button
            v-tooltip="t('ui.settings')"
            class="sidebar-footer-btn"
            @click.stop="openSettings"
          >
            <Settings :size="12" />
          </button>
          <button
            v-tooltip="t('tray.open_usage')"
            class="sidebar-footer-btn"
            @click.stop="openUsageTray"
          >
            <Gauge :size="12" />
          </button>
          <button
            v-tooltip="t('ui.switch_language')"
            class="sidebar-footer-btn sidebar-footer-btn--text"
            @click.stop="appStore.switchLocale()"
          >
            {{ appStore.locale === 'en' ? 'EN' : '中' }}
          </button>
          <button
            v-tooltip="t('ui.toggle_theme')"
            class="sidebar-footer-btn sidebar-footer-btn--text"
            @click.stop="appStore.toggleTheme()"
          >
            {{ appStore.isNight ? '☾' : '☀' }}
          </button>
        </div>
        <div class="sidebar-footer-right">
          <button
            v-tooltip="appStore.trashCount > 0 ? `${t('trash.title')} (${appStore.trashCount})` : t('trash.title')"
            class="sidebar-footer-btn relative"
            :class="{ 'sidebar-footer-btn--has-trash': appStore.trashCount > 0 }"
            @click.stop="appStore.openTrash()"
          >
            <Trash2 :size="12" />
            <span v-if="appStore.trashCount > 0" class="sidebar-footer-trash-badge">{{ appStore.trashCount }}</span>
          </button>
          <!-- Downloading: spinner + percent -->
          <span
            v-if="appStore.isDownloading"
            class="sidebar-footer-version inline-flex items-center gap-1.5"
            style="color: var(--accent)"
          >
            <svg class="about-spin" width="11" height="11" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="3" stroke-linecap="round"><path d="M21 12a9 9 0 1 1-6.219-8.56"/></svg>
            {{ appStore.updateProgress }}%
          </span>
          <span
            v-else
            class="sidebar-footer-version"
            :style="appStore.availableUpdate ? { color: 'var(--warning)' } : { color: 'var(--ink-4)' }"
          >
            v{{ appStore.appVersion }}
            <span v-if="appStore.availableUpdate" class="ml-1 text-[10px] font-semibold">{{ t('about.update_available_short') }}</span>
          </span>
        </div>
      </div>
    </template>

    <!-- Global Settings modal: Supported agents toggle & Usage auto-refresh interval -->
    <SettingsModal
      :show="settingsModalOpen"
      @close="settingsModalOpen = false"
      @change="handleSettingsChange"
    />
  </aside>
</template>

<style scoped>
.sidebar-footer {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
  padding: 8px 10px;
}
.sidebar-footer-actions {
  display: inline-flex;
  align-items: center;
  gap: 2px;
  flex: none;
}
.sidebar-footer-version {
  flex: none;
  margin-left: auto;
  font-size: 11px;
  line-height: 1;
  white-space: nowrap;
}
.sidebar-footer-btn {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  width: 20px;
  height: 20px;
  padding: 0;
  border: 0;
  border-radius: var(--radius-sm);
  color: var(--ink-3);
  background: transparent;
  cursor: pointer;
  transition: color .15s ease, background-color .15s ease;
}
.sidebar-footer-btn--text {
  width: auto;
  min-width: 20px;
  padding: 0 3px;
  font-size: 10px;
  font-weight: 600;
}
.sidebar-footer-btn:hover {
  color: var(--accent);
  background: var(--sunken);
}
.sidebar-footer-btn--has-trash {
  color: var(--danger);
}
.sidebar-footer-btn--has-trash:hover {
  color: var(--danger);
  background: var(--danger-soft);
}
.sidebar-footer-trash-badge {
  position: absolute;
  top: -4px;
  right: -4px;
  min-width: 12px;
  height: 12px;
  padding: 0 3px;
  border-radius: 999px;
  background: var(--accent);
  color: var(--on-accent);
  font-size: 8.5px;
  font-family: var(--font-mono);
  font-weight: 600;
  line-height: 12px;
  display: flex;
  align-items: center;
  justify-content: center;
}
.sidebar-footer-right {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  margin-left: auto;
  flex: none;
}

.ah-nav {
  padding: 6px 8px;
  border-bottom: 1px solid var(--hairline);
  display: flex;
  flex-direction: column;
  gap: 2px;
}
.ah-nav-item {
  display: flex;
  align-items: center;
  justify-content: flex-start;
  gap: 8px;
  padding: 6px 9px;
  height: 30px;
  border: 1px solid transparent;
  border-radius: var(--radius-sm);
  background: transparent;
  color: var(--ink);
  font-size: 13px;
  font-weight: 500;
  cursor: pointer;
  transition: background var(--dur-fast) var(--ease-soft), color var(--dur-fast) var(--ease-soft), border-color var(--dur-fast) var(--ease-soft), box-shadow var(--dur-fast) var(--ease-soft);
}
.ah-nav-item:hover { background: var(--hover); color: var(--ink); }
.ah-nav-item.is-active {
  background: var(--surface);
  border-color: var(--frost-border);
  color: var(--ink);
  font-weight: 600;
  box-shadow: 0 1px 4px rgba(59, 130, 246, 0.08);
}
.ah-nav-item__icon { flex-shrink: 0; color: var(--ink-2); transition: color var(--dur-fast) var(--ease-soft); }
.ah-nav-item:hover .ah-nav-item__icon { color: var(--ink); }
.ah-nav-item.is-active .ah-nav-item__icon { color: var(--accent); }
.ah-scope-picker {
  padding: 6px 10px;
  border-bottom: 1px solid var(--hairline);
}
.ah-scope-picker__control {
  display: flex;
  align-items: center;
  min-width: 0;
  height: 28px;
  border: 1px solid var(--hairline);
  border-radius: var(--radius-sm);
  background: var(--surface);
  overflow: hidden;
  transition: border-color var(--dur-fast) var(--ease-soft);
}
.ah-scope-picker__control:hover {
  border-color: var(--border-hover, var(--hairline));
}
.ah-scope-picker__main {
  min-width: 0;
  flex: 1;
  height: 100%;
  padding: 0 8px;
  display: flex;
  align-items: center;
  gap: 6px;
  color: var(--ink-2);
  font-size: 11.5px;
  font-weight: 500;
  text-align: left;
  background: transparent;
  border: none;
  cursor: pointer;
  transition: background var(--dur-fast) var(--ease-soft), color var(--dur-fast) var(--ease-soft);
}
.ah-scope-picker__main:hover {
  background: var(--hover);
  color: var(--ink);
}
.ah-scope-picker__main:disabled {
  cursor: wait;
  opacity: .6;
}
.ah-scope-picker__icon {
  color: var(--ink-3);
}
.ah-scope-picker__text {
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}
.ah-scope-picker__reset {
  width: 24px;
  flex: 0 0 24px;
  height: 100%;
  display: grid;
  place-items: center;
  border: none;
  border-left: 1px solid var(--hairline);
  background: transparent;
  color: var(--ink-4);
  cursor: pointer;
  transition: color var(--dur-fast) var(--ease-soft), background var(--dur-fast) var(--ease-soft);
}
.ah-scope-picker__reset:hover {
  color: var(--ink);
  background: var(--hover);
}
.about-spin {
  animation: about-spin 0.8s linear infinite;
}
@keyframes about-spin {
  to { transform: rotate(360deg); }
}

.ah-platform-item__status-dot {
  flex: 0 0 7px;
  width: 7px;
  height: 7px;
  border-radius: 999px;
  margin-right: 3px;
  transition: background-color var(--dur-fast) var(--ease-soft), box-shadow var(--dur-fast) var(--ease-soft);
}
.ah-platform-item__status-dot.is-running {
  background: var(--signal-green);
  box-shadow: 0 0 5px color-mix(in srgb, var(--signal-green) 55%, transparent);
}
.ah-platform-item__status-dot.is-waiting {
  background: var(--signal-yellow);
  box-shadow: 0 0 5px color-mix(in srgb, var(--signal-yellow) 55%, transparent);
}
.ah-platform-item__status-dot.is-unread {
  background: var(--signal-red);
  box-shadow: 0 0 5px color-mix(in srgb, var(--signal-red) 55%, transparent);
}
.ah-platform-item__status-dot.is-ended {
  background: var(--ink-4);
}
</style>
