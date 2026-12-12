<script setup lang="ts">
import { onMounted, onBeforeUnmount, watch, computed, ref, defineAsyncComponent } from 'vue'
import { useI18n } from 'vue-i18n'
import { invoke, Channel } from '@tauri-apps/api/core'
import { getCurrentWindow } from '@tauri-apps/api/window'
import { listen, type UnlistenFn } from '@tauri-apps/api/event'
import { useAppStore } from '@/stores/app'
import * as api from '@/lib/api'
import { usePluginsStore } from '@/stores/plugins'
import { useSkillsStore } from '@/stores/skills'
import { useSessionsStore } from '@/stores/sessions'
import { MONITOR_AGENT_PLATFORM, useSessionMonitorStore, type MonitorAgent } from '@/stores/session-monitor'
import { takePendingLocateSession, type LocateSessionPayload } from '@/lib/api'
import { useToast } from '@/composables/useToast'
import { useHoverResetId, useHoverResetBool } from '@/composables/useHoverReset'
import { formatInt, formatSessionTime } from '@/lib/utils'
import { Check, Link2 } from 'lucide-vue-next'
import AppSidebar from '@/components/layout/AppSidebar.vue'
import AppToolbar from '@/components/layout/AppToolbar.vue'
import AppToast from '@/components/layout/AppToast.vue'
import FrostBackdrop from '@/components/layout/FrostBackdrop.vue'
import SkillDetailView from '@/components/skills/SkillDetailView.vue'
import PluginView from '@/components/plugins/PluginView.vue'
import AppModal from '@/components/ui/AppModal.vue'
import AppSelect from '@/components/ui/AppSelect.vue'
import AppLoading from '@/components/ui/AppLoading.vue'
import AgentIcon from '@/components/agents/AgentIcon.vue'
import aboutHeroUrl from '@/assets/about-hero.png'

const SessionListView = defineAsyncComponent(() => import('@/components/sessions/SessionListView.vue'))
const SwitchView = defineAsyncComponent(() => import('@/components/switch/SwitchView.vue'))

// Detect Tauri context for plugin usage (updater works only in desktop build)
const isTauri = typeof window !== 'undefined' && !!(window as any).__TAURI_INTERNALS__

const appStore = useAppStore()
const skillsStore = useSkillsStore()
const pluginsStore = usePluginsStore()
const sessionsStore = useSessionsStore()
const sessionMonitorStore = useSessionMonitorStore()
const { showToast } = useToast()
const { t, locale } = useI18n()

const currentSourceSkill = computed(() => skillsStore.skillsToSync.length === 1
  ? skillsStore.skills.find(s => s.name === skillsStore.skillsToSync[0].name && s.entry === skillsStore.skillsToSync[0].entry && s.folder === skillsStore.skillsToSync[0].folder)
  : null)
const includesFlat = computed(() => skillsStore.skillsToSync.some(s => s.flat))

function toggleTargetPlatform(id: string) {
  const idx = skillsStore.syncTargetPlatformIds.indexOf(id)
  if (idx >= 0) {
    skillsStore.syncTargetPlatformIds.splice(idx, 1)
  } else {
    skillsStore.syncTargetPlatformIds.push(id)
  }
}

function handleSelectAllTargets() {
  skillsStore.syncTargetPlatformIds = skillsStore.syncTargets.map(t => t.id)
}

function handleClearAllTargets() {
  skillsStore.syncTargetPlatformIds = []
}

const syncConfirmButtonText = computed(() => {
  const tCount = skillsStore.syncTargetPlatformIds.length
  if (tCount <= 1) {
    return t('action.confirm')
  }
  return t('sync.confirm_btn_targets', { targets: tCount })
})

const isSyncing = ref(false)
const syncConflictOpen = ref(false)
type CopyJob = {
  source: string
  skillName: string
  folder: string
  entry?: string
  mode: 'copy' | 'symlink'
  targetPlatformId: string
  targetPlatformName: string
  overwrite?: boolean
}
const pendingConflicts = ref<CopyJob[]>([])
let copyErrors: string[] = []
let copied = 0

async function runCopies(jobs: CopyJob[], overwrite: boolean) {
  isSyncing.value = true
  try {
    for (const job of jobs) {
      const { source, targetPlatformId, skillName, folder, mode, entry } = job
      try {
        await api.syncSkill(source, targetPlatformId, skillName, folder, overwrite, mode, entry)
        copied++
      } catch (e: any) {
        const msg = e?.SyncError || e?.message || String(e)
        if (!overwrite && msg.startsWith('target_exists')) pendingConflicts.value.push({ ...job, overwrite: true })
        else copyErrors.push(skillName + ' → ' + job.targetPlatformName + ' · ' + msg)
      }
    }
  } finally {
    isSyncing.value = false
  }
}

async function handleDoSync() {
  const source = skillsStore.selectedPlatformId
  if (isSyncing.value || !source || skillsStore.workspaceDirectory) return
  copied = 0
  copyErrors = []
  pendingConflicts.value = []
  const jobs = skillsStore.skillsToSync.flatMap(s => skillsStore.syncTargetPlatformIds.map(id => ({
    source, skillName: s.name, folder: s.folder, entry: s.entry,
    mode: skillsStore.syncMode, targetPlatformId: id,
    targetPlatformName: skillsStore.syncTargets.find(t => t.id === id)?.display_name || id,
  })))
  const destinations = jobs.map(job => JSON.stringify([job.targetPlatformId, job.folder, job.skillName]))
  if (new Set(destinations).size !== jobs.length) {
    showToast(t('sync.duplicate_destinations'), 'error')
    return
  }
  await runCopies(jobs, false)
  skillsStore.syncPlatformModalOpen = false
  if (pendingConflicts.value.length) syncConflictOpen.value = true
  else await finishCopies()
}

