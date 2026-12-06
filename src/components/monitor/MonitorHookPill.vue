<script setup lang="ts">
import { computed, onMounted, onUnmounted, ref, watch } from 'vue'
import { useI18n } from 'vue-i18n'
import { ChevronDown, Play, RotateCcw, Square, Trash2 } from 'lucide-vue-next'
import { useToast } from '@/composables/useToast'
import { isPluginMonitorAgent } from '@/lib/monitor-helpers'
import { useSessionMonitorStore, type MonitorAgent } from '@/stores/session-monitor'

const props = defineProps<{
  agent: MonitorAgent
}>()

const { t } = useI18n()
const store = useSessionMonitorStore()
const { showToast } = useToast()

const rootEl = ref<HTMLElement | null>(null)
const menuOpen = ref(false)

const hookStatus = computed(() => store.hookStatuses[props.agent])
const hookInstalled = computed(() => Boolean(hookStatus.value?.installed))
const hookOutdated = computed(() => {
  const status = hookStatus.value
  return Boolean(status && !status.installed && status.managedHandlerCount > 0)
})
const hasManagedHook = computed(() => hookInstalled.value || hookOutdated.value)
const usesPlugin = computed(() => isPluginMonitorAgent(props.agent))

const pillClass = computed(() => {
  if (hookOutdated.value) return 'is-outdated'
  if (hookInstalled.value) return 'is-active'
  return 'is-inactive'
})

const pillLabel = computed(() => {
  if (hookOutdated.value) return t('session.hook_pill_outdated')
  if (hookInstalled.value) return t('session.hook_pill_active')
  return t('session.hook_pill_inactive')
})

function agentLabel(): string {
  return t(`session_monitor.agent_${props.agent}`)
}

function handlePillClick() {
  if (!hasManagedHook.value) {
    menuOpen.value = false
    void store.openHookPreview(props.agent, 'install')
    return
  }
  menuOpen.value = !menuOpen.value
}

function handleAction(kind: 'reset' | 'uninstall') {
  menuOpen.value = false
  void store.openHookPreview(props.agent, kind)
}

function onPointerDown(e: PointerEvent) {
  if (!menuOpen.value) return
  if (rootEl.value && e.target instanceof Node && !rootEl.value.contains(e.target)) {
    menuOpen.value = false
  }
}

function onKeydown(e: KeyboardEvent) {
  if (e.key === 'Escape' && menuOpen.value) {
    menuOpen.value = false
  }
}

watch(() => props.agent, () => {
  menuOpen.value = false
})

// DeepSeek Harness Web server toggle (only mounted when agent === 'dsh')
const isDsh = computed(() => props.agent === 'dsh')
const dshWebState = computed(() => store.dshWeb?.state ?? 'stopped')
let dshPoll: ReturnType<typeof setInterval> | null = null

function stopDshPoll() {
  if (dshPoll != null) {
    clearInterval(dshPoll)
    dshPoll = null
  }
}

function ipcError(error: unknown): string {
  const cause = error as { General?: string; message?: string }
  return cause.General || cause.message || String(error)
}

function dshStartLabel(): string {
  if (dshWebState.value === 'starting' || (store.dshWebBusy && dshWebState.value !== 'running')) {
    return t('session_monitor.starting_dsh')
  }
  if (store.dshWebBusy && dshWebState.value === 'running') {
    return t('session_monitor.stopping_dsh')
  }
  if (dshWebState.value === 'running') return t('session_monitor.stop_dsh')
  return t('session_monitor.start_dsh')
}

async function handleDshWebToggle() {
  try {
    if (dshWebState.value === 'running') {
      await store.stopDshWeb()
      showToast(t('session_monitor.dsh_stopped'), 'success')
      return
    }
    await store.startDshWeb()
    if (store.dshWeb?.state === 'running') {
      showToast(t('session_monitor.dsh_started'), 'success')
    }
  } catch (cause) {
    const message = ipcError(cause)
    showToast(
      message.includes('npx') ? t('session_monitor.dsh_npx_missing') : message,
      'error',
    )
    void store.refreshDshWebStatus()
  }
}

