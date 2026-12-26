<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, ref, watch } from 'vue';
import AppleIcon from './AppleIcon.vue';
import {
  HOTKEY_ACTION_LABELS,
  createDefaultSettings,
  keyboardEventToHotkeyString,
  normalizeThemeMode,
  validateSettingsDraft,
} from '../lib/settings-model';
import { applyThemeMode } from '../lib/theme';
import {
  getLifecycleState,
  getSettings,
  pickDirectory,
  resetSettings,
  updateSettings,
} from '../lib/tauri-bridge';
import type {
  ActionHotkeyStatus,
  AppSettings,
  HotkeyActionKey,
  IconName,
  TauriErrorLike,
  ThemeMode,
  UpdateSettingsResponse,
} from '../types/sniplet';

const THEME_OPTIONS: Array<{ mode: ThemeMode; label: string; icon: IconName }> = [
  { mode: 'system', label: '跟随系统', icon: 'monitor' },
  { mode: 'light', label: '浅色', icon: 'sun' },
  { mode: 'dark', label: '深色', icon: 'moon' },
];

const VISIBLE_HOTKEY_ACTIONS: readonly HotkeyActionKey[] = ['capture_region', 'open_history'];

const VISIBLE_HOTKEY_LABELS: Partial<Record<HotkeyActionKey, string>> = {
  capture_region: '截图',
  open_history: '打开截图历史板',
};

const props = defineProps<{
  open: boolean;
}>();

const emit = defineEmits<{
  (e: 'close'): void;
  (e: 'saved', response: UpdateSettingsResponse): void;
}>();

const draft = ref<AppSettings>(createDefaultSettings());
const savedSnapshot = ref<AppSettings | null>(null);
const loading = ref(false);
const saving = ref(false);
const recordingAction = ref<HotkeyActionKey | null>(null);
const recorderHint = ref('');
const errorMessage = ref('');
const warningMessage = ref('');
const successMessage = ref('');
const hotkeyStatuses = ref<Record<string, ActionHotkeyStatus>>({});

function cloneSettings(s: AppSettings): AppSettings {
  return {
    ...s,
    theme: normalizeThemeMode(s.theme),
    shortcuts: { ...s.shortcuts },
  };
}

function formatError(err: unknown): string {
  const e = err as TauriErrorLike | undefined;
  return e?.message || String(err);
}

function applyResponseStatuses(resp: UpdateSettingsResponse) {
  const next: Record<string, ActionHotkeyStatus> = {};
  for (const st of resp.hotkey_statuses || []) {
    next[st.action] = st;
  }
  hotkeyStatuses.value = next;

  const warningParts: string[] = [];
  if (resp.warning) warningParts.push(resp.warning);
  if (Array.isArray(resp.warnings)) {
    for (const w of resp.warnings) {
      if (w) warningParts.push(w);
    }
  }
  for (const st of resp.hotkey_statuses || []) {
    if (!st.registered && st.shortcut) {
      const label = HOTKEY_ACTION_LABELS[st.action as HotkeyActionKey] || st.action;
      warningParts.push(`${label} (${st.shortcut}) 注册失败${st.error ? `: ${st.error}` : ''}`);
    }
  }
  warningMessage.value = Array.from(new Set(warningParts)).join('；');
}

async function loadSettings() {
  loading.value = true;
  errorMessage.value = '';
  warningMessage.value = '';
  successMessage.value = '';
  recorderHint.value = '';
  recordingAction.value = null;

  try {
    const loaded = await getSettings();
    const cloned = cloneSettings(loaded);
    draft.value = cloned;
    savedSnapshot.value = cloneSettings(cloned);
    applyThemeMode(cloned.theme);
  } catch {
    const defaults = createDefaultSettings();
    draft.value = defaults;
    savedSnapshot.value = cloneSettings(defaults);
  }

  try {
    const life = await getLifecycleState();
    const regionShortcut = draft.value.shortcuts.capture_region?.trim() || '';
    if (regionShortcut) {
      hotkeyStatuses.value = {
        capture_region: {
          action: 'capture_region',
          shortcut: regionShortcut,
          registered: life.hotkey_registered,
          error: life.hotkey_error ?? null,
        },
      };
    } else {
      hotkeyStatuses.value = {};
    }
  } catch {
    hotkeyStatuses.value = {};
  } finally {
    loading.value = false;
  }
}

