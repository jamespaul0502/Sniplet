<script setup lang="ts">
import { onBeforeUnmount, onMounted, ref } from 'vue';
import AppleIcon from '../components/AppleIcon.vue';
import {
  getSettings,
  hideTrayMenu,
  listenEvent,
  trayMenuAction,
  type TrayMenuAction,
} from '../lib/tauri-bridge';
import type { AppSettings } from '../types/sniplet';

interface TrayMenuRefreshPayload {
  capture_region?: string;
  open_history?: string;
}

const captureRegionShortcut = ref('F1');
const openHistoryShortcut = ref('F2');
const busy = ref(false);

let unlistenRefresh: (() => void) | null = null;
let unlistenSettingsUpdated: (() => void) | null = null;

function applyShortcuts(region?: string | null, history?: string | null) {
  if (typeof region === 'string') {
    captureRegionShortcut.value = region.trim();
  }
  if (typeof history === 'string') {
    openHistoryShortcut.value = history.trim();
  }
}

async function handleAction(action: TrayMenuAction) {
  if (busy.value) return;
  busy.value = true;
  try {
    await trayMenuAction(action);
  } catch (err) {
    console.error('Tray menu action failed:', action, err);
  } finally {
    busy.value = false;
  }
}

function onWindowKeydown(e: KeyboardEvent) {
  if (e.key === 'Escape') {
    e.preventDefault();
    void hideTrayMenu().catch(() => {});
  }
}

onMounted(async () => {
  window.addEventListener('keydown', onWindowKeydown);

  try {
    const settings = await getSettings();
    applyShortcuts(settings.shortcuts?.capture_region, settings.shortcuts?.open_history);
  } catch {
    // Running outside Tauri host
  }

  try {
    unlistenRefresh = await listenEvent<TrayMenuRefreshPayload>(
      'sniplet://tray-menu-refresh',
      (payload) => {
        busy.value = false;
        if (payload) {
          applyShortcuts(payload.capture_region, payload.open_history);
        }
      },
    );
    unlistenSettingsUpdated = await listenEvent<AppSettings>(
      'sniplet://settings-updated',
      (updated) => {
        if (updated?.shortcuts) {
          applyShortcuts(updated.shortcuts.capture_region, updated.shortcuts.open_history);
        }
      },
    );
  } catch {
    // ignore outside Tauri
  }
});

onBeforeUnmount(() => {
  window.removeEventListener('keydown', onWindowKeydown);
  if (unlistenRefresh) {
    unlistenRefresh();
    unlistenRefresh = null;
  }
  if (unlistenSettingsUpdated) {
    unlistenSettingsUpdated();
    unlistenSettingsUpdated = null;
  }
});
</script>

<template>
  <div class="tray-menu-panel liquid-glass" role="menu" aria-label="Sniplet 托盘菜单">
    <button
      id="tray-item-capture"
      class="tray-menu-item"
      role="menuitem"
      type="button"
      :disabled="busy"
      @click="handleAction('capture_region')"
    >
      <span class="tray-menu-item-main">
        <AppleIcon name="crop" :size="15" />
        <span>截图</span>
      </span>
      <kbd v-if="captureRegionShortcut" class="tray-menu-kbd">{{ captureRegionShortcut }}</kbd>
    </button>

    <button
      id="tray-item-history"
      class="tray-menu-item"
      role="menuitem"
      type="button"
      :disabled="busy"
      @click="handleAction('open_history')"
    >
      <span class="tray-menu-item-main">
        <AppleIcon name="fit" :size="15" />
        <span>打开截图历史板</span>
      </span>
      <kbd v-if="openHistoryShortcut" class="tray-menu-kbd">{{ openHistoryShortcut }}</kbd>
    </button>

    <button
      id="tray-item-settings"
      class="tray-menu-item"
      role="menuitem"
      type="button"
      :disabled="busy"
      @click="handleAction('open_settings')"
    >
      <span class="tray-menu-item-main">
        <AppleIcon name="settings" :size="15" />
        <span>设置</span>
      </span>
    </button>

    <div class="tray-menu-sep" role="separator" />

    <button
      id="tray-item-exit"
      class="tray-menu-item danger"
      role="menuitem"
      type="button"
      :disabled="busy"
      @click="handleAction('exit_app')"
    >
      <span class="tray-menu-item-main">
        <AppleIcon name="power" :size="15" />
        <span>退出 Sniplet</span>
      </span>
    </button>
  </div>
</template>
