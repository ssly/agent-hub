import { defineStore } from 'pinia'
import { ref, computed } from 'vue'
import * as api from '@/lib/api'

export const useSkillsStore = defineStore('skills', () => {
  let generation = 0
  let catalogGeneration = 0
  let syncGeneration = 0
  const loadError = ref('')
  const selectedEntry = ref<string>()
  const platforms = ref<any[]>([])
  const skills = ref<any[]>([])
  const selectedPlatformId = ref<string | null>(null)
  const workspaceDirectory = ref('')
  const selectedSkillName = ref<string | null>(null)
  const selectedFolder = ref('')
  const skillSortBy = ref<'size' | 'name'>('name')
  const skillSortDir = ref<'asc' | 'desc'>('asc')
  const collapsedFolders = ref(new Set<string>())
  const searchResults = ref<any[]>([])
  const searchLoading = ref(false)
  const searchQuery = ref('')

  // Modal States
  const syncPlatformModalOpen = ref(false)
  const skillsToSync = ref<Array<{ name: string; folder: string; entry?: string; flat?: boolean }>>([])
  const syncTargets = ref<any[]>([])
  const syncTargetPlatformIds = ref<string[]>([])
  const syncMode = ref<'symlink' | 'copy'>('copy')

  // Backward compatibility alias for single-target selection
  const syncTargetPlatformId = computed({
    get: () => syncTargetPlatformIds.value[0] || null,
    set: (val: string | null) => {
      syncTargetPlatformIds.value = val ? [val] : []
    },
  })

  const selectedPlatform = computed(() =>
    platforms.value.find(p => p.id === selectedPlatformId.value)
  )

  async function refreshPlatforms() {
    const request = ++catalogGeneration
    const rows = await api.refreshPlatforms()
    if (request !== catalogGeneration) return
    platforms.value = rows
    reconcileSelection()
  }

  async function reloadPlatforms() {
    const request = ++catalogGeneration
    const rows = await api.listPlatforms()
    if (request !== catalogGeneration) return
    platforms.value = rows
    reconcileSelection()
    if (selectedPlatformId.value) await loadSkills()
  }

  function reconcileSelection() {
    if (platforms.value.length === 0) {
      selectedPlatformId.value = null
      selectedSkillName.value = null
      selectedFolder.value = ''
      return
    }
    const exists = platforms.value.some(p => p.id === selectedPlatformId.value)
    if (!exists) {
      selectedPlatformId.value = platforms.value[0].id
      selectedSkillName.value = null
      selectedFolder.value = ''
    }
  }

  async function loadSkills() {
    if (!selectedPlatformId.value) return
    const request = ++generation
    loadError.value = ''
    try {
      const rows = await api.getPlatformSkills(selectedPlatformId.value, workspaceDirectory.value)
      if (request === generation) skills.value = rows
    } catch (e: any) {
      if (request !== generation) return
      skills.value = []
      loadError.value = e?.NotFound || e?.SyncError || e?.message || String(e)
    }
  }

  async function selectPlatform(id: string, workspaceDir = '') {
    clearPlatform(id, workspaceDir)
    await loadSkills()
  }

  function clearPlatform(id: string, workspaceDir = '') {
    generation++
    syncGeneration++
    loadError.value = ''
    syncPlatformModalOpen.value = false
    selectedPlatformId.value = id
    workspaceDirectory.value = workspaceDir
    backToList()
    skills.value = []
  }

  function selectSkill(name: string, folder = '', entry?: string) {
    selectedSkillName.value = name
    selectedFolder.value = folder
    selectedEntry.value = entry
  }

  function backToList() {
    selectedSkillName.value = null
    selectedFolder.value = ''
    selectedEntry.value = undefined
  }

  function toggleFolder(folder: string) {
    if (collapsedFolders.value.has(folder)) {
      collapsedFolders.value.delete(folder)
    } else {
      collapsedFolders.value.add(folder)
    }
  }

  function toggleSort(field: 'size' | 'name' = 'size') {
    if (skillSortBy.value === field) {
      skillSortDir.value = skillSortDir.value === 'asc' ? 'desc' : 'asc'
    } else {
      skillSortBy.value = field
      skillSortDir.value = field === 'name' ? 'asc' : 'desc'
    }
  }

  async function doSearch(query: string) {
    if (!query.trim()) {
      searchResults.value = []
      searchLoading.value = false
      searchQuery.value = ''
      return
    }
    searchQuery.value = query
    searchLoading.value = true
    try {
      const results = await api.searchSkills(query, workspaceDirectory.value)
      if (searchQuery.value === query) {
        searchResults.value = results
      }
    } finally {
      if (searchQuery.value === query) {
        searchLoading.value = false
      }
    }
  }

  type SyncSkill = { name: string; folder?: string; entry?: string; flat?: boolean }

  async function openSingleSync(skill: SyncSkill) {
    selectSkill(skill.name, skill.folder, skill.entry)
    await openBatchSync([skill])
  }

  async function openBatchSync(skillsList: SyncSkill[]) {
    if (!selectedPlatformId.value || workspaceDirectory.value || !skillsList.length) return
    const request = ++syncGeneration
    skillsToSync.value = skillsList.map(s => ({ ...s, folder: s.folder || '' }))
    if (skillsToSync.value.some(s => s.flat)) syncMode.value = 'copy'
    syncTargetPlatformIds.value = []
    syncTargets.value = []
    await loadSyncTargets(request)
    if (request === syncGeneration && syncTargets.value.length) syncPlatformModalOpen.value = true
  }

  async function loadSyncTargets(request = syncGeneration) {
    const skillsToInspect = skillsToSync.value
    const results = await Promise.all(
      skillsToInspect.map(s => api.getSyncTargets(selectedPlatformId.value!, s.name, s.folder))
    )

    if (request !== syncGeneration) return
    if (results.length === 0 || !results[0] || results[0].length === 0) {
      syncTargets.value = []
      return
    }

    const targetMap = new Map<string, { id: string; display_name: string; has_skill: boolean; conflict_skills: string[] }>()

    for (const target of results[0]) {
      targetMap.set(target.id, {
        id: target.id,
        display_name: target.display_name,
        has_skill: false,
        conflict_skills: [],
      })
    }

    results.forEach((targetList, idx) => {
      const skillName = skillsToInspect[idx].name
      for (const t of targetList) {
        const entry = targetMap.get(t.id)
        if (entry && t.has_skill) {
          entry.has_skill = true
          if (!entry.conflict_skills.includes(skillName)) {
            entry.conflict_skills.push(skillName)
          }
        }
      }
    })

    syncTargets.value = Array.from(targetMap.values())
  }

  async function performDeleteSkill(name: string, folder: string, entry?: string) {
    if (!selectedPlatformId.value || workspaceDirectory.value) return
    const request = generation
    await api.deleteSkill(selectedPlatformId.value, name, folder, entry)
    if (request !== generation) return
    if (selectedSkillName.value === name && selectedFolder.value === folder && selectedEntry.value === entry) backToList()
    await reloadPlatforms()
  }

  return {
    platforms, selectedEntry, loadError, skills, selectedPlatformId, workspaceDirectory, selectedSkillName, selectedFolder,
    skillSortBy, skillSortDir, collapsedFolders,
    searchResults, searchLoading, searchQuery,
    syncPlatformModalOpen, skillsToSync, syncTargets, syncTargetPlatformIds, syncTargetPlatformId, syncMode,
    selectedPlatform,
    refreshPlatforms, reloadPlatforms, loadSkills, selectPlatform, clearPlatform, selectSkill,
    backToList, toggleFolder, toggleSort, doSearch,
    openSingleSync, openBatchSync, loadSyncTargets, performDeleteSkill,
  }
})