watch(
  () => props.open,
  (isOpen) => {
    if (isOpen) {
      void loadSettings();
    } else {
      recordingAction.value = null;
    }
  },
  { immediate: true },
);

async function selectThemeMode(mode: ThemeMode) {
  const previous = draft.value.theme;
  draft.value.theme = mode;
  applyThemeMode(mode);
  errorMessage.value = '';

  const base = savedSnapshot.value ? cloneSettings(savedSnapshot.value) : cloneSettings(draft.value);
  base.theme = mode;
  try {
    const resp = await updateSettings(base);
    savedSnapshot.value = cloneSettings(resp.settings);
    draft.value.theme = normalizeThemeMode(resp.settings.theme);
    applyThemeMode(draft.value.theme);
    emit('saved', resp);
  } catch (err) {
    draft.value.theme = previous;
    applyThemeMode(previous);
    errorMessage.value = `切换主题失败: ${formatError(err)}`;
  }
}

function startRecording(action: HotkeyActionKey) {
  recordingAction.value = action;
  recorderHint.value = '';
  errorMessage.value = '';
}

function stopRecording(action: HotkeyActionKey) {
  if (recordingAction.value === action) {
    recordingAction.value = null;
    recorderHint.value = '';
  }
}

function applyRecordedHotkey(action: HotkeyActionKey, hotkey: string) {
  draft.value.shortcuts[action] = hotkey;
  recordingAction.value = null;
  recorderHint.value = '';
  delete hotkeyStatuses.value[action];
}

function onRecorderKeydown(e: KeyboardEvent, action: HotkeyActionKey) {
  if (recordingAction.value !== action) return;
  e.preventDefault();
  e.stopPropagation();

  if (e.key === 'Escape' && !e.ctrlKey && !e.shiftKey && !e.altKey && !e.metaKey) {
    stopRecording(action);
    return;
  }

  if (e.key === 'Backspace' && !e.ctrlKey && !e.shiftKey && !e.altKey && !e.metaKey) {
    applyRecordedHotkey(action, '');
    return;
  }

  const parsed = keyboardEventToHotkeyString(e);
  if (parsed) {
    applyRecordedHotkey(action, parsed);
    return;
  }

  if (
    e.key !== 'Control' &&
    e.key !== 'Shift' &&
    e.key !== 'Alt' &&
    e.key !== 'Meta' &&
    e.key !== 'PrintScreen' &&
    e.code !== 'PrintScreen'
  ) {
    recorderHint.value = '请配合 Ctrl / Shift / Alt / Win 组合，或直接按 F1-F24 / PrintScreen';
  }
}

function onRecorderKeyup(e: KeyboardEvent, action: HotkeyActionKey) {
  if (recordingAction.value !== action) return;
  e.preventDefault();
  e.stopPropagation();

  if (e.key === 'PrintScreen' || e.code === 'PrintScreen') {
    const parsed = keyboardEventToHotkeyString(e);
    if (parsed) {
      applyRecordedHotkey(action, parsed);
    }
  }
}

function clearShortcut(action: HotkeyActionKey) {
  draft.value.shortcuts[action] = '';
  if (recordingAction.value === action) {
    recordingAction.value = null;
  }
  recorderHint.value = '';
  delete hotkeyStatuses.value[action];
}

function shortcutBadge(action: HotkeyActionKey): { text: string; cls: string } {
  const val = draft.value.shortcuts[action]?.trim() || '';
  if (!val) {
    return { text: '未绑定', cls: 'settings-badge muted' };
  }
  const st = hotkeyStatuses.value[action];
  if (!st) {
    return { text: '已配置', cls: 'settings-badge muted' };
  }
  if (st.registered) {
    return { text: '已注册', cls: 'settings-badge ok' };
  }
  return {
    text: st.error ? `冲突 (${st.error})` : '注册失败',
    cls: 'settings-badge warn',
  };
}

async function browseDirectory(field: 'default_save_dir' | 'history_dir') {
  errorMessage.value = '';
  try {
    const picked = await pickDirectory(draft.value[field] || null);
    if (picked) {
      draft.value[field] = picked;
    }
  } catch (err) {
    errorMessage.value = `选择目录失败: ${formatError(err)}`;
  }
}