watch(isDsh, (on) => {
  stopDshPoll()
  if (!on) return
  void store.refreshDshWebStatus()
  dshPoll = setInterval(() => {
    void store.refreshDshWebStatus()
  }, 1500)
}, { immediate: true })

watch(dshWebState, (state, previous) => {
  if (!isDsh.value) return
  if (state === 'running' && previous === 'starting') {
    showToast(t('session_monitor.dsh_started'), 'success')
  }
  if (state === 'stopped' && previous === 'starting' && store.dshWeb?.error) {
    showToast(store.dshWeb.error, 'error')
  }
})

onMounted(() => {
  document.addEventListener('pointerdown', onPointerDown)
  window.addEventListener('keydown', onKeydown)
})

onUnmounted(() => {
  document.removeEventListener('pointerdown', onPointerDown)
  window.removeEventListener('keydown', onKeydown)
  stopDshPoll()
})
</script>

<template>
  <div ref="rootEl" class="monitor-hook-control">
    <button
      v-if="isDsh"
      type="button"
      class="btn btn-secondary btn-sm"
      :disabled="store.dshWebBusy || dshWebState === 'starting'"
      @click="handleDshWebToggle"
    >
      <Square v-if="dshWebState === 'running'" :size="11" />
      <Play v-else :size="11" />
      <span>{{ dshStartLabel() }}</span>
    </button>

    <button
      v-tooltip="hasManagedHook ? t('session.hook_pill_manage') : t('session_monitor.tag_off')"
      type="button"
      class="monitor-hook-pill"
      :class="pillClass"
      :disabled="store.previewLoading || store.hookLoading"
      :aria-expanded="hasManagedHook ? menuOpen : undefined"
      @click="handlePillClick"
    >
      <span class="monitor-hook-pill__dot" />
      <span>{{ pillLabel }}</span>
      <ChevronDown v-if="hasManagedHook" :size="11" class="monitor-hook-pill__chev" />
    </button>

    <div v-if="menuOpen && hasManagedHook" class="monitor-hook-popover">
      <div class="monitor-hook-popover__head">
        <div class="monitor-hook-popover__title">
          {{ hookInstalled
            ? t(usesPlugin ? 'session_monitor.plugin_installed' : 'session_monitor.hook_installed', { agent: agentLabel() })
            : t(usesPlugin ? 'session_monitor.plugin_missing' : 'session_monitor.hook_missing', { agent: agentLabel() }) }}
        </div>
        <div v-if="hookStatus?.configPath" class="monitor-hook-popover__path font-mono">
          {{ hookStatus.configPath }}
        </div>
      </div>

      <p
        v-if="agent === 'codex' && hookInstalled"
        class="monitor-hook-popover__note"
      >
        {{ t('session_monitor.trust_hint') }}
      </p>

      <div class="monitor-hook-popover__actions">
        <button
          type="button"
          class="monitor-hook-popover__btn"
          :class="{ 'is-highlight': hookOutdated }"
          :disabled="store.previewLoading || store.hookLoading"
          @click="handleAction('reset')"
        >
          <RotateCcw :size="13" />
          <span>{{ t(usesPlugin ? 'session_monitor.reset_plugin' : 'session_monitor.reset_hook') }}</span>
        </button>
        <button
          type="button"
          class="monitor-hook-popover__btn is-danger"
          :disabled="store.previewLoading || store.hookLoading"
          @click="handleAction('uninstall')"
        >
          <Trash2 :size="13" />
          <span>{{ t(usesPlugin ? 'session_monitor.uninstall_plugin' : 'session_monitor.uninstall_hook') }}</span>
        </button>
      </div>
    </div>
  </div>
</template>

