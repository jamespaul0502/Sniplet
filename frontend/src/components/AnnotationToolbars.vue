<script setup lang="ts">
import { computed } from 'vue';
import AppleIcon from './AppleIcon.vue';
import {
  APPLE_PALETTE,
  FONT_SIZE_PRESETS,
  MASK_BRUSH_PRESETS,
  STROKE_PRESETS,
  type PerToolSettings,
} from '../lib/tool-settings';
import type { BrushTipShape, ExportFormat, IconName, ToolKind } from '../types/sniplet';

const props = withDefaults(
  defineProps<{
    activeTool: ToolKind | null;
    subbarOpen: boolean;
    subbarPlacement?: 'below' | 'above';
    toolSettings: PerToolSettings;
    exportFormat: ExportFormat;
    canUndo: boolean;
    canRedo: boolean;
    hasSelection?: boolean;
    busy?: boolean;
    exportDisabled?: boolean;
    showScrollAction?: boolean;
    closeLabel?: string;
    showCloseText?: boolean;
    withOverlayIds?: boolean;
  }>(),
  {
    subbarPlacement: 'below',
    hasSelection: false,
    busy: false,
    exportDisabled: false,
    showScrollAction: false,
    closeLabel: '取消',
    showCloseText: false,
    withOverlayIds: false,
  },
);

const emit = defineEmits<{
  (e: 'tool-click', tool: ToolKind): void;
  (e: 'update-rect', patch: Partial<PerToolSettings['rect']>): void;
  (e: 'update-arrow', patch: Partial<PerToolSettings['arrow']>): void;
  (e: 'update-brush', patch: Partial<PerToolSettings['brush']>): void;
  (e: 'update-text', patch: Partial<PerToolSettings['text']>): void;
  (e: 'update-mosaic', patch: Partial<PerToolSettings['mosaic']>): void;
  (e: 'update-blur', patch: Partial<PerToolSettings['blur']>): void;
  (e: 'update:exportFormat', format: ExportFormat): void;
  (e: 'undo'): void;
  (e: 'redo'): void;
  (e: 'delete-selected'): void;
  (e: 'scroll-capture'): void;
  (e: 'pin'): void;
  (e: 'save'): void;
  (e: 'copy'): void;
  (e: 'close'): void;
}>();

const TOOLS: Array<{ kind: ToolKind; icon: IconName; label: string }> = [
  { kind: 'rect', icon: 'rect', label: '矩形' },
  { kind: 'arrow', icon: 'arrow', label: '箭头' },
  { kind: 'brush', icon: 'brush', label: '画笔' },
  { kind: 'text', icon: 'text', label: '文字' },
  { kind: 'mosaic', icon: 'mosaic', label: '马赛克' },
  { kind: 'blur', icon: 'blur', label: '模糊' },
];

const BRUSH_TIP_SHAPES: Array<{ shape: BrushTipShape; icon: IconName; label: string }> = [
  { shape: 'rect', icon: 'rect', label: '方形笔头' },
  { shape: 'circle', icon: 'circle', label: '圆形笔头' },
  { shape: 'ellipse', icon: 'ellipse', label: '椭圆笔头' },
];

const DOT_CLASSES = ['dot-sm', 'dot-md', 'dot-lg'] as const;

const showSubbar = computed(() => props.subbarOpen && props.activeTool !== null);

const activeColor = computed(() => {
  switch (props.activeTool) {
    case 'rect':
      return props.toolSettings.rect.color;
    case 'arrow':
      return props.toolSettings.arrow.color;
    case 'brush':
      return props.toolSettings.brush.color;
    case 'text':
      return props.toolSettings.text.color;
    default:
      return '';
  }
});

const activeStrokeWidth = computed(() => {
  switch (props.activeTool) {
    case 'rect':
      return props.toolSettings.rect.strokeWidth;
    case 'arrow':
      return props.toolSettings.arrow.strokeWidth;
    case 'brush':
      return props.toolSettings.brush.strokeWidth;
    default:
      return 4;
  }
});

const fontSizeOptions = computed(() => {
  const set = new Set<number>(FONT_SIZE_PRESETS);
  const curr = props.toolSettings.text.fontSize;
  if (Number.isFinite(curr) && curr >= 10) {
    set.add(Math.round(curr));
  }
  return Array.from(set).sort((a, b) => a - b);
});

function onSelectColor(hex: string) {
  switch (props.activeTool) {
    case 'rect':
      emit('update-rect', { color: hex });
      break;
    case 'arrow':
      emit('update-arrow', { color: hex });
      break;
    case 'brush':
      emit('update-brush', { color: hex });
      break;
    case 'text':
      emit('update-text', { color: hex });
      break;
  }
}

