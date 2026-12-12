<script setup lang="ts">
import { computed, ref, watch, onMounted, onUnmounted } from 'vue'
import { useI18n } from 'vue-i18n'
import { useAppStore } from '@/stores/app'
import { useSkillsStore } from '@/stores/skills'
import { usePluginsStore } from '@/stores/plugins'
import { formatBytes, shortenPath, highlightText } from '@/lib/utils'
import { Link2 } from 'lucide-vue-next'
import * as api from '@/lib/api'
import { useToast } from '@/composables/useToast'
import { useHoverResetId } from '@/composables/useHoverReset'

withDefaults(defineProps<{ embedded?: boolean; readonly?: boolean }>(), {
  embedded: false,
  readonly: false,
})

const { t } = useI18n()
const appStore = useAppStore()
const store = useSkillsStore()
const pluginsStore = usePluginsStore()
const { showToast } = useToast()

const sourceSkills = computed(() => {
  const q = pluginsStore.searchQuery.toLowerCase().trim()
  if (!q) return store.skills
  return store.skills.filter((s: any) =>
    s.name.toLowerCase().includes(q) || (s.folder || '').toLowerCase().includes(q) || (s.description || '').toLowerCase().includes(q)
  )
})

const totalSkills = computed(() => sourceSkills.value.length)
const enabledSkills = computed(() => sourceSkills.value.filter((s: any) => s.version || s.description).length)
const totalSize = computed(() => formatBytes(sourceSkills.value.reduce((acc: number, s: any) => acc + (s.total_size || 0), 0)))

const groupedSkills = computed(() => {
  const groups = new Map<string, any[]>()
  groups.set('', [])
  for (const s of sourceSkills.value) {
    const key = s.folder || ''
    if (!groups.has(key)) groups.set(key, [])
    groups.get(key)!.push(s)
  }
  if (groups.get('')!.length === 0) groups.delete('')

  const dir = store.skillSortDir === 'desc' ? -1 : 1
  for (const arr of groups.values()) {
    if (store.skillSortBy === 'size') {
      arr.sort((a: any, b: any) => dir * ((a.total_size || 0) - (b.total_size || 0)))
    } else {
      arr.sort((a: any, b: any) => dir * String(a.name || '').localeCompare(String(b.name || ''), undefined, { sensitivity: 'base' }))
    }
  }
  return groups
})

function handleRowClick(skill: any) {
  store.selectSkill(skill.name, skill.folder, skill.entry)
  appStore.setView('detail')
}

const selected = ref(new Set<string>())
const busy = ref(false)
const confirmBatch = ref(false)
const rowKey = (skill: any) => JSON.stringify([skill.folder, skill.entry || skill.name])
const selection = computed(() => sourceSkills.value.filter(skill => selected.value.has(rowKey(skill))))
watch([() => store.skills, () => pluginsStore.searchQuery], () => {
  selected.value.clear()
  confirmBatch.value = false
})
function toggleSelection(skill: any) {
  confirmBatch.value = false
  const id = rowKey(skill)
  if (selected.value.has(id)) selected.value.delete(id)
  else selected.value.add(id)
}
async function batchCopy() {
  busy.value = true
  try {
    await store.openBatchSync(selection.value)
    if (!store.syncTargets.length) showToast(t('error.no_target'), 'warning')
  } catch (e: any) {
    showToast(e?.SyncError || String(e), 'error')
  } finally { busy.value = false }
}
async function batchDelete() {
  if (!confirmBatch.value) { confirmBatch.value = true; return }
  const id = store.selectedPlatformId
  if (!id || store.workspaceDirectory || busy.value) return
  busy.value = true
  const errors: string[] = []
  const items = [...selection.value]
  try {
    for (const skill of items) {
      try { await api.deleteSkill(id, skill.name, skill.folder || '', skill.entry) }
      catch (e: any) { errors.push(skill.name + ' · ' + (e?.SyncError || String(e))) }
    }
    await Promise.all([appStore.refreshTrashCount(), store.reloadPlatforms(), pluginsStore.invalidateSearch()])
    if (errors.length) showToast(errors.join(' / '), 'error')
    else showToast(t('skill.deleted'), 'success')
  } finally {
    busy.value = false
    confirmBatch.value = false
  }
}

const activeKebabSkill = ref<string | null>(null)
const kebabOpensUp = ref(false)
const { armedId: confirmingDeleteSkill, arm: armConfirmDelete, reset: resetConfirmDelete } = useHoverResetId()

// Rough rendered height of the 3-item kebab menu; used to decide whether the
// dropdown fits below the button or must flip upward to stay inside the view.
const KEBAB_MENU_HEIGHT = 110

