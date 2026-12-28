import { listen } from '@tauri-apps/api/event'
import { defineStore } from 'pinia'
import { computed, ref } from 'vue'
import * as api from '@/lib/api'
import type { CodexUsage, DeepSeekSettings, DeepSeekUsage, UsageMonitorSettings } from '@/lib/api'

export const VALID_SWITCH_AGENTS = ['codex', 'claude-code', 'deepseek']

export const useSwitchStore = defineStore('switch', () => {
  const initialAgent = localStorage.getItem('ah-switch-agent')
  const selectedAgent = ref<string | null>(
    initialAgent && VALID_SWITCH_AGENTS.includes(initialAgent) ? initialAgent : 'codex',
  )
  const profiles = ref<any[]>([])
  const currentKey = ref<string | null>(null)
  const addFormOpen = ref(false)
  const switchConfirmId = ref<string | null>(null)

  // Codex is read-only: display the current CLI login and its usage without
  // reading from or mutating Agent Hub's legacy profile pool.
  // Window presence/order varies; views label each item from window_seconds.
  // The Accounts view and tray popup both consume the same snapshot command.
  const codexUsage = ref<CodexUsage | null>(null)
  const codexUsageLoading = ref(false)
  const codexUsageError = ref<string | null>(null)
  const codexUsageLastQuery = ref<number>(0)

  // DeepSeek: the key is auto-read from DeepSeek Harness's own credential
  // layering (env → ~/.dsh/.credentials.yaml → ~/.dsh/.env); we only query
  // the official /user/balance endpoint with it. Read-only.
  const deepseekSettings = ref<DeepSeekSettings | null>(null)
  const deepseekUsage = ref<DeepSeekUsage | null>(null)
  const deepseekUsageLoading = ref(false)
  const deepseekUsageError = ref<string | null>(null)
  const deepseekUsageLastQuery = ref<number>(0)

  // Edit modal state
  const editModalOpen = ref(false)
  const editingProfileId = ref<string | null>(null)
  const editNote = ref('')
  const editContent = ref('')
  const editContentLoading = ref(false)
  const editSaving = ref(false)
  const deleteArmed = ref(false)

  // "Clear active account" confirmation modal (deletes the live auth file,
  // e.g. ~/.codex/auth.json, but never the account pool).
  const clearActiveModalOpen = ref(false)
  const clearActiveLoading = ref(false)

  async function selectAgent(agentType: string) {
    if (!VALID_SWITCH_AGENTS.includes(agentType)) return
    selectedAgent.value = agentType
    localStorage.setItem('ah-switch-agent', agentType)
    // Share the selection with the tray popup (backend memory + event).
    void api.setUsageSelectedAgent(agentType).then(s => { monitorSettings.value = s }).catch(() => {})
    addFormOpen.value = false
    switchConfirmId.value = null
    editModalOpen.value = false
    editingProfileId.value = null
    editNote.value = ''
    editContent.value = ''
    editContentLoading.value = false
    editSaving.value = false
    deleteArmed.value = false
    clearActiveModalOpen.value = false
    await loadSelectedAgent()
  }

  // --- Shared usage-monitor settings (backend file + event, synced with
  // the tray popup). Absent listening key = paused; user must turn it on. --
  const monitorSettings = ref<UsageMonitorSettings | null>(null)
  const refreshMinutes = computed(() => monitorSettings.value?.refreshMinutes ?? 5)
  const monitorLimit = computed(() => monitorSettings.value?.monitorLimit ?? 6)
  /** Absent key = paused (default off). */
  function isAgentListened(agent: string) {
    if (agent !== 'codex' && agent !== 'deepseek') return false
    return monitorSettings.value?.listening?.[agent] ?? false
  }
  async function loadMonitorSettings() {
    try {
      monitorSettings.value = await api.getUsageMonitorSettings()
    } catch { /* keep defaults */ }
  }
  async function updateRefreshMinutes(minutes: number) {
    monitorSettings.value = await api.setUsageRefreshMinutes(minutes)
  }
  async function updateMonitorLimit(limit: number) {
    monitorSettings.value = await api.setUsageMonitorLimit(limit)
  }
  async function setAgentListening(agent: string, enabled: boolean) {
    if (agent !== 'codex' && agent !== 'deepseek') return
    monitorSettings.value = await api.setUsageAgentListening(agent, enabled)
  }

  // Shared with the tray popup via backend 10-minute cache.
  // Pass force=true only for the explicit Refresh button.
  async function refreshCodexUsage(force = false) {
    if (selectedAgent.value !== 'codex' || codexUsageLoading.value) return
    codexUsageLoading.value = true
    codexUsageError.value = null
    try {
      const snapshot = await api.getCodexTrayUsage(force)
      codexUsage.value = snapshot.usage
      codexUsageLastQuery.value = snapshot.last_query_at * 1000
    } catch (reason: any) {
      codexUsageError.value = String(reason?.message || reason)
      codexUsage.value = null
    } finally {
      codexUsageLoading.value = false
    }
  }

  async function loadDeepseekSettings() {
    try {
      deepseekSettings.value = await api.getDeepseekSettings()
    } catch { /* keep previous */ }
  }

  async function refreshDeepseekUsage(force = false): Promise<boolean> {
    if (selectedAgent.value !== 'deepseek' || deepseekUsageLoading.value) return false
    if (!deepseekSettings.value || force) await loadDeepseekSettings()
    if (!deepseekSettings.value?.has_key) {
      deepseekUsage.value = null
      deepseekUsageLastQuery.value = 0
      deepseekUsageError.value = null
      return false
    }
    deepseekUsageLoading.value = true
    deepseekUsageError.value = null
    try {
      deepseekUsage.value = await api.getDeepseekUsage(force)
      deepseekUsageLastQuery.value = (deepseekUsage.value.fetched_at || Math.floor(Date.now() / 1000)) * 1000
      return true
    } catch (reason: any) {
      deepseekUsageError.value = String(reason?.message || reason)
      deepseekUsage.value = null
      deepseekUsageLastQuery.value = 0
      return false
    } finally {
      deepseekUsageLoading.value = false
    }
  }

  // The tray popup emits `usage-refreshed` after a successful query; re-pull
  // the shared backend cache (force=false, already fresh) so an open Accounts
  // view shows the same numbers. Refreshers no-op for non-selected agents.
  let usageListenerReady = false
  async function ensureUsageListener() {
    if (usageListenerReady || !api.isTauri) return
    usageListenerReady = true
    try {
      await listen<{ provider: string }>('usage-refreshed', event => {
        if (event.payload.provider === 'codex') void refreshCodexUsage(false)
      })
      // Tray-side settings changes (interval slider, provider tabs) land here.
      await listen<UsageMonitorSettings>('usage-monitor-settings-changed', event => {
        monitorSettings.value = event.payload
        const shared = event.payload.selectedAgent
        if (shared && VALID_SWITCH_AGENTS.includes(shared) && shared !== selectedAgent.value) void selectAgent(shared)
      })
      monitorSettings.value ??= await api.getUsageMonitorSettings()
    } catch {
      usageListenerReady = false
    }
  }

  async function loadProfiles() {
    if (!selectedAgent.value) return
    // Codex and DeepSeek are read-only: one current
    // CLI account (or a single locally-stored API key), no profile pool.
    if (
      selectedAgent.value === 'codex'
      || selectedAgent.value === 'deepseek'
    ) {
      profiles.value = []
      currentKey.value = null
      return
    }
    try {
      const resp = await api.listSwitchProfiles(selectedAgent.value)
      profiles.value = resp.profiles || []
      currentKey.value = resp.current_key || null
    } catch {
      profiles.value = []
      currentKey.value = null
    }
  }

  // Entering the selected account section loads the shared usage snapshot
  // (backend serves cache when younger than 10 minutes) or Claude profiles.
  // A paused agent (listening off) is never auto-queried; the manual refresh
  // buttons stay available.
  async function loadSelectedAgent() {
    void ensureUsageListener()
    if (!monitorSettings.value) await loadMonitorSettings()
    await loadProfiles()
    const agent = selectedAgent.value
    if (!agent || !isAgentListened(agent)) return
    if (agent === 'codex') await refreshCodexUsage(false)
    if (agent === 'deepseek') {
      await loadDeepseekSettings()
      await refreshDeepseekUsage(false)
    }
  }

  async function openEditModal(profile: any) {
    if (!selectedAgent.value) return
    editingProfileId.value = profile.id
    editNote.value = profile.note || ''
    editContent.value = ''
    editContentLoading.value = true
    deleteArmed.value = false
    editModalOpen.value = true
    try {
      editContent.value = await api.getAuthProfileContent(selectedAgent.value, profile.id)
    } catch (e) {
      editContent.value = ''
      throw e // let the component surface a toast
    } finally {
      editContentLoading.value = false
    }
  }

  function closeEditModal() {
    editModalOpen.value = false
    editingProfileId.value = null
    deleteArmed.value = false
  }

  function openClearActiveModal() {
    clearActiveModalOpen.value = true
  }
  function closeClearActiveModal() {
    if (clearActiveLoading.value) return
    clearActiveModalOpen.value = false
  }
  // Delete the live auth file (e.g. ~/.codex/auth.json) without backing it up.
  // The account pool is never touched. Returns null on success, or an error
  // string on failure so the component can surface a toast (the store stays
  // free of i18n deps).
  async function deleteActiveAuth(): Promise<string | null> {
    if (!selectedAgent.value || clearActiveLoading.value) return null
    clearActiveLoading.value = true
    try {
      await api.deleteActiveAuth(selectedAgent.value)
      await loadProfiles()
      if (selectedAgent.value === 'codex') {
        codexUsage.value = null
        codexUsageLastQuery.value = 0
      }
      clearActiveModalOpen.value = false
      return null
    } catch (e: any) {
      return String(e?.message || e)
    } finally {
      clearActiveLoading.value = false
    }
  }

  function resetState() {
    addFormOpen.value = false
    switchConfirmId.value = null
    editModalOpen.value = false
    editingProfileId.value = null
    editNote.value = ''
    editContent.value = ''
    editContentLoading.value = false
    editSaving.value = false
    deleteArmed.value = false
    clearActiveModalOpen.value = false
    clearActiveLoading.value = false
  }

  return {
    selectedAgent, profiles, currentKey, addFormOpen, switchConfirmId,
    editModalOpen, editingProfileId, editNote, editContent, editContentLoading, editSaving, deleteArmed,
    clearActiveModalOpen, clearActiveLoading,
    codexUsage, codexUsageLoading, codexUsageError, codexUsageLastQuery,
    deepseekSettings, deepseekUsage, deepseekUsageLoading, deepseekUsageError, deepseekUsageLastQuery,
    monitorSettings, refreshMinutes, monitorLimit, isAgentListened,
    loadMonitorSettings, updateRefreshMinutes, updateMonitorLimit, setAgentListening,
    selectAgent, loadProfiles, loadSelectedAgent, openEditModal, closeEditModal, resetState,
    refreshCodexUsage,
    loadDeepseekSettings, refreshDeepseekUsage,
    openClearActiveModal, closeClearActiveModal, deleteActiveAuth,
  }
})