async function handleSyncConflictOverwrite() {
  if (isSyncing.value) return
  await runCopies(pendingConflicts.value.filter(job => job.overwrite), true)
  await finishCopies()
}

async function handleSyncConflictSkip() {
  if (!isSyncing.value) await finishCopies()
}

async function finishCopies() {
  syncConflictOpen.value = false
  pendingConflicts.value = []
  if (copyErrors.length) showToast(t('sync.failed', { error: copyErrors.join(' / ') }), 'error', 8000)
  else if (copied) showToast(t('sync.done'), 'success')
  await pluginsStore.refreshPlatforms()
}

// Trash deletion uses a two-step confirm: first click arms the danger chip,
// a second click deletes. The chip disarms the instant the pointer leaves the
// button (no timer), so users cancel by simply moving away. Tauri's webview
// has no native confirm() dialog, so we can't rely on window.confirm.
const { armedId: armedDeleteId, arm: armDelete, reset: resetDelete } = useHoverResetId()
const { armed: armedEmpty, arm: armEmpty, reset: resetEmpty } = useHoverResetBool()

function onTrashModalClose() {
  resetDelete()
  resetEmpty()
  appStore.trashModalOpen = false
}

async function handleRestoreTrash(id: string) {
  resetDelete()
  resetEmpty()
  try {
    await appStore.restoreTrash(id)
    showToast(t('trash.restored'), 'success')
  } catch (e: any) {
    const msg = e?.SyncError || e?.message || String(e)
    // Stable backend marker: the original location has a same-named skill
    // again (re-created after the delete). Ask overwrite vs. leave as-is.
    if (msg === 'restore_conflict') {
      restoreName.value = ''
      restoreConflictId.value = id
      return
    }
    showToast(t('trash.restore_failed', { error: msg }), 'error')
  }
}

// Restore-conflict confirm: original path re-occupied by a same-named skill.
const restoreConflictId = ref<string | null>(null)
const restoreConflictName = computed(
  () => appStore.trashItems.find((item: any) => item.id === restoreConflictId.value)?.name ?? '',
)

const restoreName = ref('')
const canRename = computed(() => appStore.trashItems.some((item: any) => item.id === restoreConflictId.value && item.item_type === 'mcp'))

async function handleRestoreConflictOverwrite(rename = false) {
  if (!restoreConflictId.value) return
  const id = restoreConflictId.value
  const name = rename ? restoreName.value.trim() : undefined
  if (rename && !name) return
  try {
    await appStore.restoreTrash(id, !rename, name)
    restoreConflictId.value = null
    showToast(t('trash.restored'), 'success')
  } catch (e: any) {
    if (e?.SyncError === 'restore_conflict') return showToast(t('mcp.server_exists'), 'error')
    showToast(t('trash.restore_failed', { error: e?.SyncError || e?.message || String(e) }), 'error')
  }
}

async function handleDeleteTrashForever(id: string) {
  if (armedDeleteId.value !== id) {
    armDelete(id)
    return
  }
  resetDelete()
  try {
    await appStore.deleteTrashForever(id)
    showToast(t('trash.deleted'), 'success')
  } catch (e: any) {
    showToast(t('trash.delete_failed', { error: e?.SyncError || e?.message || e }), 'error')
  }
}

async function handleEmptyTrash() {
  if (!armedEmpty.value) {
    armEmpty()
    return
  }
  resetEmpty()
  try {
    await appStore.emptyTrash()
    showToast(t('trash.emptied'), 'success')
  } catch (e: any) {
    showToast(t('trash.empty_failed', { error: e?.SyncError || e?.message || e }), 'error')
  }
}

// ----- About / Version modal + updater -----
// Updater state lives in the store so the sidebar can surface download
// progress after the About modal is closed mid-download.
const aboutUpdateStatus = computed(() => appStore.updateStatus)
const aboutUpdateInfo = computed(() => appStore.updateInfo)
const aboutProgress = computed(() => appStore.updateProgress)
const aboutDownloaded = computed(() => appStore.updateDownloaded)
const aboutTotal = computed(() => appStore.updateTotal)
const aboutError = computed(() => appStore.updateError)
const aboutDownloadSource = computed(() => appStore.updateDownloadSource)
const UPDATE_TIMEOUT_MINUTES = 5

const aboutProgressText = computed(() => {
  const downloaded = formatBytes(aboutDownloaded.value)
  if (aboutTotal.value > 0) {
    return t('about.progress_detail', {
      percent: aboutProgress.value,
      downloaded,
      total: formatBytes(aboutTotal.value),
    })
  }
  return t('about.progress_unknown', { downloaded })
})

function resetAboutState() {
  appStore.resetUpdateState()
}

function formatBytes(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes <= 0) return '0 B'
  const units = ['B', 'KB', 'MB', 'GB']
  const index = Math.min(Math.floor(Math.log(bytes) / Math.log(1024)), units.length - 1)
  const value = bytes / (1024 ** index)
  return `${value >= 100 || index === 0 ? value.toFixed(0) : value.toFixed(1)} ${units[index]}`
}