function toggleKebab(skill: any, event: MouseEvent) {
  if (activeKebabSkill.value === rowKey(skill)) {
    activeKebabSkill.value = null
  } else {
    // The menu is clipped by .ah-table-wrap (overflow: hidden) as well as the
    // window, so measure the free space against whichever edge comes first;
    // flip upward when it cannot fit below.
    const target = event.currentTarget as HTMLElement
    const rect = target.getBoundingClientRect()
    const wrapRect = target.closest('.ah-table-wrap')?.getBoundingClientRect()
    const bottomLimit = Math.min(window.innerHeight, wrapRect?.bottom ?? window.innerHeight)
    const topLimit = Math.max(0, wrapRect?.top ?? 0)
    kebabOpensUp.value =
      bottomLimit - rect.bottom < KEBAB_MENU_HEIGHT && rect.top - topLimit > KEBAB_MENU_HEIGHT
    activeKebabSkill.value = rowKey(skill)
  }
  resetConfirmDelete()
}

async function handleKebabSync(skill: any) {
  activeKebabSkill.value = null
  try {
    await store.openSingleSync(skill)
    if (store.syncTargets.length === 0) {
      showToast(t('error.no_target'), 'warning')
    }
  } catch (e: any) {
    showToast(String(e), 'error')
  }
}

function handleKebabDelete(skill: any) {
  const key = rowKey(skill)
  if (confirmingDeleteSkill.value !== key) {
    armConfirmDelete(key)
    return
  }

  resetConfirmDelete()
  activeKebabSkill.value = null
  store.performDeleteSkill(skill.name, skill.folder || '', skill.entry)
    .then(() => {
      showToast(t('skill.deleted'), 'success')
      appStore.refreshTrashCount()
      void pluginsStore.invalidateSearch()
    })
    .catch((e: any) => {
      showToast(t('skill.delete_failed', { error: e?.message || e?.SyncError || String(e) }), 'error')
    })
}

function closeKebab() {
  activeKebabSkill.value = null
  resetConfirmDelete()
}

onMounted(() => {
  window.addEventListener('click', closeKebab)
})

onUnmounted(() => {
  window.removeEventListener('click', closeKebab)
})
</script>

