<script setup lang="ts">
import { computed, onMounted, onUnmounted, ref, watch } from 'vue'
import { useI18n } from 'vue-i18n'
import { getCurrentWindow } from '@tauri-apps/api/window'
import { useAppStore } from '@/stores/app'
import { useSkillsStore } from '@/stores/skills'
import { usePluginsStore } from '@/stores/plugins'
import { useSessionsStore, LIVE_PLATFORM_ID, STATS_PLATFORM_ID } from '@/stores/sessions'
import { useSwitchStore } from '@/stores/switch'
import { platform } from '@/lib/utils'
import * as api from '@/lib/api'

import { useToast } from '@/composables/useToast'
import { useHoverResetBool } from '@/composables/useHoverReset'
import { Search, X } from 'lucide-vue-next'

const { t } = useI18n()
const appStore = useAppStore()
const skillsStore = useSkillsStore()
const pluginsStore = usePluginsStore()
const sessionsStore = useSessionsStore()
const switchStore = useSwitchStore()
const { showToast } = useToast()

// Windows drops its native frame at startup (see lib.rs), so the toolbar
// doubles as the title bar and hosts custom min/max/close controls. macOS
// keeps its native traffic lights via the overlay title bar instead.
const isWindows = platform === 'windows'
const appWindow = isWindows ? getCurrentWindow() : null
const isMaximized = ref(false)
let unlistenResize: (() => void) | undefined

onMounted(async () => {
  if (!appWindow) return
  isMaximized.value = await appWindow.isMaximized()
  unlistenResize = await appWindow.onResized(async () => {
    isMaximized.value = await appWindow.isMaximized()
  })
})
onUnmounted(() => unlistenResize?.())

const minimizeWindow = () => { appWindow?.minimize().catch(() => {}) }
const toggleMaximizeWindow = () => { appWindow?.toggleMaximize().catch(() => {}) }
const closeWindow = () => { appWindow?.close().catch(() => {}) }

const breadcrumb = computed(() => {
  if (appStore.currentTab === 'sessions') {
    if (sessionsStore.selectedPlatformId === LIVE_PLATFORM_ID) return t('session.live_title')
    if (sessionsStore.selectedPlatformId === STATS_PLATFORM_ID) return t('session.stats_title')
    const p = sessionsStore.platforms.find(p => p.id === sessionsStore.selectedPlatformId)
    return p?.display_name || t('session.title')
  }
  if (appStore.currentTab === 'accounts') {
    const names: Record<string, string> = {
      codex: 'Codex',
      'claude-code': 'Claude Code',
      'grok-build': 'Grok Build TUI',
      'kimi-code': 'Kimi Code',
      deepseek: 'DeepSeek Harness',
    }
    if (!switchStore.selectedAgent) return t('switch.title')
    const readOnly = ['codex', 'grok-build', 'kimi-code', 'deepseek'].includes(switchStore.selectedAgent)
    const title = readOnly ? t('switch.current_account_title') : t('switch.title')
    return `${title} — ${names[switchStore.selectedAgent] || ''}`
  }
  if (appStore.currentView === 'plugins') {
    return t('plugin.title')
  }
  if (skillsStore.selectedSkillName) {
    // Display-only join: match the native separator of the folder path so
    // Windows never shows a mixed `D:\Coding\skills/my-skill` title.
    if (skillsStore.selectedFolder) {
      const sep = skillsStore.selectedFolder.includes('\\') ? '\\' : '/'
      return `${skillsStore.selectedFolder}${sep}${skillsStore.selectedSkillName}`
    }
    return skillsStore.selectedSkillName
  }
  return ''
})

const showBack = computed(() => appStore.currentTab === 'plugins' && appStore.currentView === 'detail')
const showOpenFolder = computed(() =>
  appStore.currentTab === 'plugins'
  && appStore.currentView === 'detail'
  && !!skillsStore.selectedSkillName
)
const showSync = computed(() => pluginsStore.isGlobalScope
  && appStore.currentTab === 'plugins'
  && appStore.currentView === 'detail')
const showDelete = showSync

const openingFolder = ref(false)

async function handleOpenFolderClick() {
  if (!skillsStore.selectedPlatformId || !skillsStore.selectedSkillName || openingFolder.value) return
  openingFolder.value = true
  try {
    await api.openSkillFolder(
      skillsStore.selectedPlatformId,
      skillsStore.selectedSkillName,
      skillsStore.selectedFolder,
      skillsStore.workspaceDirectory,
      skillsStore.selectedEntry,
    )
  } catch (e: any) {
    showToast(t('skill.open_folder_failed'), 'error')
  } finally {
    openingFolder.value = false
  }
}

const { armed: confirmingDelete, arm: armConfirmDelete, reset: resetConfirmDelete } = useHoverResetBool()