async function openExternal(url: string) {
  try {
    if (isTauri) {
      const { open } = await import('@tauri-apps/plugin-shell')
      await open(url)
      return
    }
  } catch (e) {
    console.warn('[about] shell open failed, using fallback', e)
  }
  window.open(url, '_blank', 'noopener,noreferrer')
}

async function handleCheckUpdates() {
  if (!isTauri) {
    showToast('Updater is only available in the desktop app.', 'error')
    return
  }
  appStore.updateStatus = 'checking'
  appStore.updateError = ''
  appStore.updateInfo = null
  appStore.updateProgress = 0

  try {
    const update = await invoke<any>('plugin:updater|check')
    if (update) {
      const meta = { version: update.version, body: update.body, date: update.date }
      appStore.updateInfo = meta
      appStore.updateStatus = 'available'
      appStore.availableUpdate = meta
    } else {
      appStore.updateStatus = 'uptodate'
    }
  } catch (e: any) {
    appStore.updateError = e?.message || String(e)
    appStore.updateStatus = 'error'
    showToast(t('about.check_failed') + (appStore.updateError ? `: ${appStore.updateError}` : ''), 'error')
  }
}

async function checkForUpdatesSilently() {
  if (!isTauri) return
  try {
    const update = await invoke<any>('plugin:updater|check')
    if (update) {
      const meta = { version: update.version, body: update.body, date: update.date }
      appStore.availableUpdate = meta
      appStore.updateInfo = meta
      appStore.updateStatus = 'available'
      // Non-intrusive notification. User can click the version in the sidebar.
      showToast(t('about.new_version_toast', { version: update.version }), 'info')
    }
  } catch (e) {
    // Silent fail is intentional (dev mode, offline, rate limit, etc.)
    // Do not show error toasts for background check.
  }
}

async function handleInstallUpdate(useMirror = false, clearCache = false) {
  if (!aboutUpdateInfo.value || !isTauri) return

  appStore.updateStatus = 'installing'
  appStore.updateDownloadSource = useMirror ? 'mirror' : 'direct'
  appStore.updateProgress = 0
  appStore.updateDownloaded = 0
  appStore.updateTotal = 0
  appStore.updateError = ''

  try {
    // Re-check to get a fresh rid (the stored pendingUpdateRaw may be stale,
    // and the rid is a resource table handle that doesn't persist reliably).
    const update = await invoke<any>('plugin:updater|check')
    if (!update) {
      throw new Error('Update no longer available')
    }
    const rid = update.rid
    if (!rid) {
      throw new Error('Missing update resource id')
    }

    const channel = new Channel<any>()
    // Progress must be monotonic: mirrors sometimes flip Content-Length between
    // remaining-bytes and full size, which would otherwise make the bar jump
    // backwards (e.g. 80% → 70%).
    const applyDownloadProgress = (downloadedRaw: number, totalRaw?: number) => {
      const downloaded = Math.max(0, Number(downloadedRaw) || 0)
      const totalHint = Math.max(0, Number(totalRaw) || 0)
      if (totalHint > 0) {
        // Prefer a larger total once known; never shrink (avoids percent drops).
        if (appStore.updateTotal <= 0 || totalHint >= appStore.updateTotal) {
          appStore.updateTotal = totalHint
        }
      }
      if (downloaded > appStore.updateDownloaded) {
        appStore.updateDownloaded = downloaded
      }
      const total = appStore.updateTotal
      if (total > 0) {
        const next = Math.min(100, Math.round((appStore.updateDownloaded / total) * 100))
        if (next > appStore.updateProgress) {
          appStore.updateProgress = next
        }
      }
    }
    channel.onmessage = (event: any) => {
      const eventName = String(event?.event || '').toLowerCase()
      if (eventName === 'started') {
        // Prefer full-file total; contentLength alone may be remaining bytes on 206.
        const total = event.data?.total || 0
        const resumed = event.data?.resumedFrom || 0
        applyDownloadProgress(resumed, total)
      } else if (eventName === 'progress') {
        applyDownloadProgress(event.data?.downloaded || 0, event.data?.total || 0)
      } else if (eventName === 'finished') {
        const total = event.data?.total || appStore.updateTotal
        const downloaded = event.data?.downloaded || total
        if (total > 0) appStore.updateTotal = total
        appStore.updateDownloaded = Math.max(appStore.updateDownloaded, downloaded || 0)
        appStore.updateProgress = 100
      }
    }

    await invoke('download_and_install_update_resumable', {
      rid,
      onEvent: channel,
      useMirror,
      clearCache,
    })

    showToast(t('about.update_complete'), 'success')

    const { relaunch } = await import('@tauri-apps/plugin-process')
    await relaunch()
  } catch (e: any) {
    const rawError = e?.message || e?.SyncError || String(e)
    // 如果是用户主动取消（切换到镜像），不显示错误
    if (rawError.includes('__cancelled__')) {
      return
    }
    appStore.updateError = /timed?\s*out|timeout/i.test(rawError)
      ? t('about.timeout_error', { minutes: UPDATE_TIMEOUT_MINUTES })
      : rawError
    appStore.updateStatus = 'error'
    showToast((t('about.install_failed') || 'Install failed') + `: ${appStore.updateError}`, 'error')
  }
}

async function handleSwitchUpdateSource() {
  if (!aboutUpdateInfo.value || !isTauri) return
  const useMirror = aboutDownloadSource.value !== 'mirror'

  try {
    await invoke('cancel_update_download')
  } catch {
  }

  await new Promise(resolve => setTimeout(resolve, 300))

  await handleInstallUpdate(useMirror, true)
}

