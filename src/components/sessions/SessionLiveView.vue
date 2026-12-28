<script setup lang="ts">
import { computed, nextTick, onMounted, onUnmounted, ref, watch } from 'vue'
import { useI18n } from 'vue-i18n'
import { Activity, CheckCheck, RefreshCw } from 'lucide-vue-next'
import AppLoading from '@/components/ui/AppLoading.vue'
import SessionCard from '@/components/sessions/SessionCard.vue'
import SessionMessagesModal from '@/components/sessions/SessionMessagesModal.vue'
import SessionResumeModal from '@/components/sessions/SessionResumeModal.vue'
import { useToast } from '@/composables/useToast'
import {
  formatExactMonitorTime,
  formatRelativeMonitorTime,
  isPluginMonitorAgent,
  monitorSessionBadgeAgentId,
  monitorSessionBadgeIcon,
  monitorSessionPreviewText,
  monitorSessionSourceBadge,
  monitorSessionSourceChip,
  monitorSessionSourceLabel,
} from '@/lib/monitor-helpers'
import { isPlatformResumable } from '@/lib/utils'
import {
  MONITOR_AGENT_PLATFORM,
  useSessionMonitorStore,
  type AgentSessionState,
  type HookAgent,
  type MonitorAgent,
} from '@/stores/session-monitor'
import { useSessionsStore } from '@/stores/sessions'

const { t, locale } = useI18n()
const store = useSessionMonitorStore()
const sessionsStore = useSessionsStore()
const { showToast } = useToast()

const showBootLoading = computed(
  () => store.loading && !store.hydrated && store.allSessions.length === 0,
)

const relativeNow = ref(Date.now())
let relativeClock: ReturnType<typeof window.setInterval> | null = null
let highlightTimer: ReturnType<typeof setTimeout> | null = null

function refreshRelativeNow() {
  relativeNow.value = Date.now()
}

function agentLabel(agent: MonitorAgent): string {
  return t(`session_monitor.agent_${agent}`)
}

function sessionPlatform(session: { agent: MonitorAgent } | null): string | null {
  return session ? MONITOR_AGENT_PLATFORM[session.agent] ?? null : null
}

function monitorSessionKey(session: AgentSessionState): string {
  return `${session.agent}-${session.sessionId}`
}

