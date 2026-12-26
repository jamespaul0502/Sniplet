import { createApp } from 'vue';
import '../../styles/apple-tokens.css';
import '../../styles/app.css';
import { initThemeSync } from '../lib/theme';
import EditorView from '../views/EditorView.vue';

initThemeSync();
createApp(EditorView).mount('#app');
