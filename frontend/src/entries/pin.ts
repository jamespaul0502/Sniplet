import { createApp } from 'vue';
import '../../styles/apple-tokens.css';
import '../../styles/app.css';
import { initThemeSync } from '../lib/theme';
import PinView from '../views/PinView.vue';

initThemeSync();
createApp(PinView).mount('#app');