const filteredSessions = computed(() => {
  const dir = sessionsStore.directoryFilter
  if (!dir) return store.allSessions
  const normalize = (path: string) => {
    let value = path.trim().replace(/^file:\/\//i, '')
    if (/^file:/i.test(path)) {
      try { value = decodeURIComponent(value) } catch { /* malformed escape */ }
    }
    value = value.replace(/[\\/]+$/, '')
    return /^\/?[A-Za-z]:/.test(value) ? value.replace(/^\//, '').replaceAll('\\', '/').toLowerCase() : value
  }
  const selected = normalize(dir)
  return store.allSessions.filter(s => s.cwd && normalize(s.cwd) === selected)
})

const runningCount = computed(
  () => filteredSessions.value.filter(s => s.status === 'running' || s.status === 'waiting').length,
)
const unreadCount = computed(
  () => filteredSessions.value.filter(s => s.unread).length,
)

const outdatedHookAgents = computed(() =>
  store.visibleAgents.filter(agent => {
    const status = store.hookStatuses[agent]
    return status ? !status.installed && status.managedHandlerCount > 0 : false
  }),
)

const outdatedHintText = computed(() => {
  if (outdatedHookAgents.value.length === 0) return ''
  const sep = locale.value === 'en' ? ', ' : '、'
  const agents = outdatedHookAgents.value.map(agentLabel).join(sep)
  const onlyPlugin = outdatedHookAgents.value.length === 1 && isPluginMonitorAgent(outdatedHookAgents.value[0])
  return t(
    onlyPlugin ? 'session_monitor.plugin_upgrade_hint' : 'session_monitor.hook_upgrade_hint',
    { agents },
  )
})

function handleOpenSession(session: AgentSessionState) {
  if (session.unread) {
    void store.markSessionRead(session)
  }
  if (sessionPlatform(session) !== null) {
    store.openMessages(session)
  }
}

async function handleMarkAllRead() {
  await store.markAllRead('all')
  showToast(t('session_monitor.all_read_success'), 'success')
}

async function handleJumpToAgent(agent: MonitorAgent) {
  const platformId = MONITOR_AGENT_PLATFORM[agent]
  if (platformId && sessionsStore.platforms.some(p => p.id === platformId)) {
    await sessionsStore.selectPlatform(platformId)
  }
}

function tryLocatePendingSession() {
  const target = store.pendingLocateSession
  if (!target) return
  const targetKey = `${target.agent}-${target.sessionId}`
  const exists = filteredSessions.value.some(s => monitorSessionKey(s) === targetKey)
  if (!exists) {
    if (!store.loading) {
      store.pendingLocateSession = null
    }
    return
  }

  void nextTick(() => {
    requestAnimationFrame(() => {
      const el = document.querySelector(`[data-monitor-session-key="${targetKey}"]`) as HTMLElement | null
      if (el) {
        el.scrollIntoView({ behavior: 'smooth', block: 'center' })
        store.highlightedSessionKey = targetKey
        if (highlightTimer) clearTimeout(highlightTimer)
        highlightTimer = setTimeout(() => {
          if (store.highlightedSessionKey === targetKey) {
            store.highlightedSessionKey = null
          }
        }, 2500)
        store.pendingLocateSession = null
      }
    })
  })
}

watch(
  [() => store.pendingLocateSession, filteredSessions, () => store.loading],
  () => {
    if (store.pendingLocateSession) {
      tryLocatePendingSession()
    }
  },
  { immediate: true },
)

onMounted(() => {
  refreshRelativeNow()
  relativeClock = window.setInterval(refreshRelativeNow, 30_000)
  if (!store.hydrated) {
    store.beginEnter()
  }
  void nextTick(() => {
    requestAnimationFrame(() => {
      setTimeout(() => {
        store.initialize()
      }, 0)
    })
  })
})

onUnmounted(() => {
  if (highlightTimer) clearTimeout(highlightTimer)
  if (relativeClock != null) window.clearInterval(relativeClock)
})
</script>

<template>
  <div class="live-page">
    <div class="ah-filter-bar ah-filter-bar--list">
      <div class="ah-filter-bar__inner live-bar">
        <div class="live-bar__title">
          <span class="live-bar__heading">{{ t('session.live_title') }}</span>
          <span class="live-bar__meta">
            {{ t('session_monitor.running_summary', { count: runningCount }) }}
            · {{ t('session_monitor.total_summary', { count: filteredSessions.length }) }}
            <template v-if="unreadCount > 0">
              · <b style="color: var(--signal-red)">{{ t('session_monitor.unread_count', { count: unreadCount }) }}</b>
            </template>
          </span>
        </div>

        <div class="live-bar__actions">
          <button
            v-if="unreadCount > 0"
            class="btn btn-secondary btn-sm"
            :disabled="store.loading"
            @click="handleMarkAllRead"
          >
            <CheckCheck :size="13" />
            <span>{{ t('session_monitor.mark_all_read') }}</span>
          </button>
          <button
            class="btn btn-secondary btn-sm"
            :disabled="store.loading"
            @click="store.refresh()"
          >
            <RefreshCw :size="13" :class="{ 'is-spinning': store.loading }" />
            <span>{{ t('session_monitor.refresh') }}</span>
          </button>
        </div>
      </div>
    </div>

    <div class="live-page__body">
      <div class="live-page__content">
        <div v-if="showBootLoading" class="live-empty">
          <AppLoading :size="52">{{ t('session_monitor.loading') }}</AppLoading>
        </div>

        <template v-else>
          <p v-if="store.error" class="ah-notice ah-notice--error mb-3">
            {{ store.error }}
          </p>
          <div v-else-if="outdatedHookAgents.length > 0" class="live-outdated ah-notice ah-notice--warning mb-3">
            <span>{{ outdatedHintText }}</span>
            <div class="live-outdated__chips">
              <button
                v-for="agent in outdatedHookAgents"
                :key="agent"
                type="button"
                class="btn btn-secondary btn-sm"
                @click="store.openHookPreview(agent as HookAgent, 'reset')"
              >
                {{ agentLabel(agent) }} · {{ t(isPluginMonitorAgent(agent) ? 'session_monitor.reset_plugin' : 'session_monitor.reset_hook') }}
              </button>
            </div>
          </div>

          <div v-if="filteredSessions.length === 0" class="live-empty">
            <Activity :size="28" />
            <strong>{{ t('session_monitor.empty') }}</strong>
            <span>{{ t('session.live_empty_hint') }}</span>
          </div>

          <div v-else class="live-grid">
            <SessionCard
              v-for="session in filteredSessions"
              :key="monitorSessionKey(session)"
              :data-monitor-session-key="monitorSessionKey(session)"
              :class="{ 'session-card--located': store.highlightedSessionKey === monitorSessionKey(session) }"
              :badge="monitorSessionSourceBadge(session, agentLabel(session.agent), t)"
              :badge-agent-id="monitorSessionBadgeAgentId(session)"
              :badge-icon="monitorSessionBadgeIcon(session)"
              :source="monitorSessionSourceChip(session)"
              :source-label="monitorSessionSourceChip(session) ? monitorSessionSourceLabel(monitorSessionSourceChip(session)!, t) : undefined"
              :status="session.status"
              :time="formatRelativeMonitorTime(session.updatedAt, relativeNow, t)"
              :time-tooltip="formatExactMonitorTime(session.updatedAt, locale)"
              :delete-note="t('session.live_dismiss_note')"
              :title="session.userPrompt || t('session_monitor.no_prompt')"
              :subtitle="session.cwd || undefined"
              :unread="session.unread"
              :resumable="isPlatformResumable(sessionPlatform(session))"
              @open="handleOpenSession(session)"
              @resume="store.openResume(session)"
              @delete="store.deleteSession(session.sessionId, session.agent)"
              @read="store.markSessionRead(session)"
            >
              <div class="session-row__line">
                <p>{{ monitorSessionPreviewText(session, agentLabel(session.agent), t) }}</p>
              </div>
            </SessionCard>
          </div>

          <!-- Quick link pills to jump to any Agent with installed hook/plugin -->
          <div v-if="sessionsStore.platforms.length > 0 && outdatedHookAgents.length === 0 && filteredSessions.length === 0" class="live-quick-agents">
            <button
              v-for="agent in store.visibleAgents.filter(a => sessionsStore.platforms.some(p => p.id === MONITOR_AGENT_PLATFORM[a]))"
              :key="agent"
              type="button"
              class="live-quick-agent"
              @click="handleJumpToAgent(agent)"
            >
              <span
                class="live-quick-agent__dot"
                :class="store.hookStatuses[agent]?.installed ? 'is-on' : ''"
              />
              <span>{{ agentLabel(agent) }}</span>
            </button>
          </div>
        </template>
      </div>
    </div>

    <SessionMessagesModal
      :show="store.messagesModalOpen"
      :platform-id="sessionPlatform(store.modalSession)"
      :session-id="store.modalSession?.sessionId"
      :monitor-session="store.modalSession"
      :title="store.modalSession?.userPrompt || undefined"
      :project-path="store.modalSession?.cwd"
      :started-at="store.modalSession?.updatedAt ? store.modalSession.updatedAt / 1000 : null"
      @close="store.messagesModalOpen = false"
    />

    <SessionResumeModal
      :show="store.resumeModalOpen"
      :platform-id="sessionPlatform(store.resumeSession)"
      :session-id="store.resumeSession?.sessionId"
      :project-path="store.resumeSession?.cwd"
      :title="store.resumeSession?.userPrompt || undefined"
      @close="store.resumeModalOpen = false"
    />
  </div>
</template>

<style scoped>
.live-page {
  height: 100%;
  display: flex;
  flex-direction: column;
  overflow: hidden;
  min-height: 0;
  --live-list-pad: 24px;
}
@media (max-width: 959px) {
  .live-page { --live-list-pad: 16px; }
}
.ah-filter-bar--list {
  padding-left: var(--live-list-pad);
  padding-right: var(--live-list-pad);
}
.ah-filter-bar__inner {
  max-width: none;
  margin: 0;
}
.live-bar {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 12px;
  flex-wrap: wrap;
}
.live-bar__title {
  display: flex;
  align-items: baseline;
  gap: 10px;
  min-width: 0;
}
.live-bar__heading {
  font-size: 13px;
  font-weight: 600;
  color: var(--ink);
  white-space: nowrap;
}
.live-bar__meta {
  font-size: 12px;
  color: var(--ink-3);
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}
.live-bar__actions {
  display: flex;
  align-items: center;
  gap: 8px;
  flex: none;
}
.is-spinning {
  animation: live-spin 0.8s linear infinite;
}
@keyframes live-spin {
  to { transform: rotate(360deg); }
}

.live-page__body {
  flex: 1;
  min-height: 0;
  overflow-y: auto;
  padding: 16px var(--live-list-pad) 28px;
}
.live-page__content {
  max-width: 82rem;
}

.live-outdated {
  display: flex;
  align-items: center;
  justify-content: space-between;
  flex-wrap: wrap;
  gap: 8px 12px;
}
.live-outdated__chips {
  display: flex;
  flex-wrap: wrap;
  gap: 6px;
}

.live-grid {
  display: grid;
  grid-template-columns: repeat(auto-fill, minmax(min(24rem, 100%), 1fr));
  gap: 8px 12px;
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

.live-empty {
  min-height: 220px;
  display: flex;
  flex-direction: column;
  align-items: center;
  justify-content: center;
  gap: 8px;
  color: var(--ink-3);
  text-align: center;
}
.live-empty strong {
  color: var(--ink);
  font-size: 14px;
}
.live-empty span {
  max-width: 34rem;
  font-size: 12px;
  line-height: 1.5;
}

.live-quick-agents {
  display: flex;
  flex-wrap: wrap;
  justify-content: center;
  gap: 6px;
  margin-top: 8px;
}
.live-quick-agent {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  padding: 4px 10px;
  border-radius: var(--radius-pill);
  border: 1px solid var(--border);
  background: var(--surface);
  color: var(--ink-2);
  font-size: 12px;
  cursor: pointer;
  transition: border-color var(--dur-fast) var(--ease-soft), background var(--dur-fast) var(--ease-soft);
}
.live-quick-agent:hover {
  border-color: var(--accent-mid);
  background: var(--hover);
  color: var(--ink);
}
.live-quick-agent__dot {
  width: 6px;
  height: 6px;
  border-radius: 999px;
  background: var(--ink-4);
}
.live-quick-agent__dot.is-on {
  background: var(--signal-green);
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
</style>