function handleOpenGithub() {
  openExternal('https://github.com/ssly/agent-hub')
}

function handleOpenHomepage() {
  openExternal('https://liuxyz.com')
}

// Reset transient update state whenever the About modal is (re)opened
watch(() => appStore.aboutModalOpen, (isOpen) => {
  if (isOpen) {
    // Don't clobber an in-flight download: closing & reopening the About modal
    // mid-download must preserve progress.
    if (appStore.updateStatus !== 'installing') {
      resetAboutState()
      // If we have a pending update from background check, pre-fill the modal
      if (appStore.availableUpdate) {
        appStore.updateInfo = appStore.availableUpdate
        appStore.updateStatus = 'available'
      }
    }
  }
})

watch(() => appStore.locale, async (newVal) => {
  locale.value = newVal
  const title = newVal === 'zh-CN' ? '智能体中枢' : 'Agent Hub'
  document.title = title
  if (isTauri) {
    try {
      await getCurrentWindow().setTitle(title)
    } catch {}
  }
}, { immediate: true })

// Unlisten handles for tray → main-window events.
let trayUnlisten: UnlistenFn | null = null
let locateUnlisten: UnlistenFn | null = null

async function handleLocateSession(payload: LocateSessionPayload) {
  if (!payload?.agent || !payload?.sessionId) return
  if (appStore.currentTab !== 'sessions') {
    appStore.switchTab('sessions')
  }
  sessionMonitorStore.initialize()
  void sessionMonitorStore.refresh({ background: true })
  if (sessionsStore.platforms.length === 0) {
    await sessionsStore.refreshPlatforms(true)
  }
  const platformId = MONITOR_AGENT_PLATFORM[payload.agent as MonitorAgent]
  if (platformId && sessionsStore.platforms.some(p => p.id === platformId)) {
    if (sessionsStore.selectedPlatformId !== platformId) {
      await sessionsStore.selectPlatform(platformId)
    }
  } else {
    sessionsStore.selectLive()
  }
  sessionMonitorStore.setPendingLocate(payload as any)
}

onMounted(async () => {
  await appStore.init()

  // Tray right-click "Check for Updates" opens About and runs the same flow
  // as the sidebar About modal (no separate updater path).
  if (isTauri) {
    try {
      trayUnlisten = await listen('tray-check-updates', async () => {
        appStore.aboutModalOpen = true
        if (appStore.updateStatus !== 'installing' && appStore.updateStatus !== 'checking') {
          await handleCheckUpdates()
        }
      })
    } catch (e) {
      console.warn('[tray] failed to listen for tray-check-updates', e)
    }

    try {
      locateUnlisten = await listen<LocateSessionPayload>('locate-monitor-session', event => {
        handleLocateSession(event.payload)
      })
    } catch (e) {
      console.warn('[tray] failed to listen for locate-monitor-session', e)
    }

    try {
      const pending = await takePendingLocateSession()
      if (pending) {
        handleLocateSession(pending)
      }
    } catch (e) {
      console.warn('[tray] failed to take pending locate session', e)
    }
  }

  // Perform a silent background update check shortly after launch.
  // This provides the "update notification" the user expects.
  // Only runs in real Tauri desktop build.
  setTimeout(() => {
    checkForUpdatesSilently()
  }, 2500)
})

onBeforeUnmount(() => {
  trayUnlisten?.()
  trayUnlisten = null
  locateUnlisten?.()
  locateUnlisten = null
})
</script>