async function handleSave() {
  if (saving.value) return;
  errorMessage.value = '';
  warningMessage.value = '';
  successMessage.value = '';

  const validationError = validateSettingsDraft(draft.value);
  if (validationError) {
    errorMessage.value = validationError;
    return;
  }

  saving.value = true;
  try {
    const resp = await updateSettings(cloneSettings(draft.value));
    const saved = cloneSettings(resp.settings);
    draft.value = saved;
    savedSnapshot.value = cloneSettings(saved);
    applyThemeMode(saved.theme);
    applyResponseStatuses(resp);
    successMessage.value = warningMessage.value ? '设置已保存（部分快捷键存在冲突）' : '设置已保存并生效';
    emit('saved', resp);
  } catch (err) {
    errorMessage.value = `保存设置失败: ${formatError(err)}`;
  } finally {
    saving.value = false;
  }
}

async function handleReset() {
  if (saving.value) return;
  errorMessage.value = '';
  warningMessage.value = '';
  successMessage.value = '';

  saving.value = true;
  try {
    const resp = await resetSettings();
    const saved = cloneSettings(resp.settings);
    draft.value = saved;
    savedSnapshot.value = cloneSettings(saved);
    applyThemeMode(saved.theme);
    applyResponseStatuses(resp);
    successMessage.value = '已恢复默认设置';
    emit('saved', resp);
  } catch (err) {
    errorMessage.value = `恢复默认设置失败: ${formatError(err)}`;
  } finally {
    saving.value = false;
  }
}

function handleClose() {
  recordingAction.value = null;
  emit('close');
}

const jpegQualityDisabled = computed(() => draft.value.default_export_format !== 'jpeg');

function onWindowKeydown(e: KeyboardEvent) {
  if (!props.open) return;
  if (e.key === 'Escape' && !recordingAction.value) {
    e.preventDefault();
    handleClose();
  }
}

onMounted(() => {
  window.addEventListener('keydown', onWindowKeydown);
});

onBeforeUnmount(() => {
  window.removeEventListener('keydown', onWindowKeydown);
});
</script>

