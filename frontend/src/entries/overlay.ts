import { createApp } from 'vue';
import '../../styles/apple-tokens.css';
import '../../styles/app.css';
import { initThemeSync } from '../lib/theme';
import OverlayView from '../views/OverlayView.vue';

initThemeSync();
createApp(OverlayView).mount('#app');