function onSelectStrokeWidth(sw: number) {
  switch (props.activeTool) {
    case 'rect':
      emit('update-rect', { strokeWidth: sw });
      break;
    case 'arrow':
      emit('update-arrow', { strokeWidth: sw });
      break;
    case 'brush':
      emit('update-brush', { strokeWidth: sw });
      break;
  }
}

function onFontSizeInput(e: Event) {
  const val = Number((e.target as HTMLSelectElement).value);
  if (Number.isFinite(val)) {
    emit('update-text', { fontSize: Math.round(val) });
  }
}

function onExportFormatInput(e: Event) {
  const val = (e.target as HTMLSelectElement).value as ExportFormat;
  if (val === 'png' || val === 'jpeg' || val === 'bmp') {
    emit('update:exportFormat', val);
  }
}

function onMosaicBlockInput(e: Event) {
  const val = Number((e.target as HTMLInputElement).value);
  if (Number.isFinite(val)) {
    emit('update-mosaic', { blockSize: Math.round(val) });
  }
}

function onBlurRadiusInput(e: Event) {
  const val = Number((e.target as HTMLInputElement).value);
  if (Number.isFinite(val)) {
    emit('update-blur', { radius: Math.round(val) });
  }
}

function isLightColor(hex: string): boolean {
  return hex.toLowerCase() === '#ffffff' || hex.toLowerCase() === '#ffcc00';
}
</script>