<style scoped>
.monitor-hook-control {
  position: relative;
  display: inline-flex;
  align-items: center;
  gap: 6px;
  flex-shrink: 0;
}
.monitor-hook-pill {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  height: 28px;
  padding: 0 10px;
  border-radius: var(--radius-pill);
  border: 1px solid var(--border);
  background: var(--surface);
  color: var(--ink-2);
  font-size: 11.5px;
  font-weight: 500;
  white-space: nowrap;
  cursor: pointer;
  transition: background var(--dur-fast) var(--ease-soft), border-color var(--dur-fast) var(--ease-soft), color var(--dur-fast) var(--ease-soft);
}
.monitor-hook-pill:hover {
  border-color: var(--accent-mid);
  background: var(--hover);
  color: var(--ink);
}
.monitor-hook-pill.is-active {
  border-color: color-mix(in srgb, var(--signal-green) 35%, var(--border));
  color: var(--ink);
}
.monitor-hook-pill.is-outdated {
  border-color: color-mix(in srgb, var(--signal-yellow) 48%, var(--border));
  background: color-mix(in srgb, var(--signal-yellow) 8%, var(--surface));
  color: var(--warning);
}
.monitor-hook-pill__dot {
  width: 6.5px;
  height: 6.5px;
  border-radius: 999px;
  background: var(--ink-4);
  flex-shrink: 0;
}
.monitor-hook-pill.is-active .monitor-hook-pill__dot {
  background: var(--signal-green);
  box-shadow: 0 0 6px color-mix(in srgb, var(--signal-green) 55%, transparent);
}
.monitor-hook-pill.is-outdated .monitor-hook-pill__dot {
  background: var(--signal-yellow);
  box-shadow: 0 0 6px color-mix(in srgb, var(--signal-yellow) 55%, transparent);
}
.monitor-hook-pill__chev {
  color: var(--ink-4);
  margin-left: -1px;
}

.monitor-hook-popover {
  position: absolute;
  top: calc(100% + 6px);
  right: 0;
  z-index: 45;
  width: 260px;
  padding: 10px;
  border-radius: var(--radius-md);
  border: 1px solid var(--frost-border);
  background: var(--surface);
  box-shadow: var(--shadow-mid);
  display: flex;
  flex-direction: column;
  gap: 8px;
}
.monitor-hook-popover__head {
  display: flex;
  flex-direction: column;
  gap: 2px;
}
.monitor-hook-popover__title {
  font-size: 12px;
  font-weight: 600;
  color: var(--ink);
}
.monitor-hook-popover__path {
  font-size: 10.5px;
  color: var(--ink-4);
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}
.monitor-hook-popover__note {
  margin: 0;
  padding: 6px 8px;
  border-radius: var(--radius-sm);
  background: color-mix(in srgb, var(--signal-yellow) 9%, transparent);
  color: var(--warning);
  font-size: 11px;
  line-height: 1.45;
}
.monitor-hook-popover__actions {
  display: flex;
  flex-direction: column;
  gap: 3px;
  border-top: 1px solid var(--hairline);
  padding-top: 6px;
}
.monitor-hook-popover__btn {
  display: flex;
  align-items: center;
  gap: 7px;
  width: 100%;
  padding: 6px 8px;
  border: none;
  border-radius: var(--radius-sm);
  background: transparent;
  color: var(--ink-2);
  font-size: 12px;
  font-weight: 500;
  text-align: left;
  cursor: pointer;
  transition: background var(--dur-fast) var(--ease-soft), color var(--dur-fast) var(--ease-soft);
}
.monitor-hook-popover__btn:hover {
  background: var(--hover);
  color: var(--ink);
}
.monitor-hook-popover__btn.is-highlight {
  color: var(--accent);
  background: var(--accent-soft);
}
.monitor-hook-popover__btn.is-danger:hover {
  background: var(--danger-soft);
  color: var(--danger);
}
</style>
