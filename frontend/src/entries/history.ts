import { createApp } from 'vue';
import '../../styles/apple-tokens.css';
import '../../styles/app.css';
import { initThemeSync } from '../lib/theme';
import HistoryView from '../views/HistoryView.vue';

initThemeSync();
createApp(HistoryView).mount('#app');
