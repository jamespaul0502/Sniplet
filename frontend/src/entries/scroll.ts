import { createApp } from 'vue';
import '../../styles/apple-tokens.css';
import '../../styles/app.css';
import { initThemeSync } from '../lib/theme';
import ScrollView from '../views/ScrollView.vue';

initThemeSync();
createApp(ScrollView).mount('#app');
