// WP4: badge component (#1845). Usage in markdown:
//   <Badge badge="Self-host+Cloud" /> next to the H1 or in feature headings.
// VitePress picks up .vitepress/theme/index.ts automatically.
import DefaultTheme from 'vitepress/theme'
import '@codecora/theme/vitepress/style.css'
import Badge from './components/Badge.vue'

export default {
  extends: DefaultTheme,
  enhanceApp({ app }) {
    app.component('Badge', Badge)
  }
}