<template>
  <div :class="[embedded ? 'ah-embedded-view' : 'p-6 view-enter']">
    <div class="ah-view-content">
      <!-- Empty state -->
      <div v-if="store.loadError" class="p-3 text-sm" role="alert">
        {{ store.loadError }}
        <button class="btn btn-secondary" @click="store.loadSkills">{{ t('action.refresh') }}</button>
      </div>
      <div v-else-if="store.skills.length === 0" class="flex flex-col items-center justify-center py-20 text-center">
        <p style="color: var(--ink-3)">{{ t('ui.no_skills') }}</p>
      </div>
      <div v-else-if="sourceSkills.length === 0" class="flex flex-col items-center justify-center py-12 text-center">
        <p style="color: var(--ink-3)">{{ t('ui.no_matching_skills') }}</p>
      </div>

      <template v-else>
        <!-- Page Header -->
        <div v-if="!embedded" class="ah-page-header">
          <h1 class="ah-page-title">{{ store.selectedPlatform?.display_name }}</h1>
        </div>

        <!-- KPI Row -->
        <div v-if="!embedded" class="ah-kpi-row">
          <article
            v-for="(kpi, i) in [
              { label: t('plugin.skills'), value: totalSkills, unit: t('plugin.skills') },
              { label: t('action.refresh'), value: enabledSkills, unit: t('plugin.skills') },
              { label: t('skill.size'), value: totalSize, unit: '' },
            ]"
            :key="i"
            class="ah-kpi"
          >
            <div class="ah-kpi__body">
              <p class="ah-kpi__label">{{ kpi.label }}</p>
              <p class="ah-kpi__value">
                <span class="ah-kpi__num">{{ kpi.value }}</span>
                <span v-if="kpi.unit" class="ah-kpi__unit">{{ kpi.unit }}</span>
              </p>
            </div>
          </article>
        </div>

        <div v-if="!readonly && selection.length" class="flex gap-2 items-center p-2 flex-wrap">
          <button class="btn btn-secondary btn-sm" :disabled="busy" @click="selected = new Set(sourceSkills.map(rowKey)); confirmBatch = false">{{ t('session.batch_select_all') }}</button>
          <button class="btn btn-secondary btn-sm" :disabled="busy" @click="selected.clear(); confirmBatch = false">{{ t('session.batch_clear_selection') }}</button>
          <button class="btn btn-primary btn-sm" :disabled="busy" @click="batchCopy">{{ t('skill.batch_copy_n', { n: selection.length }) }}</button>
          <button class="btn btn-danger btn-sm" :disabled="busy" @click="batchDelete" @mouseleave="confirmBatch = false">{{ confirmBatch ? t('skill.confirm_delete') : t('skill.batch_delete_n', { n: selection.length }) }}</button>
        </div>
        <!-- Table -->
        <div class="ah-table-wrap">
          <!-- Header -->
          <div class="ah-thead">
            <div
              :class="['ah-th sortable', store.skillSortBy === 'name' ? 'sorted' : '']"
              @click="store.toggleSort('name')"
            >
              {{ t('skill.name') }}
              <svg class="ah-sort-icon" width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.5" stroke-linecap="round" stroke-linejoin="round">
                <polyline v-if="store.skillSortDir === 'asc'" points="18 15 12 9 6 15"/>
                <polyline v-else points="6 9 12 15 18 9"/>
              </svg>
            </div>
            <div class="ah-th">{{ t('skill.description') }}</div>
            <div
              :class="['ah-th ah-th--size sortable', store.skillSortBy === 'size' ? 'sorted' : '']"
              @click="store.toggleSort('size')"
            >
              {{ t('skill.size') }}
              <svg class="ah-sort-icon" width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.5" stroke-linecap="round" stroke-linejoin="round">
                <polyline v-if="store.skillSortDir === 'asc'" points="18 15 12 9 6 15"/>
                <polyline v-else points="6 9 12 15 18 9"/>
              </svg>
            </div>
            <div></div>
          </div>

          <!-- Rows -->
          <template v-for="[folder, items] in groupedSkills" :key="folder">
            <!-- Folder header -->
            <button
              v-if="folder !== ''"
              class="ah-folder-header"
              @click="store.toggleFolder(folder)"
            >
              <span class="ah-folder-arrow">{{ !pluginsStore.searchQuery && store.collapsedFolders.has(folder) ? '▶' : '▼' }}</span>
              <span class="ah-folder-name">{{ folder }}</span>
              <span class="ah-folder-count">({{ items.length }})</span>
            </button>

            <!-- Skill rows -->
            <template v-if="pluginsStore.searchQuery || !folder || !store.collapsedFolders.has(folder)">
              <div
                v-for="(skill, idx) in items"
                :key="`${folder}/${skill.name}/${idx}`"
                class="ah-row"
                @click="handleRowClick(skill)"
              >
                <!-- Name -->
                <div class="ah-row__name">
                  <input v-if="!readonly" type="checkbox" class="mr-2 shrink-0" :aria-label="skill.name"
                    :checked="selected.has(rowKey(skill))" :disabled="busy" @click.stop @change="toggleSelection(skill)" />
                  <div class="ah-row__name-text">
                    <span class="ah-row__skill-name" v-html="highlightText(skill.name, pluginsStore.searchQuery)"></span>
                    <span
                      v-if="skill.is_symlink"
                      class="ah-symlink-icon"
                      v-tooltip="skill.symlink_target ? t('skill.symlink_to', { target: shortenPath(skill.symlink_target) }) : t('skill.symlink')"
                    >
                      <Link2 :size="13" />
                    </span>
                  </div>
                </div>

                <!-- Description -->
                <div class="ah-row__desc" v-html="highlightText(skill.description || '', pluginsStore.searchQuery)"></div>

                <!-- Size -->
                <div class="ah-row__size">{{ formatBytes(skill.total_size || 0) }}</div>

                <!-- Actions -->
                <div class="ah-row__actions relative">
                  <button v-if="!readonly && !busy" class="ah-kebab" @click.stop="toggleKebab(skill, $event)">
                    <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><circle cx="12" cy="5" r="1" fill="currentColor"/><circle cx="12" cy="12" r="1" fill="currentColor"/><circle cx="12" cy="19" r="1" fill="currentColor"/></svg>
                  </button>

                  <!-- Kebab Dropdown Menu -->
                  <div
                    v-if="activeKebabSkill === rowKey(skill)"
                    :class="['ah-kebab-menu ah-kebab-menu--inline', kebabOpensUp ? 'ah-kebab-menu--up' : '']"
                  >
                    <button
                      class="ah-kebab-item"
                      @click.stop="handleKebabSync(skill)"
                    >
                      {{ t('action.sync') }}
                    </button>
                    <button
                      class="ah-kebab-item font-medium"
                      :class="confirmingDeleteSkill === rowKey(skill) ? 'is-confirming' : 'danger'"
                      @click.stop="handleKebabDelete(skill)"
                      @mouseleave="resetConfirmDelete()"
                    >
                      {{ confirmingDeleteSkill === rowKey(skill) ? t('skill.confirm_delete') : t('skill.delete') }}
                    </button>
                  </div>
                </div>
              </div>
            </template>
          </template>
        </div>
      </template>
    </div>
  </div>
</template>

<style scoped>
.ah-row__name-text {
  display: inline-flex;
  align-items: center;
  gap: 5px;
  min-width: 0;
  overflow: hidden;
}
.ah-row__skill-name {
  line-height: 1.25;
}
.ah-symlink-icon {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  transform: translateY(1.5px);
  flex-shrink: 0;
}
</style>
