<script setup lang="ts">
import { onBeforeUnmount, onMounted, ref } from 'vue';
import { RouterLink } from 'vue-router';
import { getCurrentWindow } from '@tauri-apps/api/window';
import logoUrl from '@/assets/vesper-icon.png';

type ResizeDirection =
  | 'East'
  | 'North'
  | 'NorthEast'
  | 'NorthWest'
  | 'South'
  | 'SouthEast'
  | 'SouthWest'
  | 'West';

const win = getCurrentWindow();
const maximized = ref(false);
const fullscreen = ref(false);
// index.html classifies the platform before Vue mounts. macOS keeps the
// familiar traffic lights on the left (logo on the right); Windows/Linux use
// the logo on the left and the window buttons on the right.
const isMac = document.documentElement.classList.contains('platform-macos');

const resizeZones: Array<{ direction: ResizeDirection; area: string }> = [
  { direction: 'North', area: 'north' },
  { direction: 'South', area: 'south' },
  { direction: 'East', area: 'east' },
  { direction: 'West', area: 'west' },
  { direction: 'NorthEast', area: 'north-east' },
  { direction: 'NorthWest', area: 'north-west' },
  { direction: 'SouthEast', area: 'south-east' },
  { direction: 'SouthWest', area: 'south-west' },
];

let unlistenResize: (() => void) | null = null;

function setFullscreenClass(full: boolean): void {
  document.documentElement.classList.toggle('wc-fullscreen', full);
}

async function syncWindowState(): Promise<void> {
  try {
    const [max, full] = await Promise.all([win.isMaximized(), win.isFullscreen()]);
    maximized.value = max;
    fullscreen.value = full;
    setFullscreenClass(full);
  } catch {
    /* ignore outside Tauri */
  }
}

async function minimizeWindow(): Promise<void> {
  try {
    await win.minimize();
  } catch {
    /* ignore */
  }
}

async function toggleMaximizeWindow(): Promise<void> {
  try {
    await win.toggleMaximize();
    await syncWindowState();
  } catch {
    /* ignore */
  }
}

async function closeWindow(): Promise<void> {
  try {
    await win.close();
  } catch {
    /* ignore */
  }
}

function startResize(direction: ResizeDirection): void {
  if (maximized.value || fullscreen.value) return;
  void win.startResizeDragging(direction).catch(() => {});
}

onMounted(async () => {
  setFullscreenClass(fullscreen.value);
  await syncWindowState();
  try {
    unlistenResize = await win.onResized(() => {
      void syncWindowState();
    });
  } catch {
    /* ignore outside Tauri */
  }
});

onBeforeUnmount(() => {
  unlistenResize?.();
  unlistenResize = null;
  document.documentElement.classList.remove('wc-fullscreen');
});
</script>

<template>
  <div
    class="window-chrome"
    :class="{ 'is-maximized': maximized, 'is-fullscreen': fullscreen, 'is-mac': isMac }"
  >
    <div
      v-for="zone in resizeZones"
      :key="zone.direction"
      class="resize-zone"
      :class="zone.area"
      aria-hidden="true"
      @pointerdown.prevent.stop="startResize(zone.direction)"
    />

    <RouterLink to="/" class="wc-brand" title="Vesper — на главную" aria-label="Vesper — на главную">
      <img class="wc-logo" :src="logoUrl" width="20" height="20" alt="" aria-hidden="true" draggable="false" />
      <span class="wc-brand-name">Vesper</span>
    </RouterLink>

    <div class="wc-controls" :class="{ mac: isMac }" role="group" aria-label="Управление окном">
      <template v-if="isMac">
        <button
          type="button"
          class="wc-btn mac close"
          aria-label="Закрыть окно"
          title="Закрыть"
          @click="closeWindow"
        >
          <svg width="8" height="8" viewBox="0 0 12 12" aria-hidden="true">
            <path d="M3 3l6 6M9 3l-6 6" />
          </svg>
        </button>
        <button
          type="button"
          class="wc-btn mac min"
          aria-label="Свернуть окно"
          title="Свернуть"
          @click="minimizeWindow"
        >
          <svg width="8" height="8" viewBox="0 0 12 12" aria-hidden="true">
            <path d="M2.5 6h7" />
          </svg>
        </button>
        <button
          type="button"
          class="wc-btn mac max"
          :aria-label="maximized ? 'Восстановить окно' : 'Развернуть окно'"
          :title="maximized ? 'Восстановить' : 'Развернуть'"
          @click="toggleMaximizeWindow"
        >
          <svg v-if="!maximized" width="8" height="8" viewBox="0 0 12 12" aria-hidden="true">
            <rect x="2.75" y="2.75" width="6.5" height="6.5" rx="0.6" />
          </svg>
          <svg v-else width="8" height="8" viewBox="0 0 12 12" aria-hidden="true">
            <path d="M4.5 3.25h4.25V7.5" />
            <rect x="3.25" y="4.5" width="4.25" height="4.25" rx="0.6" />
          </svg>
        </button>
      </template>
      <template v-else>
        <button
          type="button"
          class="wc-btn win"
          aria-label="Свернуть окно"
          title="Свернуть"
          @click="minimizeWindow"
        >
          <svg width="12" height="12" viewBox="0 0 12 12" aria-hidden="true">
            <path d="M2.5 6h7" />
          </svg>
        </button>
        <button
          type="button"
          class="wc-btn win"
          :aria-label="maximized ? 'Восстановить окно' : 'Развернуть окно'"
          :title="maximized ? 'Восстановить' : 'Развернуть'"
          @click="toggleMaximizeWindow"
        >
          <svg v-if="!maximized" width="12" height="12" viewBox="0 0 12 12" aria-hidden="true">
            <rect x="2.75" y="2.75" width="6.5" height="6.5" rx="0.6" />
          </svg>
          <svg v-else width="12" height="12" viewBox="0 0 12 12" aria-hidden="true">
            <path d="M4.5 3.25h4.25V7.5" />
            <rect x="3.25" y="4.5" width="4.25" height="4.25" rx="0.6" />
          </svg>
        </button>
        <button
          type="button"
          class="wc-btn win close"
          aria-label="Закрыть окно"
          title="Закрыть"
          @click="closeWindow"
        >
          <svg width="12" height="12" viewBox="0 0 12 12" aria-hidden="true">
            <path d="M3 3l6 6M9 3l-6 6" />
          </svg>
        </button>
      </template>
    </div>
  </div>
