import { ref } from 'vue'
import { defineStore } from 'pinia'
import * as api from '@/lib/api'

// 后端 QwenPluginView 为 camelCase 序列化。
export interface QwenPlugin {
  id: string
  name: string
  version: string
  description: string
  mcpServerCount: number
  skillCount: number
  commandCount: number
  agentCount: number
  installPath: string
}

// Qwen Code 扩展只读列表：只存在用户级（~/.qwen/extensions），
// 项目目录范围不加载。
export const useQwenPluginsStore = defineStore('qwen-plugins', () => {
  const plugins = ref<QwenPlugin[]>([])
  const loading = ref(false)
  const error = ref('')

  let generation = 0
  async function loadPlugins() {
    const request = ++generation
    loading.value = true
    error.value = ''
    try {
      const rows = await api.getQwenPlugins()
      if (request === generation) plugins.value = rows
    } catch (e: any) {
      if (request !== generation) return
      error.value = String(e?.message || e)
      plugins.value = []
    } finally {
      if (request === generation) loading.value = false
    }
  }

  function clear() {
    generation++
    plugins.value = []
    error.value = ''
    loading.value = false
  }

  return {
    plugins,
    loading,
    error,
    loadPlugins,
    clear,
  }
})
