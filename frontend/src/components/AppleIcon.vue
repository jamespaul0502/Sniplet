<script lang="ts">
export type { IconName } from '../types/sniplet';
</script>

<script setup lang="ts">
import type { IconName } from '../types/sniplet';

withDefaults(
  defineProps<{
    name: IconName;
    size?: number;
    strokeWidth?: number;
  }>(),
  {
    size: 16,
    strokeWidth: 1.75,
  },
);
</script>

<template>
  <svg
    class="apple-icon"
    :width="size"
    :height="size"
    viewBox="0 0 24 24"
    fill="none"
    stroke="currentColor"
    :stroke-width="strokeWidth"
    stroke-linecap="round"
    stroke-linejoin="round"
    aria-hidden="true"
  >
    <!-- Annotation & Editing -->
    <template v-if="name === 'select'">
      <path d="M5 3.5 18.5 11l-6.1 1.6L10.3 19 5 3.5Z" />
      <path d="m12.8 12.8 4.2 4.2" />
    </template>

    <template v-else-if="name === 'hand'">
      <path d="M18 11V6a2 2 0 0 0-2-2 2 2 0 0 0-2 2" />
      <path d="M14 10V4a2 2 0 0 0-2-2 2 2 0 0 0-2 2v2" />
      <path d="M10 10.5V6a2 2 0 0 0-2-2 2 2 0 0 0-2 2v8" />
      <path d="M18 8a2 2 0 1 1 4 0v6a8 8 0 0 1-8 8h-2c-2.8 0-4.5-.86-5.99-2.34l-3.6-3.6a2 2 0 0 1 2.83-2.82L7 15" />
    </template>

    <template v-else-if="name === 'rect'">
      <rect x="4" y="5" width="16" height="14" rx="2.5" />
    </template>

    <template v-else-if="name === 'rect-filled'">
      <rect x="4" y="5" width="16" height="14" rx="2.5" fill="currentColor" />
    </template>

    <template v-else-if="name === 'circle'">
      <circle cx="12" cy="12" r="7.5" />
    </template>

    <template v-else-if="name === 'ellipse'">
      <ellipse cx="12" cy="12" rx="8.5" ry="5.5" />
    </template>

    <template v-else-if="name === 'arrow'">
      <path d="M6 18 18 6" />
      <path d="M9.5 6H18v8.5" />
    </template>

    <template v-else-if="name === 'brush'">
      <path d="M16.8 3.8a2.1 2.1 0 0 1 3 3L9.4 17.2l-4.2 1.1 1.1-4.2L16.8 3.8Z" />
      <path d="m14.2 6.4 3 3" />
    </template>

    <template v-else-if="name === 'text'">
      <path d="M5 6.5V5h14v1.5" />
      <path d="M12 5v14" />
      <path d="M9 19h6" />
    </template>

    <template v-else-if="name === 'mosaic'">
      <rect x="4" y="4" width="6.5" height="6.5" rx="1" />
      <rect x="13.5" y="4" width="6.5" height="6.5" rx="1" fill="currentColor" stroke="none" />
      <rect x="4" y="13.5" width="6.5" height="6.5" rx="1" fill="currentColor" stroke="none" />
      <rect x="13.5" y="13.5" width="6.5" height="6.5" rx="1" />
    </template>

    <template v-else-if="name === 'blur'">
      <path d="M12 3.5c-3.8 4.7-6 7.8-6 10.7a6 6 0 0 0 12 0c0-2.9-2.2-6-6-10.7Z" />
      <path d="M9.5 14.5a2.5 2.5 0 0 0 2.5 2.5" />
    </template>

    <template v-else-if="name === 'undo'">
      <path d="M8.5 7 4 11.5 8.5 16" />
      <path d="M4.5 11.5H15a4.5 4.5 0 0 1 0 9h-2.5" />
    </template>

    <template v-else-if="name === 'redo'">
      <path d="M15.5 7 20 11.5 15.5 16" />
      <path d="M19.5 11.5H9a4.5 4.5 0 0 0 0 9h2.5" />
    </template>

    <!-- Actions -->
    <template v-else-if="name === 'pin'">
      <path d="m14.5 4.5 5 5-2 2-1.5-.5-3.5 3.5.5 2.5-1.5 1.5-3.5-3.5-4 4" />
      <path d="m11 13-3.5-3.5L9 8l2.5.5L15 5l-.5-1.5" />
    </template>

    <template v-else-if="name === 'save'">
      <path d="M12 4v10.5" />
      <path d="m8 11 4 4 4-4" />
      <path d="M4.5 16v2.5a1.5 1.5 0 0 0 1.5 1.5h12a1.5 1.5 0 0 0 1.5-1.5V16" />
    </template>

    <template v-else-if="name === 'copy'">
      <rect x="8.5" y="8.5" width="11" height="11" rx="2.2" />
      <path d="M15.5 8.5V6.7A2.2 2.2 0 0 0 13.3 4.5H6.7A2.2 2.2 0 0 0 4.5 6.7v6.6a2.2 2.2 0 0 0 2.2 2.2h1.8" />
    </template>

    <template v-else-if="name === 'close'">
      <path d="M6.5 6.5 17.5 17.5" />
      <path d="M17.5 6.5 6.5 17.5" />
    </template>

    <template v-else-if="name === 'trash'">
      <path d="M4.5 6.5h15" />
      <path d="M9.5 4h5" />
      <path d="M6.5 6.5 7.4 18.6a1.8 1.8 0 0 0 1.8 1.6h5.6a1.8 1.8 0 0 0 1.8-1.6l.9-12.1" />
      <path d="M10 10.5v5.5" />
      <path d="M14 10.5v5.5" />
    </template>

    <!-- Capture Modes -->
    <template v-else-if="name === 'crop'">
      <path d="M7 3.5V15a2 2 0 0 0 2 2h11.5" />
      <path d="M3.5 7H15a2 2 0 0 1 2 2v11.5" />
    </template>

    <template v-else-if="name === 'fullscreen'">
      <path d="M4 9V5.5A1.5 1.5 0 0 1 5.5 4H9" />
      <path d="M15 4h3.5A1.5 1.5 0 0 1 20 5.5V9" />
      <path d="M20 15v3.5a1.5 1.5 0 0 1-1.5 1.5H15" />
      <path d="M9 20H5.5A1.5 1.5 0 0 1 4 18.5V15" />
    </template>

    <template v-else-if="name === 'scroll'">
      <rect x="6" y="3.5" width="12" height="17" rx="3" />
      <path d="M12 7.5v9" />
      <path d="m9.5 10 2.5-2.5L14.5 10" />
      <path d="m9.5 14 2.5 2.5 2.5-2.5" />
    </template>

    <!-- System & Navigation -->
    <template v-else-if="name === 'refresh'">
      <path d="M19.5 12a7.5 7.5 0 1 1-2.2-5.3" />
      <path d="M19.5 4.5v3.8h-3.8" />
    </template>

    <template v-else-if="name === 'settings'">
      <circle cx="12" cy="12" r="3" />
      <path d="M19.4 15a1.6 1.6 0 0 0 .3 1.8l.1.1a1.9 1.9 0 0 1-2.7 2.7l-.1-.1a1.6 1.6 0 0 0-1.8-.3 1.6 1.6 0 0 0-1 1.5V21a1.9 1.9 0 0 1-3.8 0v-.2a1.6 1.6 0 0 0-1-1.5 1.6 1.6 0 0 0-1.8.3l-.1.1a1.9 1.9 0 0 1-2.7-2.7l.1-.1a1.6 1.6 0 0 0 .3-1.8 1.6 1.6 0 0 0-1.5-1H3a1.9 1.9 0 0 1 0-3.8h.2a1.6 1.6 0 0 0 1.5-1 1.6 1.6 0 0 0-.3-1.8l-.1-.1a1.9 1.9 0 0 1 2.7-2.7l.1.1a1.6 1.6 0 0 0 1.8.3h.1a1.6 1.6 0 0 0 .9-1.5V3a1.9 1.9 0 0 1 3.8 0v.2a1.6 1.6 0 0 0 1 1.5 1.6 1.6 0 0 0 1.8-.3l.1-.1a1.9 1.9 0 0 1 2.7 2.7l-.1.1a1.6 1.6 0 0 0-.3 1.8v.1a1.6 1.6 0 0 0 1.5.9H21a1.9 1.9 0 0 1 0 3.8h-.2a1.6 1.6 0 0 0-1.4 1.3Z" />
    </template>

    <template v-else-if="name === 'eye'">
      <path d="M2.5 12s3.5-6 9.5-6 9.5 6 9.5 6-3.5 6-9.5 6-9.5-6-9.5-6Z" />
      <circle cx="12" cy="12" r="2.7" />
    </template>

    <template v-else-if="name === 'eye-off'">
      <path d="M3 3l18 18" />
      <path d="M10.6 6.2A9.8 9.8 0 0 1 12 6c6 0 9.5 6 9.5 6a16.8 16.8 0 0 1-3.3 3.9" />
      <path d="M6.4 6.4A16.5 16.5 0 0 0 2.5 12s3.5 6 9.5 6a9.6 9.6 0 0 0 4.3-1" />
    </template>

    <!-- Theme -->
    <template v-else-if="name === 'sun'">
      <circle cx="12" cy="12" r="4" />
      <path d="M12 2.8v2.2" />
      <path d="M12 19v2.2" />
      <path d="M4.8 4.8l1.6 1.6" />
      <path d="M17.6 17.6l1.6 1.6" />
      <path d="M2.8 12H5" />
      <path d="M19 12h2.2" />
      <path d="M4.8 19.2l1.6-1.6" />
      <path d="M17.6 6.4l1.6-1.6" />
    </template>

    <template v-else-if="name === 'moon'">
      <path d="M20 14.5A8 8 0 0 1 9.5 4a8 8 0 1 0 10.5 10.5Z" />
    </template>

    <template v-else-if="name === 'monitor'">
      <rect x="3" y="4.5" width="18" height="12" rx="2.2" />
      <path d="M8.5 20h7" />
      <path d="M12 16.5V20" />
    </template>

    <!-- Window Controls -->
    <template v-else-if="name === 'minimize'">
      <path d="M5.5 12h13" />
    </template>

    <template v-else-if="name === 'maximize'">
      <rect x="5.5" y="5.5" width="13" height="13" rx="2" />
    </template>

    <template v-else-if="name === 'restore'">
      <rect x="5" y="8.5" width="10.5" height="10.5" rx="1.8" />
      <path d="M8.5 8.5V6.8A1.8 1.8 0 0 1 10.3 5h6.9A1.8 1.8 0 0 1 19 6.8v6.9a1.8 1.8 0 0 1-1.8 1.8h-1.7" />
    </template>

    <!-- Lightbox & Utility -->
    <template v-else-if="name === 'zoom-in'">
      <circle cx="11" cy="11" r="6.5" />
      <path d="m16 16 4 4" />
      <path d="M11 8.2v5.6" />
      <path d="M8.2 11h5.6" />
    </template>

    <template v-else-if="name === 'zoom-out'">
      <circle cx="11" cy="11" r="6.5" />
      <path d="m16 16 4 4" />
      <path d="M8.2 11h5.6" />
    </template>

    <template v-else-if="name === 'fit'">
      <path d="M4.5 9V6.5a2 2 0 0 1 2-2H9" />
      <path d="M15 4.5h2.5a2 2 0 0 1 2 2V9" />
      <path d="M19.5 15v2.5a2 2 0 0 1-2 2H15" />
      <path d="M9 19.5H6.5a2 2 0 0 1-2-2V15" />
      <rect x="9" y="9" width="6" height="6" rx="1" />
    </template>

    <template v-else-if="name === 'chevron-left'">
      <path d="m15 6-6 6 6 6" />
    </template>

    <template v-else-if="name === 'chevron-right'">
      <path d="m9 6 6 6-6 6" />
    </template>

    <template v-else-if="name === 'check'">
      <path d="m5 12.5 4.5 4.5L19 7.5" />
    </template>

    <template v-else-if="name === 'folder'">
      <path d="M3.5 7.5A2 2 0 0 1 5.5 5.5h4.2l2 2.2h6.8a2 2 0 0 1 2 2v7.8a2 2 0 0 1-2 2h-13a2 2 0 0 1-2-2v-10Z" />
    </template>

    <template v-else-if="name === 'keyboard'">
      <rect x="3" y="6" width="18" height="12" rx="2.5" />
      <path d="M7 10h.01" />
      <path d="M10.3 10h.01" />
      <path d="M13.7 10h.01" />
      <path d="M17 10h.01" />
      <path d="M8.5 14h7" />
    </template>

    <template v-else-if="name === 'power'">
      <path d="M12 3.5v8" />
      <path d="M6.8 6.8a7.5 7.5 0 1 0 10.4 0" />
    </template>
  </svg>
</template>

<style scoped>
.apple-icon {
  display: inline-block;
  flex-shrink: 0;
  vertical-align: middle;
}
</style>