</template>

<style scoped lang="scss">
.window-chrome {
  position: fixed;
  inset: 0;
  z-index: 650;
  pointer-events: none;
  user-select: none;
  -webkit-user-select: none;
}
.window-chrome.is-fullscreen {
  display: none;
}
/* Title-bar items float directly over the app content (there is no separate
   bar strip): macOS traffic lights at top-left, logo at top-right; Windows and
   Linux place the logo at top-left and the caption buttons at top-right. */
.wc-brand {
  position: absolute;
  top: 0;
  left: 12px;
  z-index: 5;
  height: 40px;
  display: inline-flex;
  align-items: center;
  gap: 7px;
  padding: 0 6px;
  color: #f0f0f6;
  font-size: 12.5px;
  font-weight: 650;
  letter-spacing: -0.005em;
  text-decoration: none;
  background: transparent;
  pointer-events: auto;
  transition: color 0.15s ease;
}
.wc-brand:hover {
  background: transparent;
  color: #fff;
}
.wc-logo {
  display: block;
  width: 20px;
  height: 20px;
  flex: none;
}
.wc-brand-name {
  line-height: 1;
}
:global(html.platform-macos .wc-brand) {
  left: auto;
  right: 16px;
}
.wc-controls {
  position: absolute;
  top: 0;
  right: 0;
  z-index: 5;
  display: flex;
  align-items: center;
  gap: 2px;
  height: 40px;
  /* Keep the caption buttons off the window edge and clear of the rounded
     corners; 12px matches --wc-right-inset accounting. */
  padding: 0 12px 0 8px;
  pointer-events: none;
}
:global(html.platform-macos .wc-controls) {
  right: auto;
  left: 0;
  /* Traffic lights: 8px container padding + 4px button margin = 12px edge gap. */
  padding: 0 6px 0 8px;
}
/* On the home screen the overlay items align vertically with the home menu
   row so the title bar reads as part of the window, not as a separate strip. */
:global(html.platform-desktop:has(.hm-root) .window-chrome .wc-brand),
:global(html.platform-desktop:has(.hm-root) .window-chrome .wc-controls) {
  height: clamp(68px, 9.6vh, 92px);
}
/* Big Picture: the window chrome floats over the zoomed 84px logical header.
   Scale the brand with --bp-zoom and center it (and the caption buttons) in
   the header on every route, so the logo never jumps or drifts between
   Home, libraries and the player. */