async function handleDeleteClick() {
  if (!skillsStore.selectedSkillName) return
  if (!confirmingDelete.value) {
    armConfirmDelete()
    return
  }
  resetConfirmDelete()
  try {
    await skillsStore.performDeleteSkill(skillsStore.selectedSkillName, skillsStore.selectedFolder, skillsStore.selectedEntry)
    void pluginsStore.invalidateSearch()
    showToast(t('skill.deleted'), 'success')
    appStore.refreshTrashCount()
    appStore.setView('plugins')
  } catch (e: any) {
    showToast(t('skill.delete_failed', { error: e?.message || e?.SyncError || String(e) }), 'error')
  }
}

function handleBack() {
  skillsStore.backToList()
  appStore.setView('plugins')
}

async function handleSyncClick() {
  if (!skillsStore.selectedSkillName) return
  try {
    await skillsStore.openSingleSync({
      entry: skillsStore.selectedEntry,
      flat: skillsStore.skills.find(s => s.entry === skillsStore.selectedEntry && s.folder === skillsStore.selectedFolder)?.flat,
      name: skillsStore.selectedSkillName,
      folder: skillsStore.selectedFolder || '',
    })
    if (skillsStore.syncTargets.length === 0) {
      showToast(t('error.no_target'), 'warning')
    }
  } catch (e: any) {
    showToast(String(e), 'error')
  }
}

let searchDebounce: ReturnType<typeof setTimeout>
function handleSearch(e: Event) {
  const query = (e.target as HTMLInputElement).value
  clearTimeout(searchDebounce)
  if ((e as InputEvent).isComposing) return
  if (!query.trim()) return pluginsStore.clearSearch()
  searchDebounce = setTimeout(() => {
    pluginsStore.doSearch(query)
    appStore.setView('plugins')
  }, 250)
}

watch([() => appStore.currentTab, () => appStore.currentView, () => pluginsStore.workspaceDirectory], () => clearTimeout(searchDebounce))
onUnmounted(() => clearTimeout(searchDebounce))
function handleClearSearch() {
  clearTimeout(searchDebounce)
  pluginsStore.clearSearch()
}

const totalPluginMatches = computed(() => {
  if (!pluginsStore.searchQuery) return 0
  return pluginsStore.searchResults.length
})
</script>

<template>
  <div class="ah-toolbar" data-tauri-drag-region="deep">
    <button v-if="showBack" class="ah-toolbar__back" @click="handleBack">
      <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><polyline points="15 18 9 12 15 6"/></svg>
      {{ t('action.back') }}
    </button>

    <span class="ah-toolbar__breadcrumb">{{ breadcrumb }}</span>

    <!-- Search (plugins tab, list view only) -->
    <div
      v-if="appStore.currentTab === 'plugins' && appStore.currentView === 'plugins'"
      class="ah-toolbar-search ml-1"
      :class="{ 'is-active': Boolean(pluginsStore.searchQuery) }"
      data-tauri-drag-region="none"
    >
      <Search :size="12" class="ah-toolbar-search__icon" />
      <input
        type="text"
        :value="pluginsStore.searchQuery"
        :placeholder="t('ui.search_placeholder')"
        class="ah-toolbar-search__input"
        @input="handleSearch" @compositionend="handleSearch"
        @keydown.esc="handleClearSearch"
      />
      <span
        v-if="pluginsStore.searchQuery"
        class="ah-toolbar-search__badge"
        :class="{ 'ah-toolbar-search__badge--zero': totalPluginMatches === 0 }"
        v-tooltip="totalPluginMatches > 0 ? t('plugin.search_matches_count', { count: totalPluginMatches }) : t('plugin.search_no_matches_total')"
      >
        {{ totalPluginMatches }}
      </span>
      <button
        v-if="pluginsStore.searchQuery"
        type="button"
        class="ah-toolbar-search__clear"
        :title="t('plugin.search_clear')"
        @click="handleClearSearch"
      >
        <X :size="11" />
      </button>
    </div>

    <div class="flex-1" />

    <button
      v-if="showOpenFolder"
      class="btn btn-secondary btn-sm"
      :disabled="openingFolder"
      @click="handleOpenFolderClick"
    >
      {{ t('skill.open_folder') }}
    </button>

    <button v-if="showSync" class="btn btn-secondary btn-sm" @click="handleSyncClick">
      {{ t('action.sync') }}
    </button>

    <button
      v-if="showDelete"
      :class="['btn btn-sm', confirmingDelete ? 'btn-danger' : 'btn-secondary']"
      @click="handleDeleteClick"
      @mouseleave="resetConfirmDelete"
    >
      {{ confirmingDelete ? t('skill.confirm_delete') : t('skill.delete') }}
    </button>

    <!-- Custom window controls (Windows only; frame is removed at startup) -->
    <div v-if="isWindows" class="ah-win-controls">
      <button class="ah-win-controls__btn" aria-label="Minimize" @click="minimizeWindow">
        <svg width="12" height="12" viewBox="0 0 12 12" fill="none" stroke="currentColor" stroke-width="1"><line x1="1.5" y1="6" x2="10.5" y2="6"/></svg>
      </button>
      <button
        class="ah-win-controls__btn"
        :aria-label="isMaximized ? 'Restore' : 'Maximize'"
        @click="toggleMaximizeWindow"
      >
        <svg v-if="isMaximized" width="12" height="12" viewBox="0 0 12 12" fill="none" stroke="currentColor" stroke-width="1">
          <rect x="3.5" y="1.5" width="7" height="7"/>
          <path d="M8.5 8.5v2h-7v-7h2" fill="none"/>
        </svg>
        <svg v-else width="12" height="12" viewBox="0 0 12 12" fill="none" stroke="currentColor" stroke-width="1">
          <rect x="1.5" y="1.5" width="9" height="9"/>
        </svg>
      </button>
      <button class="ah-win-controls__btn ah-win-controls__btn--close" aria-label="Close" @click="closeWindow">
        <svg width="12" height="12" viewBox="0 0 12 12" fill="none" stroke="currentColor" stroke-width="1">
          <line x1="1.5" y1="1.5" x2="10.5" y2="10.5"/>
          <line x1="10.5" y1="1.5" x2="1.5" y2="10.5"/>
        </svg>
      </button>
    </div>
  </div>
