import { defineStore } from 'pinia'
import { ref } from 'vue'
import * as api from '@/lib/api'

export const useMcpStore = defineStore('mcp', () => {
  let generation = 0
  let catalogGeneration = 0
  const loadError = ref('')
  const platforms = ref<any[]>([])
  const servers = ref<any[]>([])
  const selectedPlatformId = ref<string | null>(null)
  const workspaceDirectory = ref('')
  const expandedServer = ref<string | null>(null)
  const serverDetails = ref<Record<string, { config_text: string; preview?: string; format: string }>>({})

  // Modal States
  const addModalOpen = ref(false)
  const deleteConfirmServerName = ref<string | null>(null)

  async function refreshPlatforms(workspaceDir = workspaceDirectory.value) {
    workspaceDirectory.value = workspaceDir
    const request = ++catalogGeneration
    const rows = await api.listMcpPlatforms(workspaceDir)
    if (request === catalogGeneration) platforms.value = rows
  }

  async function selectPlatform(id: string, workspaceDir = workspaceDirectory.value) {
    clearPlatform(id, workspaceDir)
    const request = generation
    try {
      const rows = await api.getMcpServers(id, workspaceDir)
      if (request !== generation) return
      servers.value = rows
      const platform = platforms.value.find(item => item.id === id)
      if (platform) platform.server_count = rows.length
    } catch (e: any) {
      if (request === generation) loadError.value = e?.NotFound || e?.SyncError || e?.message || String(e)
    }
  }

  function clearPlatform(id: string, workspaceDir = '') {
    generation++
    loadError.value = ''
    selectedPlatformId.value = id
    workspaceDirectory.value = workspaceDir
    servers.value = []
    expandedServer.value = null
    serverDetails.value = {}
    addModalOpen.value = false
  }

  async function loadDetail(name: string) {
    const request = generation
    if (!selectedPlatformId.value) return
    const detail = await api.getMcpServer(selectedPlatformId.value, name, workspaceDirectory.value)
    if (request === generation) serverDetails.value[name] = detail
  }

  async function createServer(name: string, configText: string, expected?: string) {
    const id = selectedPlatformId.value
    if (!id || workspaceDirectory.value) throw new Error('Read-only scope')
    const request = generation
    await api.importMcpServer(id, name, configText, expected)
    if (generation === request) await selectPlatform(id)
  }

  async function deleteServer(name: string) {
    const id = selectedPlatformId.value
    const expected = serverDetails.value[name]?.config_text
    if (!id || workspaceDirectory.value || !expected) throw new Error('Read-only or stale server')
    const request = generation
    await api.deleteMcpServer(id, name, expected)
    if (generation === request) await selectPlatform(id)
  }

  return {
    platforms, servers, selectedPlatformId, workspaceDirectory, expandedServer, serverDetails,
    addModalOpen,
    deleteConfirmServerName,
    refreshPlatforms, selectPlatform, clearPlatform, loadDetail, loadError, createServer, deleteServer,
  }
})
