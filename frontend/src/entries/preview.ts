import { createApp } from 'vue';
import '../../styles/apple-tokens.css';
import '../../styles/app.css';
import { initThemeSync } from '../lib/theme';
import PreviewView from '../views/PreviewView.vue';

initThemeSync();
createApp(PreviewView).mount('#app');