:global(html.platform-bigpicture .window-chrome .wc-brand) {
  top: calc(22px * var(--bp-zoom, 1)) !important;
  left: calc(22px * var(--bp-zoom, 1)) !important;
  height: 40px !important;
  transform-origin: left top;
  transform: scale(var(--bp-zoom, 1));
}
:global(html.platform-bigpicture.platform-macos .window-chrome .wc-brand) {
  left: auto !important;
  right: calc(22px * var(--bp-zoom, 1)) !important;
  transform-origin: right top;
}
:global(html.platform-bigpicture .window-chrome .wc-controls) {
  top: calc(22px * var(--bp-zoom, 1)) !important;
  right: calc(12px * var(--bp-zoom, 1)) !important;
  height: 40px !important;
  transform-origin: right top;
  transform: scale(var(--bp-zoom, 1));
}
:global(html.platform-bigpicture.platform-macos .window-chrome .wc-controls) {
  right: auto !important;
  left: calc(12px * var(--bp-zoom, 1)) !important;
  transform-origin: left top;
}
.wc-btn {
  display: grid;
  place-items: center;
  padding: 0;
  border: none;
  background: transparent;
  pointer-events: auto;
  transition:
    background-color 0.15s ease,
    color 0.15s ease,
    filter 0.15s ease;
}
.wc-btn:hover {
  background: rgba(255, 255, 255, 0.09);
  color: #fff;
}
.wc-btn:active {
  background: rgba(255, 255, 255, 0.14);
}
.wc-btn:focus-visible {
  outline: 2px solid #f5c518;
  outline-offset: 2px;
}
.wc-btn svg {
  display: block;
  fill: none;
  stroke: currentColor;
  stroke-width: 1.25;
  stroke-linecap: round;
  stroke-linejoin: round;
}

/* Windows / Linux: rectangular caption buttons on the right. */
.wc-btn.win {
  width: 36px;
  height: 30px;
  border-radius: 7px;
  color: rgba(255, 255, 255, 0.9);
  background: transparent;
}
.wc-btn.win:hover {
  background: rgba(255, 255, 255, 0.14);
  color: #fff;
}
.wc-btn.win.close:hover {
  background: #e5484d;
  color: #fff;
  filter: none;
}
.wc-btn.win.close:active {
  background: #cf3d42;
  color: #fff;
}

/* macOS: traffic lights on the left; glyphs appear on hover/focus. */
.wc-controls.mac {
  gap: 0;
}
.wc-btn.mac {
  width: 13px;
  height: 13px;
  margin: 0 4px;
  border-radius: 50%;
  color: rgba(0, 0, 0, 0.62);
  border: 1px solid rgba(0, 0, 0, 0.2);
  transition: filter 0.15s ease;
}
.wc-btn.mac svg {
  width: 8px;
  height: 8px;
  opacity: 0;
  stroke-width: 1.6;
  transition: opacity 0.12s ease;
}
.wc-btn.mac:hover svg,
.wc-btn.mac:focus-visible svg {
  opacity: 1;
}
.wc-btn.mac:hover {
  filter: brightness(0.86);
}
.wc-btn.mac:active {
  filter: brightness(0.76);
}
.wc-btn.mac.close,
.wc-btn.mac.close:hover,
.wc-btn.mac.close:active {
  background: #ff5f57;
  color: rgba(0, 0, 0, 0.62);
}
.wc-btn.mac.min,
.wc-btn.mac.min:hover,
.wc-btn.mac.min:active {
  background: #febc2e;
  color: rgba(0, 0, 0, 0.62);
}
.wc-btn.mac.max,
.wc-btn.mac.max:hover,
.wc-btn.mac.max:active {
  background: #28c840;
  color: rgba(0, 0, 0, 0.62);
}

/* Invisible resize hit zones for the frameless window. */
.resize-zone {
  position: absolute;
  pointer-events: auto;
  z-index: 4;
}
.window-chrome.is-maximized .resize-zone,
.window-chrome.is-fullscreen .resize-zone {
  pointer-events: none;
}
.resize-zone.north {
  top: 0;
  left: 6px;
  right: 6px;
  height: 4px;
  cursor: ns-resize;
}
.resize-zone.south {
  bottom: 0;
  left: 6px;
  right: 6px;
  height: 5px;
  cursor: ns-resize;
}
.resize-zone.west {
  top: 6px;
  bottom: 6px;
  left: 0;
  width: 5px;
  cursor: ew-resize;
}
.resize-zone.east {
  top: 6px;
  bottom: 6px;
  right: 0;
  width: 5px;
  cursor: ew-resize;
}
.resize-zone.north-west {
  top: 0;
  left: 0;
  width: 6px;
  height: 6px;
  cursor: nwse-resize;
}
.resize-zone.north-east {
  top: 0;
  right: 0;
  width: 6px;
  height: 6px;
  cursor: nesw-resize;
}
.resize-zone.south-west {
  bottom: 0;
  left: 0;
  width: 6px;
  height: 6px;
  cursor: nesw-resize;
}
.resize-zone.south-east {
  bottom: 0;
  right: 0;
  width: 6px;
  height: 6px;
  cursor: nwse-resize;
}
</style>