<template>
  <div class="flex h-full">
    <AppSidebar />
    <main class="relative flex-1 flex flex-col overflow-hidden">
      <FrostBackdrop />
      <AppToolbar class="relative z-1" />
      <div class="relative z-1 flex-1 overflow-y-auto">
        <template v-if="appStore.currentTab === 'plugins'">
          <PluginView v-if="appStore.currentView === 'plugins'" />
          <SkillDetailView v-else-if="appStore.currentView === 'detail'" />
        </template>
        <SessionListView v-else-if="appStore.currentTab === 'sessions'" />
        <SwitchView v-else-if="appStore.currentTab === 'accounts'" />
      </div>
    </main>
    <AppToast />

    <!-- Skill Sync Platform Selection Modal -->
    <AppModal
      :show="skillsStore.syncPlatformModalOpen"
      :title="skillsStore.skillsToSync.length > 1 ? t('sync.title_batch', { n: skillsStore.skillsToSync.length }) : t('sync.title')"
      @close="!isSyncing && (skillsStore.syncPlatformModalOpen = false)"
      width-class="w-[32rem]"
    >
      <div class="space-y-4">
        <div class="text-xs max-h-20 overflow-y-auto break-all">
          {{ skillsStore.skillsToSync.map(s => [s.folder, s.entry || s.name].filter(Boolean).join('/')).join(' · ') }}
        </div>
        <!-- Target platforms multi-select -->
        <div class="flex flex-col gap-2">
          <div class="flex items-center justify-between">
            <label class="text-xs font-semibold" style="color: var(--ink-2)">
              {{ t('sync.select_target') }}
              <span v-if="skillsStore.syncTargetPlatformIds.length > 0" class="ml-1 font-normal" style="color: var(--accent)">
                ({{ skillsStore.syncTargetPlatformIds.length }}/{{ skillsStore.syncTargets.length }})
              </span>
            </label>
            <div class="flex items-center gap-2 text-xs">
              <button
                type="button"
                class="text-[11px] hover:underline cursor-pointer"
                style="color: var(--accent)"
                @click="handleSelectAllTargets"
              >
                {{ t('sync.select_all') }}
              </button>
              <span style="color: var(--hairline)">|</span>
              <button
                type="button"
                class="text-[11px] hover:underline cursor-pointer"
                style="color: var(--ink-3)"
                @click="handleClearAllTargets"
              >
                {{ t('sync.clear_all') }}
              </button>
            </div>
          </div>

          <!-- Target platform grid -->
          <div class="grid grid-cols-2 gap-2 max-h-48 overflow-y-auto p-1 rounded border" style="background: var(--sunken); border-color: var(--hairline);">
            <button
              v-for="target in skillsStore.syncTargets"
              :key="target.id"
              type="button"
              class="p-2 rounded border text-left cursor-pointer transition-colors flex items-center justify-between gap-1.5"
              :class="skillsStore.syncTargetPlatformIds.includes(target.id) ? 'border-[var(--accent)] bg-[var(--surface)] shadow-xs' : 'border-transparent bg-transparent hover:bg-[var(--surface)]'"
              @click="toggleTargetPlatform(target.id)"
            >
              <div class="flex items-center gap-2 min-w-0">
                <span
                  class="ah-select-check shrink-0"
                  :class="{ 'is-checked': skillsStore.syncTargetPlatformIds.includes(target.id) }"
                >
                  <Check v-if="skillsStore.syncTargetPlatformIds.includes(target.id)" :size="11" :stroke-width="2.75" />
                </span>
                <AgentIcon :agent-id="target.id" :size="16" class="shrink-0" />
                <span class="text-xs font-medium truncate" :style="{ color: skillsStore.syncTargetPlatformIds.includes(target.id) ? 'var(--ink)' : 'var(--ink-2)' }">
                  {{ target.display_name }}
                </span>
              </div>
              <span
                v-if="target.has_skill"
                class="text-[10px] px-1.5 py-0.5 rounded font-normal shrink-0"
                style="background: var(--sunken); color: var(--amber-dark, #b45309);"
                :title="target.conflict_skills?.join(', ') || ''"
              >
                {{ target.conflict_skills?.length > 1 ? t('sync.has_conflict_n', { n: target.conflict_skills.length }) : t('sync.has_conflict') }}
              </span>
            </button>
          </div>
        </div>

        <!-- Source origin notice (if source is a symlink) -->
        <div v-if="currentSourceSkill?.is_symlink" class="p-2.5 rounded border text-xs" style="background: var(--sunken); border-color: var(--hairline); color: var(--ink-3);">
          <div class="flex items-center gap-1.5 font-medium" style="color: var(--ink-2)">
            <Link2 :size="13" class="shrink-0" style="color: var(--accent)" />
            <span>{{ t('sync.symlink_origin_notice') }}</span>
          </div>
          <div class="mt-1 font-mono text-[11px] truncate" :title="currentSourceSkill.symlink_target || ''">
            {{ currentSourceSkill.symlink_target }}
          </div>
        </div>

        <!-- Sync Mode Radio Cards -->
        <div class="flex flex-col gap-1.5">
          <label class="text-xs font-semibold" style="color: var(--ink-2)">{{ t('sync.mode_label') }}</label>
          <div class="grid grid-cols-2 gap-2.5">
            <button
              type="button"
              class="p-3 rounded border text-left cursor-pointer transition-colors"
              :class="skillsStore.syncMode === 'copy' ? 'border-[var(--accent)] bg-[var(--accent-soft)]' : 'border-[var(--hairline)] bg-[var(--surface)] hover:bg-[var(--hover)]'"
              @click="skillsStore.syncMode = 'copy'"
            >
              <div class="text-xs font-semibold flex items-center justify-between" :style="{ color: skillsStore.syncMode === 'copy' ? 'var(--accent)' : 'var(--ink)' }">
                <span>{{ t('sync.mode_copy') }}</span>
                <span class="text-[10px] px-1.5 py-0.5 rounded font-normal" style="background: var(--sunken); color: var(--accent);">{{ t('sync.mode_recommended') }}</span>
              </div>
              <div class="text-[11px] mt-1.5 leading-snug" style="color: var(--ink-3)">
                {{ t('sync.mode_copy_desc') }}
              </div>
            </button>
            <button
              type="button"
              class="p-3 rounded border text-left cursor-pointer transition-colors"
              :class="skillsStore.syncMode === 'symlink' ? 'border-[var(--accent)] bg-[var(--accent-soft)]' : 'border-[var(--hairline)] bg-[var(--surface)] hover:bg-[var(--hover)]'"
              :disabled="includesFlat" :title="includesFlat ? t('sync.flat_copy') : ''"
              @click="skillsStore.syncMode = 'symlink'"
            >
              <div class="text-xs font-semibold" :style="{ color: skillsStore.syncMode === 'symlink' ? 'var(--accent)' : 'var(--ink)' }">
                {{ t('sync.mode_symlink') }}
              </div>
              <div class="text-[11px] mt-1.5 leading-snug" style="color: var(--ink-3)">
                {{ t('sync.mode_symlink_desc') }}
              </div>
            </button>
          </div>
        </div>
      </div>
      <template #footer>
        <button class="btn btn-secondary" :disabled="isSyncing" @click="skillsStore.syncPlatformModalOpen = false">{{ t('action.cancel') }}</button>
        <button
          class="btn btn-primary"
          :disabled="skillsStore.syncTargetPlatformIds.length === 0 || isSyncing"
          @click="handleDoSync"
        >
          {{ syncConfirmButtonText }}
        </button>
      </template>
    </AppModal>

    <!-- Copy conflict: target platform already has a same-named skill. -->
    <AppModal
      :show="syncConflictOpen"
      :title="t('sync.conflict_title')"
      @close="handleSyncConflictSkip"
      width-class="w-[28rem]"
    >
      <div class="space-y-3">
        <p class="text-sm" style="color: var(--ink-2)">
          {{ pendingConflicts.length > 1
            ? t('sync.conflict_batch_message', { n: pendingConflicts.length })
            : t('sync.conflict_message', { name: pendingConflicts[0]?.skillName || skillsStore.selectedSkillName }) }}
        </p>

        <div v-if="pendingConflicts.length > 1" class="p-2.5 rounded border text-xs max-h-36 overflow-y-auto space-y-1 font-mono" style="background: var(--sunken); border-color: var(--hairline);">
          <div v-for="(c, idx) in pendingConflicts" :key="idx" class="flex items-center justify-between text-[11px]">
            <label class="flex items-center gap-2 break-all" style="color: var(--ink)">
              <input type="checkbox" v-model="c.overwrite" :disabled="isSyncing" />
              {{ [c.folder, c.skillName].filter(Boolean).join('/') }}
            </label>
            <span style="color: var(--ink-3)">→ {{ c.targetPlatformName }}</span>
          </div>
        </div>
      </div>
      <template #footer>
        <button class="btn btn-secondary" :disabled="isSyncing" @click="handleSyncConflictSkip">{{ t('sync.conflict_skip') }}</button>
        <button class="btn btn-danger" :disabled="isSyncing || !pendingConflicts.some(job => job.overwrite)" @click="handleSyncConflictOverwrite">
          {{ pendingConflicts.length > 1 ? t('sync.overwrite_selected') : t('sync.conflict_overwrite') }}
        </button>
      </template>
    </AppModal>

    <!-- Restore conflict: original location re-occupied by a same-named skill. -->
    <AppModal
      :show="restoreConflictId !== null"
      :title="t('trash.restore_conflict_title')"
      @close="restoreConflictId = null"
      width-class="w-[26rem]"
    >
      <p class="text-sm" style="color: var(--ink-2)">
        {{ t('trash.restore_conflict_message', { name: restoreConflictName }) }}
      </p>
      <input v-if="canRename" class="ah-search-input mt-3" v-model="restoreName" :placeholder="t('trash.restore_name')" />
      <template #footer>
        <button class="btn btn-secondary" @click="restoreConflictId = null">{{ t('trash.restore_conflict_skip') }}</button>
        <button v-if="canRename && restoreName.trim()" class="btn btn-primary" @click="handleRestoreConflictOverwrite(true)">
          {{ t('trash.restore_as') }}
        </button>
        <button v-else class="btn btn-danger" @click="handleRestoreConflictOverwrite()">{{ t('trash.restore_conflict_overwrite') }}</button>
      </template>
    </AppModal>

    <!-- Trash/Recycle Bin Modal -->
    <AppModal
      :show="appStore.trashModalOpen"
      :title="t('trash.title')"
      @close="onTrashModalClose"
      width-class="w-[36rem]"
    >
      <AppLoading v-if="appStore.trashLoading" class="py-12" />
      <div v-else-if="appStore.trashError" role="alert">
        {{ appStore.trashError }}
        <button class="btn btn-secondary" @click="appStore.openTrash()">{{ t('action.refresh') }}</button>
      </div>
      <div v-else-if="appStore.trashItems.length === 0" class="text-center py-12" style="color: var(--ink-3)">
        {{ t('trash.empty') }}
      </div>
      <div v-else class="space-y-1 max-h-[50vh] overflow-y-auto">
        <div
          v-for="item in appStore.trashItems"
          :key="item.id"
          class="flex items-center justify-between p-3 border-b"
          style="border-color: var(--hairline)"
        >
          <div>
            <div class="text-sm font-medium" style="color: var(--ink)">{{ item.name }}</div>
            <div class="text-xs" style="color: var(--ink-3)">
              {{ item.platform_id }} · {{ item.item_type === 'mcp' ? t('trash.type_mcp') : t('trash.type_skill') }}
            </div>
          </div>
          <div class="flex gap-2 items-center">
            <button class="btn btn-secondary btn-sm" :disabled="armedDeleteId === item.id" @click="handleRestoreTrash(item.id)">{{ t('trash.restore') }}</button>
            <button
              class="btn btn-sm trash-confirm-btn"
              :class="armedDeleteId === item.id ? 'trash-confirm-btn--armed' : 'btn-danger'"
              @click="handleDeleteTrashForever(item.id)"
              @mouseleave="resetDelete()"
            >
              {{ armedDeleteId === item.id ? t('trash.confirm_delete_hint') : t('trash.delete_forever') }}
            </button>
          </div>
        </div>
      </div>
      <template #footer>
        <button
          v-if="appStore.trashItems.length > 0"
          class="btn trash-confirm-btn"
          :class="armedEmpty ? 'trash-confirm-btn--armed' : 'btn-danger'"
          @click="handleEmptyTrash"
          @mouseleave="resetEmpty()"
        >
          {{ armedEmpty ? t('trash.confirm_empty_hint') : t('trash.empty_trash') }}
        </button>
        <button class="btn btn-secondary" @click="onTrashModalClose">{{ t('action.close') }}</button>
      </template>
    </AppModal>

    <!-- About / Version + Check Updates Modal -->
    <AppModal
      :show="appStore.aboutModalOpen"
      :title="t('about.title')"
      bare
      :close-on-outside="!aboutUpdateStatus || aboutUpdateStatus !== 'installing'"
      @close="appStore.aboutModalOpen = false"
      width-class="w-[26rem] about-modal-shell"
    >
      <div class="about-modal">
        <!-- Compact header: smaller brand mark + identity. -->
        <div class="about-head">
          <div class="about-head__text">
            <div class="about-head__title-row">
              <h2 class="about-name">{{ t('ui.title') }}</h2>
              <span class="about-version font-mono">v{{ appStore.appVersion }}</span>
            </div>
            <p class="about-tagline">{{ t('about.tagline') }}</p>
          </div>
          <div class="about-head__brand">
            <img :src="aboutHeroUrl" alt="" class="about-head__logo" draggable="false" />
          </div>
        </div>

        <dl class="about-meta">
          <div class="about-meta__row">
            <dt class="about-meta__label">{{ t('about.author_label') }}</dt>
            <dd class="about-meta__value">
              <button
                class="about-link"
                :title="t('about.homepage')"
                @click="handleOpenHomepage"
              >
                yeqiyeluo
                <svg class="about-link__ext" width="11" height="11" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.4" stroke-linecap="round" stroke-linejoin="round"><path d="M18 13v6a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V8a2 2 0 0 1 2-2h6"/><polyline points="15 3 21 3 21 9"/><line x1="10" y1="14" x2="21" y2="3"/></svg>
              </button>
            </dd>
          </div>
          <div class="about-meta__row">
            <dt class="about-meta__label">{{ t('about.links_label') }}</dt>
            <dd class="about-meta__value">
              <button class="about-link" @click="handleOpenGithub">
                GitHub
                <svg class="about-link__ext" width="11" height="11" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.4" stroke-linecap="round" stroke-linejoin="round"><path d="M18 13v6a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V8a2 2 0 0 1 2-2h6"/><polyline points="15 3 21 3 21 9"/><line x1="10" y1="14" x2="21" y2="3"/></svg>
              </button>
            </dd>
          </div>
        </dl>

        <div class="about-update">
          <button
            class="btn btn-primary w-full"
            :disabled="aboutUpdateStatus === 'checking' || aboutUpdateStatus === 'installing'"
            @click="handleCheckUpdates"
          >
            <span v-if="aboutUpdateStatus === 'checking'">{{ t('about.checking') }}</span>
            <span v-else>{{ t('about.check_updates') }}</span>
          </button>

          <div v-if="aboutUpdateStatus === 'uptodate'" class="about-update__status about-update__status--ok">
            <svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.4" stroke-linecap="round" stroke-linejoin="round"><polyline points="20 6 9 17 4 12"/></svg>
            {{ t('about.up_to_date') }}
          </div>

          <div v-if="aboutUpdateStatus === 'available' && aboutUpdateInfo" class="about-update__available">
            <div class="about-update__headline">
              {{ t('about.update_available') }}
              <span class="about-update__version font-mono">v{{ aboutUpdateInfo.version }}</span>
            </div>

            <!-- Only the notes pane scrolls — avoids a second modal scrollbar. -->
            <div
              v-if="aboutUpdateInfo.body"
              class="about-update__body"
            >
              {{ aboutUpdateInfo.body }}
            </div>

            <button
              class="btn btn-primary w-full"
              @click="handleInstallUpdate(false)"
            >
              {{ t('about.install_restart') }}
            </button>

            <button
              class="btn btn-secondary w-full"
              @click="handleInstallUpdate(true)"
            >
              {{ t('about.use_mirror') }}
            </button>
          </div>

          <div v-if="aboutUpdateStatus === 'installing'" class="about-update__progress">
            <div class="about-update__headline">
              {{ t('about.installing', { minutes: UPDATE_TIMEOUT_MINUTES }) }}
            </div>
            <div class="about-progressbar">
              <div
                :class="[
                  'about-progressbar__fill',
                  aboutTotal > 0 ? 'about-progressbar__fill--known' : 'update-progress-indeterminate',
                ]"
                :style="aboutTotal > 0 ? { width: aboutProgress + '%' } : undefined"
              ></div>
            </div>
            <div class="about-update__meta font-mono tabular-nums">
              {{ aboutProgressText }}
            </div>
            <button
              class="btn btn-secondary w-full"
              @click="handleSwitchUpdateSource"
            >
              {{ t(aboutDownloadSource === 'mirror' ? 'about.switch_to_direct' : 'about.switch_to_mirror') }}
            </button>
          </div>

          <div v-if="aboutUpdateStatus === 'error' && aboutError" class="about-update__error">
            <div class="about-update__errtext">
              {{ t(aboutUpdateInfo ? 'about.install_failed' : 'about.check_failed') }}: {{ aboutError }}
            </div>
            <div v-if="aboutUpdateInfo" class="grid grid-cols-2 gap-2">
              <button class="btn btn-secondary" @click="handleInstallUpdate(false)">
                {{ t('about.retry_github') }}
              </button>
              <button class="btn btn-secondary" @click="handleInstallUpdate(true)">
                {{ t('about.retry_mirror') }}
              </button>
            </div>
            <div v-if="aboutUpdateInfo" class="about-update__meta about-update__meta--left">
              {{ t('about.mirror_notice') }}
            </div>
          </div>
        </div>
      </div>
      <!-- No footer close button: backdrop click (and Esc) closes the modal.
           close-on-outside stays disabled while an install is in flight. -->
    </AppModal>
  </div>
