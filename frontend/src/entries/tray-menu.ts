import { createApp } from 'vue';
import '../../styles/apple-tokens.css';
import '../../styles/app.css';
import { initThemeSync } from '../lib/theme';
import TrayMenuView from '../views/TrayMenuView.vue';

initThemeSync();
createApp(TrayMenuView).mount('#app');
