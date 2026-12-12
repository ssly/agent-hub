import { createApp, defineAsyncComponent } from 'vue'
import { createPinia } from 'pinia'
import { createI18n } from 'vue-i18n'
import { vAutoResize } from './directives/auto-resize'
import { vTooltip } from './directives/tooltip'
import { platform } from './lib/utils'
import en from './locales/en.json'
import zhCN from './locales/zh-CN.json'
import './assets/theme.css'
import './assets/main.css'

// Tag the root element with the host platform so styles can adapt the window
// chrome (e.g. macOS traffic-light inset on the sidebar header).
document.documentElement.dataset.platform = platform

const savedLocale = localStorage.getItem('ah-locale') || 'zh-CN'

const i18n = createI18n({
  legacy: false,
  locale: savedLocale,
  fallbackLocale: 'en',
  messages: { en, 'zh-CN': zhCN },
})

const isTrayView = new URLSearchParams(window.location.search).get('view') === 'codex-usage'
// The tray window needs a transparent html/body (its scoped styles reset them
// via :global); tag the root element so that reset only applies here and never
// leaks into the main window's bundle.
if (isTrayView) {
  document.documentElement.setAttribute('data-view', 'codex-usage')
}

const rootComponent = isTrayView
  ? defineAsyncComponent(() => import('./components/tray/CodexTrayView.vue'))
  : defineAsyncComponent(() => import('./App.vue'))
const app = createApp(rootComponent)
app.use(createPinia())
app.use(i18n)
app.directive('auto-resize', vAutoResize)
app.directive('tooltip', vTooltip)
app.mount('#app')