</template>

<style scoped>
.update-progress-indeterminate {
  width: 35%;
  animation: update-progress-slide 1.2s ease-in-out infinite;
}

@keyframes update-progress-slide {
  0% { transform: translateX(-110%); }
  100% { transform: translateX(320%); }
}

/* ----- About modal (compact; only release notes scroll) ----- */
.about-modal {
  display: flex;
  flex-direction: column;
  /* Cap height so the modal shell never needs a second scrollbar. */
  max-height: min(72vh, 34rem);
  overflow: hidden;
}

.about-head {
  display: flex;
  align-items: center;
  gap: 12px;
  padding: 14px 18px 6px;
}
.about-head__text {
  flex: 1 1 auto;
  min-width: 0;
  display: flex;
  flex-direction: column;
  gap: 4px;
}
.about-head__title-row {
  display: flex;
  align-items: baseline;
  flex-wrap: wrap;
  gap: 8px;
}
.about-head__brand {
  flex: 0 0 auto;
  width: 72px;
  height: 72px;
  border-radius: var(--radius-sm);
  overflow: hidden;
  background: var(--sunken);
  box-shadow: var(--shadow-soft);
  pointer-events: none;
}
.about-head__logo {
  width: 100%;
  height: 100%;
  object-fit: cover;
  display: block;
}
.about-name {
  margin: 0;
  font-family: var(--font-sans);
  font-size: 17px;
  font-weight: 600;
  letter-spacing: -0.01em;
  color: var(--ink);
  line-height: 1.2;
}
.about-version {
  font-size: 11px;
  font-weight: 500;
  color: var(--ink-3);
}
.about-tagline {
  margin: 0;
  font-size: 11.5px;
  line-height: 1.45;
  color: var(--ink-3);
}