</template>

<style scoped>
.ah-toolbar-search {
  position: relative;
  display: flex;
  align-items: center;
  width: 14rem;
  height: 28px;
  background: color-mix(in srgb, var(--surface) 88%, var(--sunken));
  border: 1px solid var(--hairline);
  border-radius: var(--radius-pill);
  padding: 0 8px 0 10px;
  gap: 6px;
  transition: all var(--dur-fast) var(--ease-soft);
}
.ah-toolbar-search:hover {
  border-color: var(--border);
}
.ah-toolbar-search:focus-within,
.ah-toolbar-search.is-active {
  width: 17rem;
  background: var(--surface);
  border-color: var(--frost-border);
  box-shadow: 0 0 0 3px var(--accent-soft), 0 2px 10px var(--frost-glow);
}
.ah-toolbar-search__icon {
  flex-shrink: 0;
  color: var(--ink-3);
  pointer-events: none;
  transition: color var(--dur-fast) var(--ease-soft);
}
.ah-toolbar-search:focus-within .ah-toolbar-search__icon,
.ah-toolbar-search.is-active .ah-toolbar-search__icon {
  color: var(--accent);
}
.ah-toolbar-search__badge {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  font-size: 10.5px;
  font-weight: 600;
  font-family: var(--font-mono);
  padding: 0 5px;
  height: 16px;
  border-radius: 999px;
  background: var(--accent-soft);
  color: var(--accent);
  flex-shrink: 0;
  line-height: 1;
}
.ah-toolbar-search__badge--zero {
  background: var(--sunken);
  color: var(--ink-3);
  border: 1px solid var(--hairline);
}
.ah-toolbar-search__input {
  flex: 1;
  min-width: 0;
  height: 100%;
  padding: 0;
  border: none;
  background: transparent;
  color: var(--ink);
  font-size: 12px;
  outline: none;
}
.ah-toolbar-search__input::placeholder {
  color: var(--ink-3);
}
.ah-toolbar-search__clear {
  display: flex;
  align-items: center;
  justify-content: center;
  width: 16px;
  height: 16px;
  padding: 0;
  border: none;
  border-radius: 50%;
  background: transparent;
  color: var(--ink-3);
  cursor: pointer;
  transition: all var(--dur-fast) var(--ease-soft);
}
.ah-toolbar-search__clear:hover {
  background: var(--hover);
  color: var(--ink);
}

/* Windows-style caption buttons, flush with the toolbar's top-right corner. */
.ah-win-controls {
  display: flex;
  align-items: stretch;
  align-self: stretch;
  margin: 0 -16px 0 8px;
}
.ah-win-controls__btn {
  width: 48px;
  display: grid;
  place-items: center;
  border: none;
  background: transparent;
  color: var(--ink-2);
  cursor: pointer;
  transition: background var(--dur-fast) var(--ease-soft), color var(--dur-fast) var(--ease-soft);
}
.ah-win-controls__btn:hover { background: var(--hover); color: var(--ink); }
.ah-win-controls__btn--close:hover { background: #e81123; color: #fff; }
</style>
