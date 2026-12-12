import { compactSessionPreview } from '@/lib/session-display'
import type { AgentSessionState, MonitorAgent, SessionState } from '@/stores/session-monitor'

export type TranslateFn = (key: string, params?: Record<string, unknown>) => string

/** DSH, Pi, omp and opencode install observe-only plugins/extensions rather than command hooks. */
export function isPluginMonitorAgent(agent: MonitorAgent | string | null | undefined): boolean {
  return agent === 'dsh' || agent === 'pi' || agent === 'omp' || agent === 'opencode'
}

export function formatRelativeMonitorTime(updatedAt: number, now: number, t: TranslateFn): string {
  if (!updatedAt) return ''
  const elapsed = Math.max(0, now - updatedAt)
  const minutes = Math.max(1, Math.floor(elapsed / 60_000))
  if (minutes < 60) return t('session_monitor.relative_minutes', { count: minutes })
  const hours = Math.floor(minutes / 60)
  if (hours < 24) return t('session_monitor.relative_hours', { count: hours })
  return t('session_monitor.relative_days', { count: Math.floor(hours / 24) })
}

export function formatExactMonitorTime(updatedAt: number, locale: string): string {
  if (!updatedAt) return ''
  return new Intl.DateTimeFormat(locale === 'en' ? 'en-US' : 'zh-CN', {
    month: '2-digit',
    day: '2-digit',
    hour: '2-digit',
    minute: '2-digit',
    second: '2-digit',
    hour12: false,
  }).format(new Date(updatedAt))
}

export function monitorSessionPreviewText(
  session: AgentSessionState,
  agentLabel: string,
  t: TranslateFn,
): string {
  return compactSessionPreview(session.assistantReply)
    || (session.status === 'waiting'
      ? t('session_monitor.waiting_confirm')
      : session.status === 'running'
        ? t('session_monitor.waiting_reply', { agent: agentLabel })
        : t('session_monitor.no_reply'))
}

export function monitorSessionSourceBadge(
  session: AgentSessionState,
  agentLabel: string,
  t: TranslateFn,
): string {
  if (session.agent === 'codex' && session.source === 'chatgpt') {
    return t('session_monitor.source_chatgpt')
  }
  if (session.agent === 'cursor') {
    if (session.source === 'terminal') return t('session.source_cursor_cli')
    if (session.source === 'cursor') return t('session.source_cursor_app')
  }
  if (session.agent === 'antigravity') {
    if (session.source === 'terminal') return t('session.source_antigravity_cli')
    if (session.source === 'antigravity-ide') return t('session_monitor.source_antigravity_ide')
    if (session.source === 'antigravity') return t('session_monitor.source_antigravity')
  }
  return agentLabel
}

export function monitorSessionBadgeIcon(session: Pick<AgentSessionState, 'agent' | 'source'>): string | undefined {
  return session.agent === 'codex' && session.source === 'chatgpt' ? 'chatgpt' : undefined
}

export function monitorSessionBadgeAgentId(session: Pick<AgentSessionState, 'agent' | 'source'>): string | undefined {
  if (monitorSessionBadgeIcon(session)) return undefined
  return session.agent
}

export function monitorSessionSourceChip(session: AgentSessionState): SessionState['source'] | null {
  if (session.agent === 'codex' && session.source === 'chatgpt') return null
  if (session.agent === 'cursor') return null
  if (session.agent === 'antigravity') return null
  if (session.agent === 'kiro') return null
  if (session.agent === 'dsh') return null
  return session.source ?? null
}

export function monitorSessionSourceLabel(source: SessionState['source'], t: TranslateFn): string {
  if (source === 'chatgpt') return t('session_monitor.source_chatgpt')
  if (source === 'cursor') return t('session_monitor.source_cursor')
  if (source === 'antigravity') return t('session_monitor.source_antigravity')
  if (source === 'antigravity-ide') return t('session_monitor.source_antigravity_ide')
  return t('session_monitor.source_terminal')
}