.about-meta {
  margin: 0;
  padding: 4px 18px 2px;
  display: flex;
  flex-direction: column;
}
.about-meta__row {
  display: grid;
  grid-template-columns: 52px 1fr;
  align-items: center;
  column-gap: 10px;
  padding: 3px 0;
}
.about-meta__label {
  font-size: 11px;
  font-weight: 500;
  letter-spacing: 0.02em;
  color: var(--ink-4);
}
.about-meta__value {
  margin: 0;
}
.about-link {
  display: inline-flex;
  align-items: center;
  gap: 5px;
  font-size: 12.5px;
  font-weight: 500;
  color: var(--accent);
  background: transparent;
  border: none;
  padding: 1px 0;
  cursor: pointer;
  transition: color var(--dur-fast) var(--ease-soft);
}
.about-link:hover { color: var(--accent-strong); }
.about-link__ext { opacity: 0.55; }

.about-update {
  margin-top: 6px;
  padding: 10px 18px 14px;
  border-top: 1px solid var(--hairline);
  display: flex;
  flex-direction: column;
  gap: 8px;
  min-height: 0;
}
.about-update__status {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  gap: 6px;
  width: 100%;
  font-size: 12px;
  padding: 1px 0;
}
.about-update__status--ok { color: var(--success); }

