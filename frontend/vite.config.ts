import { resolve } from 'node:path';
import { defineConfig } from 'vite';
import vue from '@vitejs/plugin-vue';

export default defineConfig({
  plugins: [vue()],
  base: './',
  build: {
    outDir: 'dist',
    emptyOutDir: true,
    rollupOptions: {
      input: {
        index: resolve(__dirname, 'index.html'),
        overlay: resolve(__dirname, 'overlay.html'),
        pin: resolve(__dirname, 'pin.html'),
        scroll: resolve(__dirname, 'scroll.html'),
        preview: resolve(__dirname, 'preview.html'),
        trayMenu: resolve(__dirname, 'tray-menu.html'),
      },
    },
  },
});