<template>
  <div
    v-if="open"
    id="settings-backdrop"
    class="settings-backdrop"
    role="dialog"
    aria-modal="true"
    aria-labelledby="settings-modal-title"
    @click.self="handleClose"
  >
    <div class="settings-modal">
      <header class="settings-header">
        <div>
          <h2 id="settings-modal-title" class="settings-title">偏好设置</h2>
          <p class="settings-subtitle">自定义外观主题、全局快捷键、存储路径与截图行为</p>
        </div>
        <button
          id="btn-settings-close-top"
          class="btn btn-sm btn-icon btn-ghost"
          type="button"
          title="关闭设置 (Esc)"
          aria-label="关闭设置"
          @click="handleClose"
        >
          <AppleIcon name="close" :size="15" />
        </button>
      </header>

      <div class="settings-body">
        <div v-if="loading" class="settings-loading">正在读取设置...</div>

        <template v-else>
          <!-- Group 1: Appearance Theme -->
          <div class="settings-group">
            <div class="settings-group-header">
              <h3 class="settings-section-title">外观主题</h3>
            </div>
            <section class="settings-section">
              <div class="settings-rows">
                <div class="settings-row">
                  <span class="settings-label">界面外观</span>
                  <div class="settings-inline-ctrl">
                    <div
                      id="theme-segmented-control"
                      class="segmented-control"
                      role="radiogroup"
                      aria-label="外观主题"
                    >
                      <button
                        v-for="opt in THEME_OPTIONS"
                        :key="opt.mode"
                        :id="`btn-theme-${opt.mode}`"
                        class="segment-btn"
                        :class="{ active: draft.theme === opt.mode }"
                        role="radio"
                        :aria-checked="draft.theme === opt.mode"
                        type="button"
                        @click="selectThemeMode(opt.mode)"
                      >
                        <AppleIcon :name="opt.icon" :size="14" />
                        <span>{{ opt.label }}</span>
                      </button>
                    </div>
                  </div>
                </div>
              </div>
            </section>
          </div>

          <!-- Group 2: Global Shortcuts -->
          <div class="settings-group">
            <div class="settings-group-header">
              <h3 class="settings-section-title">全局快捷键</h3>
            </div>
            <p class="settings-hint">
              点击输入框后按下组合键即可录制（支持 PrintScreen、F1-F24 或 Ctrl/Shift/Alt/Win 组合）；清空后即解绑。
            </p>
            <section class="settings-section">
              <div v-if="recorderHint" class="settings-inline-hint">{{ recorderHint }}</div>

              <div class="settings-rows">
                <div v-for="action in VISIBLE_HOTKEY_ACTIONS" :key="action" class="settings-row">
                  <label :for="`shortcut-${action}`" class="settings-label">
                    {{ VISIBLE_HOTKEY_LABELS[action] || HOTKEY_ACTION_LABELS[action] }}
                  </label>
                  <div class="settings-shortcut-ctrl">
                    <input
                      :id="`shortcut-${action}`"
                      class="settings-input shortcut-recorder"
                      :class="{ recording: recordingAction === action }"
                      type="text"
                      readonly
                      :value="
                        recordingAction === action
                          ? '请按下快捷键...'
                          : draft.shortcuts[action] || '未绑定'
                      "
                      @focus="startRecording(action)"
                      @click="startRecording(action)"
                      @blur="stopRecording(action)"
                      @keydown="onRecorderKeydown($event, action)"
                      @keyup="onRecorderKeyup($event, action)"
                    />
                    <button
                      :id="`btn-clear-${action}`"
                      class="btn btn-sm"
                      type="button"
                      @click="clearShortcut(action)"
                    >
                      清空
                    </button>
                    <span :class="shortcutBadge(action).cls">
                      {{ shortcutBadge(action).text }}
                    </span>
                  </div>
                </div>
              </div>
            </section>
          </div>

          <!-- Group 3: Storage & Startup -->
          <div class="settings-group">
            <div class="settings-group-header">
              <h3 class="settings-section-title">存储路径与系统启动</h3>
            </div>
            <section class="settings-section">
              <div class="settings-rows">
                <div class="settings-row">
                  <label for="input-default-save-dir" class="settings-label">默认图片保存目录</label>
                  <div class="settings-path-ctrl">
                    <input
                      id="input-default-save-dir"
                      v-model="draft.default_save_dir"
                      class="settings-input"
                      type="text"
                      placeholder="默认：图片\Sniplet"
                    />
                    <button
                      id="btn-browse-save-dir"
                      class="btn btn-sm"
                      type="button"
                      @click="browseDirectory('default_save_dir')"
                    >
                      <AppleIcon name="folder" :size="14" />
                      <span>浏览...</span>
                    </button>
                  </div>
                </div>

                <div class="settings-row">
                  <label for="input-history-dir" class="settings-label">历史记录本地目录</label>
                  <div class="settings-path-ctrl">
                    <input
                      id="input-history-dir"
                      v-model="draft.history_dir"
                      class="settings-input"
                      type="text"
                      placeholder="默认：LocalAppData\Sniplet\history"
                    />
                    <button
                      id="btn-browse-history-dir"
                      class="btn btn-sm"
                      type="button"
                      @click="browseDirectory('history_dir')"
                    >
                      <AppleIcon name="folder" :size="14" />
                      <span>浏览...</span>
                    </button>
                  </div>
                </div>

                <div class="settings-row">
                  <span class="settings-label">开机自启动</span>
                  <label class="settings-checkbox-label">
                    <input
                      id="chk-launch-at-startup"
                      v-model="draft.launch_at_startup"
                      type="checkbox"
                    />
                    <span>登录 Windows 时自动启动 Sniplet 并驻留托盘</span>
                  </label>
                </div>
              </div>
            </section>
          </div>

          <!-- Group 4: Capture & Export Preferences -->
          <div class="settings-group">
            <div class="settings-group-header">
              <h3 class="settings-section-title">截图与导出偏好</h3>
            </div>
            <section class="settings-section">
              <div class="settings-rows">
                <div class="settings-row">
                  <label for="select-export-format" class="settings-label">默认保存格式</label>
                  <div class="settings-inline-ctrl">
                    <select
                      id="select-export-format"
                      v-model="draft.default_export_format"
                      class="settings-select"
                    >
                      <option value="png">PNG（无损）</option>
                      <option value="jpeg">JPEG（压缩）</option>
                      <option value="bmp">BMP</option>
                    </select>
                  </div>
                </div>

                <div class="settings-row">
                  <label for="input-jpeg-quality" class="settings-label">JPEG 压缩质量 (50–100)</label>
                  <div class="settings-inline-ctrl">
                    <input
                      id="range-jpeg-quality"
                      v-model.number="draft.jpeg_quality"
                      class="settings-range"
                      type="range"
                      min="50"
                      max="100"
                      :disabled="jpegQualityDisabled"
                    />
                    <input
                      id="input-jpeg-quality"
                      v-model.number="draft.jpeg_quality"
                      class="settings-input settings-num"
                      type="number"
                      min="50"
                      max="100"
                      :disabled="jpegQualityDisabled"
                    />
                  </div>
                </div>

                <div class="settings-row">
                  <span class="settings-label">快速保存</span>
                  <label class="settings-checkbox-label">
                    <input
                      id="chk-quick-save"
                      v-model="draft.quick_save_without_dialog"
                      type="checkbox"
                    />
                    <span>点击“保存”直接保存到默认目录（不弹出文件对话窗）</span>
                  </label>
                </div>

                <div class="settings-row">
                  <span class="settings-label">截图时隐藏主窗口</span>
                  <label class="settings-checkbox-label">
                    <input
                      id="chk-hide-main"
                      v-model="draft.hide_main_on_capture"
                      type="checkbox"
                    />
                    <span>触发区域或全屏截图前自动隐藏主窗口</span>
                  </label>
                </div>

                <div class="settings-row">
                  <label for="input-history-max" class="settings-label">历史记录上限 (10–200)</label>
                  <div class="settings-inline-ctrl">
                    <input
                      id="input-history-max"
                      v-model.number="draft.history_max_items"
                      class="settings-input settings-num"
                      type="number"
                      min="10"
                      max="200"
                    />
                    <span class="settings-unit">条</span>
                  </div>
                </div>

                <div class="settings-row">
                  <label for="input-pin-opacity" class="settings-label">贴图默认不透明度 (30–100%)</label>
                  <div class="settings-inline-ctrl">
                    <input
                      id="range-pin-opacity"
                      v-model.number="draft.pin_default_opacity"
                      class="settings-range"
                      type="range"
                      min="30"
                      max="100"
                    />
                    <input
                      id="input-pin-opacity"
                      v-model.number="draft.pin_default_opacity"
                      class="settings-input settings-num"
                      type="number"
                      min="30"
                      max="100"
                    />
                    <span class="settings-unit">%</span>
                  </div>
                </div>

                <div class="settings-row">
                  <label for="input-scroll-delay" class="settings-label">滚动截图帧间隔 (100–1000 ms)</label>
                  <div class="settings-inline-ctrl">
                    <input
                      id="input-scroll-delay"
                      v-model.number="draft.scroll_frame_delay_ms"
                      class="settings-input settings-num"
                      type="number"
                      min="100"
                      max="1000"
                      step="10"
                    />
                    <span class="settings-unit">ms</span>
                  </div>
                </div>

                <div class="settings-row">
                  <label for="input-scroll-frames" class="settings-label">滚动截图最大帧数 (5–100)</label>
                  <div class="settings-inline-ctrl">
                    <input
                      id="input-scroll-frames"
                      v-model.number="draft.scroll_max_frames"
                      class="settings-input settings-num"
                      type="number"
                      min="5"
                      max="100"
                    />
                    <span class="settings-unit">帧</span>
                  </div>
                </div>
              </div>
            </section>
          </div>
        </template>
      </div>

      <div v-if="errorMessage" class="settings-alert error" role="alert">{{ errorMessage }}</div>
      <div v-else-if="warningMessage" class="settings-alert warn" role="status">{{ warningMessage }}</div>
      <div v-else-if="successMessage" class="settings-alert ok" role="status">{{ successMessage }}</div>

      <footer class="settings-footer">
        <button
          id="btn-settings-reset"
          class="btn"
          type="button"
          :disabled="saving || loading"
          @click="handleReset"
        >
          恢复默认
        </button>
        <div class="settings-footer-right">
          <button id="btn-settings-cancel" class="btn" type="button" @click="handleClose">
            取消
          </button>
          <button
            id="btn-settings-save"
            class="btn btn-primary btn-pill"
            type="button"
            :disabled="saving || loading"
            @click="handleSave"
          >
            <AppleIcon name="check" :size="14" />
            <span>{{ saving ? '保存中...' : '保存设置' }}</span>
          </button>
        </div>
      </footer>
    </div>
  </div>
</template>