.about-update__available {
  display: flex;
  flex-direction: column;
  gap: 8px;
  min-height: 0;
}
.about-update__headline {
  font-size: 12px;
  color: var(--ink-3);
  line-height: 1.35;
}
.about-update__version {
  margin-left: 4px;
  font-size: 12px;
  font-weight: 600;
  color: var(--ink);
}
.about-update__body {
  font-size: 11px;
  line-height: 1.5;
  padding: 8px 10px;
  border-radius: var(--radius-sm);
  /* Single scroll region for release notes. */
  max-height: 7.5rem;
  overflow-x: hidden;
  overflow-y: auto;
  overscroll-behavior: contain;
  font-family: var(--font-mono, ui-monospace, monospace);
  white-space: pre-wrap;
  word-break: break-word;
  background: var(--sunken);
  color: var(--ink-2);
  border: 1px solid var(--border);
}

.about-update__progress,
.about-update__error {
  display: flex;
  flex-direction: column;
  gap: 7px;
}
.about-progressbar {
  height: 5px;
  border-radius: var(--radius-pill);
  background: var(--sunken);
  overflow: hidden;
}
.about-progressbar__fill {
  height: 100%;
  border-radius: var(--radius-pill);
  background: var(--accent);
}
.about-progressbar__fill--known {
  /* Only expand width — no shrink animation when percent is held/monotonic. */
  transition: width .2s linear;
}
.about-update__meta {
  font-size: 10px;
  text-align: right;
  color: var(--ink-4);
}
.about-update__meta--left { text-align: left; line-height: 1.4; }
.about-update__errtext {
  font-size: 12px;
  color: var(--danger);
  word-break: break-word;
  line-height: 1.4;
}

/* Two-step delete confirm: a quiet danger button turns into a solid danger
   chip on first click; moving the pointer away disarms it instantly. Tauri's
   webview has no native confirm() dialog, so we can't rely on window.confirm. */
.trash-confirm-btn--armed {
  background: var(--danger);
  color: var(--on-accent);
  border-color: var(--danger);
  white-space: nowrap;
}
</style>
