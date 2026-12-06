<script setup lang="ts">
import { useI18n } from 'vue-i18n'
import AppModal from '@/components/ui/AppModal.vue'
import { useToast } from '@/composables/useToast'
import { isPluginMonitorAgent } from '@/lib/monitor-helpers'
import { useSessionMonitorStore, type MonitorAgent } from '@/stores/session-monitor'

const { t } = useI18n()
const store = useSessionMonitorStore()
const { showToast } = useToast()

function agentLabel(agent: MonitorAgent): string {
  return t(`session_monitor.agent_${agent}`)
}

function tMech(hookKey: string, pluginKey: string, agent?: string, params?: Record<string, unknown>) {
  const key = isPluginMonitorAgent(agent ?? store.previewAgent) ? pluginKey : hookKey
  return params ? t(key, params) : t(key)
}

function previewExplanation(): string {
  if (!store.preview) return ''
  const agent = store.previewAgent
  if (store.previewKind === 'reset') {
    return tMech('session_monitor.reset_explanation', 'session_monitor.reset_plugin_explanation', agent)
  }
  return store.previewKind === 'install'
    ? tMech('session_monitor.install_explanation', 'session_monitor.install_plugin_explanation', agent)
    : tMech('session_monitor.uninstall_explanation', 'session_monitor.uninstall_plugin_explanation', agent)
}

function previewTitle(): string {
  const agent = agentLabel(store.previewAgent)
  const params = { agent }
  if (store.previewKind === 'reset') {
    return tMech('session_monitor.reset_preview_title', 'session_monitor.reset_plugin_preview_title', store.previewAgent, params)
  }
  if (store.previewKind === 'uninstall') {
    return tMech('session_monitor.uninstall_preview_title', 'session_monitor.uninstall_plugin_preview_title', store.previewAgent, params)
  }
  return tMech('session_monitor.install_preview_title', 'session_monitor.install_plugin_preview_title', store.previewAgent, params)
}

function confirmLabel(): string {
  if (store.hookLoading) return t('session_monitor.applying')
  if (store.previewKind === 'reset') return t('session_monitor.confirm_reset')
  if (store.previewKind === 'uninstall') return t('session_monitor.confirm_uninstall')
  return t('session_monitor.confirm_install')
}

async function handleApplyHook() {
  const kind = store.previewKind
  const agent = store.previewAgent
  await store.applyHookPreview()
  if (!store.previewError && kind) {
    const key = isPluginMonitorAgent(agent)
      ? kind === 'reset'
        ? 'session_monitor.reset_plugin_success'
        : kind === 'uninstall'
          ? 'session_monitor.uninstall_plugin_success'
          : 'session_monitor.install_plugin_success'
      : kind === 'reset'
        ? 'session_monitor.reset_success'
        : kind === 'uninstall'
          ? 'session_monitor.uninstall_success'
          : 'session_monitor.install_success'
    showToast(t(key, { agent: agentLabel(agent) }), 'success')
  }
}
</script>

<template>
  <AppModal
    :show="store.previewOpen"
    :title="previewTitle()"
    width-class="w-[44rem]"
    :close-on-outside="!store.hookLoading"
    @close="store.closeHookPreview"
  >
    <div v-if="store.previewLoading" class="preview-loading">
      {{ t('session_monitor.preview_loading') }}
    </div>
    <div v-else-if="store.previewError" class="ah-notice ah-notice--error">
      {{ store.previewError }}
    </div>
    <template v-else-if="store.preview">
      <p class="preview-explanation">
        {{ previewExplanation() }}
      </p>

      <dl class="preview-fields">
        <div>
          <dt>{{ t('session_monitor.config_file') }}</dt>
          <dd>{{ store.preview.configPath }}</dd>
        </div>
        <div>
          <dt>{{ tMech('session_monitor.hook_command', 'session_monitor.plugin_name', store.previewAgent) }}</dt>
          <dd>{{ store.preview.command }}</dd>
        </div>
      </dl>

      <p
        v-if="(store.previewKind === 'install' || store.previewKind === 'reset') && store.previewAgent === 'codex'"
        class="ah-notice ah-notice--warning"
      >
        {{ t('session_monitor.trust_hint') }}
      </p>

      <div class="preview-stats">
        {{ t('session_monitor.preview_stats', { added: store.preview.added, removed: store.preview.removed }) }}
      </div>
      <pre v-if="store.preview.diffLines.length" class="hook-diff"><template v-for="(line, index) in store.preview.diffLines" :key="index"><span :class="`hook-diff__${line.tag}`">{{ line.tag === 'added' ? '+ ' : line.tag === 'removed' ? '- ' : '  ' }}{{ line.content }}</span></template></pre>
      <p v-else class="preview-loading">{{ t('session_monitor.no_changes') }}</p>
    </template>

    <template #footer>
      <button class="btn btn-secondary" :disabled="store.hookLoading" @click="store.closeHookPreview">
        {{ t('action.cancel') }}
      </button>
      <button
        class="btn"
        :class="store.previewKind === 'uninstall' ? 'btn-danger' : 'btn-primary'"
        :disabled="!store.preview?.changed || store.hookLoading || store.previewLoading"
        @click="handleApplyHook"
      >
        {{ confirmLabel() }}
      </button>
    </template>
  </AppModal>
</template>

<style scoped>
.preview-loading { padding: 16px 0; color: var(--ink-3); font-size: 13px; }
.preview-explanation { color: var(--ink-2); font-size: 13px; line-height: 1.65; }
.preview-fields { display: grid; gap: 9px; margin: 14px 0; }
.preview-fields > div { display: grid; grid-template-columns: 76px minmax(0, 1fr); gap: 10px; }
.preview-fields dt { color: var(--ink-3); font-size: 12px; }
.preview-fields dd { min-width: 0; overflow-wrap: anywhere; color: var(--ink-2); font: 11.5px/1.55 var(--font-mono); }
.preview-stats { margin: 14px 0 7px; color: var(--accent); font-size: 12px; font-weight: 600; }
.hook-diff { max-height: 340px; overflow: auto; padding: 11px 0; border: 1px solid var(--hairline); border-radius: var(--radius-sm); background: var(--sunken); font: 11.5px/1.55 var(--font-mono); }
.hook-diff span { display: block; min-height: 18px; padding: 0 11px; white-space: pre-wrap; overflow-wrap: anywhere; }
.hook-diff__added { color: var(--success); background: color-mix(in srgb, var(--success) 8%, transparent); }
.hook-diff__removed { color: var(--danger); background: color-mix(in srgb, var(--danger) 8%, transparent); }
.hook-diff__context { color: var(--ink-3); }
</style>