<template>
  <div
    class="toolbar-stack"
    :class="{ 'subbar-above': subbarPlacement === 'above' }"
  >
    <!-- Row 1: Sleek icon-first Apple Liquid Glass Primary Dock -->
    <div
      class="toolbar-primary liquid-glass"
      role="toolbar"
      aria-label="标注与导出工具栏"
    >
      <!-- Group 1: 6 drawing tools -->
      <div class="toolbar-group">
        <button
          v-for="tool in TOOLS"
          :key="tool.kind"
          class="toolbar-icon-btn tool-btn"
          :class="{ active: activeTool === tool.kind }"
          :data-tool="tool.kind"
          type="button"
          :disabled="busy"
          :title="tool.label"
          :aria-label="tool.label"
          :aria-pressed="activeTool === tool.kind"
          @click="emit('tool-click', tool.kind)"
        >
          <AppleIcon :name="tool.icon" :size="15" />
        </button>
      </div>

      <span class="toolbar-sep" />

      <!-- Group 2: Undo / Redo / Delete -->
      <div class="toolbar-group">
        <button
          :id="withOverlayIds ? 'btn-undo' : undefined"
          class="toolbar-icon-btn"
          type="button"
          title="撤销 (Ctrl+Z)"
          aria-label="撤销"
          :disabled="busy || !canUndo"
          @click="emit('undo')"
        >
          <AppleIcon name="undo" :size="15" />
        </button>
        <button
          :id="withOverlayIds ? 'btn-redo' : undefined"
          class="toolbar-icon-btn"
          type="button"
          title="重做 (Ctrl+Y)"
          aria-label="重做"
          :disabled="busy || !canRedo"
          @click="emit('redo')"
        >
          <AppleIcon name="redo" :size="15" />
        </button>
        <button
          v-if="hasSelection"
          :id="withOverlayIds ? 'btn-delete-op' : undefined"
          class="toolbar-icon-btn toolbar-close-btn"
          type="button"
          title="删除选中标注 (Delete)"
          aria-label="删除选中标注"
          :disabled="busy"
          @click="emit('delete-selected')"
        >
          <AppleIcon name="trash" :size="15" />
        </button>
      </div>

      <span class="toolbar-sep" />

      <!-- Group 3: Icon-first utility & export actions -->
      <div class="toolbar-group">
        <button
          v-if="showScrollAction"
          id="btn-toolbar-scroll"
          class="toolbar-icon-btn"
          type="button"
          title="滚动长截图"
          aria-label="滚动长截图"
          :disabled="busy || exportDisabled"
          @click="emit('scroll-capture')"
        >
          <AppleIcon name="scroll" :size="15" />
        </button>
        <button
          :id="withOverlayIds ? 'btn-pin' : undefined"
          class="toolbar-icon-btn"
          type="button"
          title="置顶贴图"
          aria-label="置顶贴图"
          :disabled="busy || exportDisabled"
          @click="emit('pin')"
        >
          <AppleIcon name="pin" :size="15" />
        </button>
        <button
          :id="withOverlayIds ? 'btn-save' : undefined"
          class="toolbar-icon-btn"
          type="button"
          title="保存图片"
          aria-label="保存图片"
          :disabled="busy || exportDisabled"
          @click="emit('save')"
        >
          <AppleIcon name="save" :size="15" />
        </button>
        <select
          :id="withOverlayIds ? 'export-format-select' : undefined"
          class="toolbar-format-select"
          :value="exportFormat"
          aria-label="保存格式"
          title="保存格式"
          :disabled="busy"
          @change="onExportFormatInput"
        >
          <option value="png">PNG</option>
          <option value="jpeg">JPG</option>
          <option value="bmp">BMP</option>
        </select>
      </div>

      <span class="toolbar-sep" />

      <div class="toolbar-group">
        <button
          :id="withOverlayIds ? 'btn-copy' : undefined"
          class="btn-copy-cta"
          type="button"
          title="复制到剪贴板 (Enter)"
          :disabled="busy || exportDisabled"
          @click="emit('copy')"
        >
          <AppleIcon name="check" :size="14" :stroke-width="2" />
          <span>复制</span>
        </button>
        <button
          :id="withOverlayIds ? 'btn-cancel' : undefined"
          class="toolbar-icon-btn toolbar-close-btn"
          :class="{ 'toolbar-close-pill': showCloseText }"
          type="button"
          :title="`${closeLabel} (Esc)`"
          :aria-label="closeLabel"
          :disabled="busy"
          @click="emit('close')"
        >
          <AppleIcon name="close" :size="showCloseText ? 14 : 15" />
          <span v-if="showCloseText">{{ closeLabel }}</span>
        </button>
      </div>
    </div>

    <!-- Row 2: Contextual Sub-Bar (shown when a tool is expanded) -->
    <div
      v-if="showSubbar"
      class="toolbar-subbar liquid-glass"
      role="group"
      aria-label="工具属性设置"
    >
      <!-- Rect / Arrow / Brush: 3-dot stroke presets (+ fill toggle for rect) + 8 color dots -->
      <template v-if="activeTool === 'rect' || activeTool === 'arrow' || activeTool === 'brush'">
        <div class="size-dot-group" role="group" aria-label="线宽">
          <button
            v-for="(sw, idx) in STROKE_PRESETS"
            :key="sw"
            class="size-dot-btn"
            :class="{ active: activeStrokeWidth === sw }"
            :data-stroke="sw"
            type="button"
            :disabled="busy"
            :title="`线宽 ${sw}px`"
            :aria-label="`线宽 ${sw}px`"
            @click="onSelectStrokeWidth(sw)"
          >
            <span class="size-dot" :class="DOT_CLASSES[idx]" />
          </button>
        </div>

        <template v-if="activeTool === 'rect'">
          <span class="toolbar-sep" />
          <button
            class="toolbar-icon-btn fill-toggle-btn"
            :class="{ active: toolSettings.rect.filled }"
            data-rect-fill-toggle
            type="button"
            :disabled="busy"
            :title="toolSettings.rect.filled ? '实心矩形（点击切换空心）' : '空心矩形（点击切换实心）'"
            :aria-label="toolSettings.rect.filled ? '实心矩形' : '空心矩形'"
            :aria-pressed="toolSettings.rect.filled"
            @click="emit('update-rect', { filled: !toolSettings.rect.filled })"
          >
            <AppleIcon :name="toolSettings.rect.filled ? 'rect-filled' : 'rect'" :size="15" />
          </button>
        </template>

        <span class="toolbar-sep" />

        <div class="swatch-group" role="group" aria-label="颜色">
          <button
            v-for="c in APPLE_PALETTE"
            :key="c.hex"
            class="color-swatch"
            :class="{
              active: activeColor.toLowerCase() === c.hex.toLowerCase(),
              'is-light-swatch': isLightColor(c.hex),
            }"
            :data-color="c.hex"
            :style="{ background: c.hex }"
            type="button"
            :disabled="busy"
            :title="c.label"
            :aria-label="c.label"
            @click="onSelectColor(c.hex)"
          />
        </div>
      </template>

      <!-- Text: Font size selector + 8 color dots -->
      <template v-else-if="activeTool === 'text'">
        <select
          :id="withOverlayIds ? 'font-size-select' : undefined"
          class="toolbar-format-select"
          :value="toolSettings.text.fontSize"
          aria-label="字号"
          title="文字字号"
          :disabled="busy"
          @change="onFontSizeInput"
        >
          <option v-for="fs in fontSizeOptions" :key="fs" :value="fs">
            {{ fs }}px
          </option>
        </select>

        <span class="toolbar-sep" />

        <div class="swatch-group" role="group" aria-label="颜色">
          <button
            v-for="c in APPLE_PALETTE"
            :key="c.hex"
            class="color-swatch"
            :class="{
              active: activeColor.toLowerCase() === c.hex.toLowerCase(),
              'is-light-swatch': isLightColor(c.hex),
            }"
            :data-color="c.hex"
            :style="{ background: c.hex }"
            type="button"
            :disabled="busy"
            :title="c.label"
            :aria-label="c.label"
            @click="onSelectColor(c.hex)"
          />
        </div>
      </template>

      <!-- Mosaic: 3 brush-tip shapes + 3-dot brush sizes + block intensity slider -->
      <template v-else-if="activeTool === 'mosaic'">
        <div class="shape-group" role="group" aria-label="马赛克笔头形状">
          <button
            v-for="s in BRUSH_TIP_SHAPES"
            :key="s.shape"
            class="shape-btn"
            :class="{ active: toolSettings.mosaic.shape === s.shape }"
            :data-mask-shape="s.shape"
            type="button"
            :disabled="busy"
            :title="s.label"
            :aria-label="s.label"
            :aria-pressed="toolSettings.mosaic.shape === s.shape"
            @click="emit('update-mosaic', { shape: s.shape })"
          >
            <AppleIcon :name="s.icon" :size="14" />
          </button>
        </div>

        <span class="toolbar-sep" />

        <div class="size-dot-group" role="group" aria-label="笔头大小">
          <button
            v-for="(bs, idx) in MASK_BRUSH_PRESETS"
            :key="bs"
            class="size-dot-btn"
            :class="{ active: toolSettings.mosaic.brushSize === bs }"
            :data-brush-size="bs"
            type="button"
            :disabled="busy"
            :title="`笔头大小 ${bs}px`"
            :aria-label="`笔头大小 ${bs}px`"
            @click="emit('update-mosaic', { brushSize: bs })"
          >
            <span class="size-dot" :class="DOT_CLASSES[idx]" />
          </button>
        </div>

        <span class="toolbar-sep" />

        <label class="intensity-control" title="马赛克颗粒大小">
          <span class="intensity-label">颗粒</span>
          <input
            class="intensity-slider"
            type="range"
            min="4"
            max="32"
            step="1"
            :value="toolSettings.mosaic.blockSize"
            :disabled="busy"
            aria-label="马赛克颗粒"
            @input="onMosaicBlockInput"
          />
          <span class="intensity-value">{{ toolSettings.mosaic.blockSize }}px</span>
        </label>
      </template>

      <!-- Blur: 3 brush-tip shapes + 3-dot brush sizes + blur radius slider -->
      <template v-else-if="activeTool === 'blur'">
        <div class="shape-group" role="group" aria-label="模糊笔头形状">
          <button
            v-for="s in BRUSH_TIP_SHAPES"
            :key="s.shape"
            class="shape-btn"
            :class="{ active: toolSettings.blur.shape === s.shape }"
            :data-mask-shape="s.shape"
            type="button"
            :disabled="busy"
            :title="s.label"
            :aria-label="s.label"
            :aria-pressed="toolSettings.blur.shape === s.shape"
            @click="emit('update-blur', { shape: s.shape })"
          >
            <AppleIcon :name="s.icon" :size="14" />
          </button>
        </div>

        <span class="toolbar-sep" />

        <div class="size-dot-group" role="group" aria-label="笔头大小">
          <button
            v-for="(bs, idx) in MASK_BRUSH_PRESETS"
            :key="bs"
            class="size-dot-btn"
            :class="{ active: toolSettings.blur.brushSize === bs }"
            :data-brush-size="bs"
            type="button"
            :disabled="busy"
            :title="`笔头大小 ${bs}px`"
            :aria-label="`笔头大小 ${bs}px`"
            @click="emit('update-blur', { brushSize: bs })"
          >
            <span class="size-dot" :class="DOT_CLASSES[idx]" />
          </button>
        </div>

        <span class="toolbar-sep" />

        <label class="intensity-control" title="模糊强度">
          <span class="intensity-label">模糊度</span>
          <input
            class="intensity-slider"
            type="range"
            min="2"
            max="24"
            step="1"
            :value="toolSettings.blur.radius"
            :disabled="busy"
            aria-label="模糊度"
            @input="onBlurRadiusInput"
          />
          <span class="intensity-value">{{ toolSettings.blur.radius }}</span>
        </label>
      </template>
    </div>
  </div>
</template>
