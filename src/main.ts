import { createApp } from 'vue';
import { createPinia } from 'pinia';
import { invoke } from '@tauri-apps/api/core';
import { onBackButtonPress } from '@tauri-apps/api/app';
import { getCurrentWindow } from '@tauri-apps/api/window';
import App from './App.vue';
import { router } from './router';
import { focusInitialSpatial, initTvNavigation } from './lib/tvNav';
import { initLegacyCompat, refreshLegacyLayout } from './lib/legacyCompat';
import { initUiScale } from './lib/uiScale';
import './styles/main.scss';

const app = createApp(App);
app.use(createPinia());
app.use(router);
app.mount('#app');
initTvNavigation();
initLegacyCompat();
initUiScale();
initAndroidTouchGuards();

router.afterEach(() => {
  refreshLegacyLayout();
  if (document.documentElement.classList.contains('platform-bigpicture')) {
    [60, 220, 500, 900, 1500, 2400].forEach((delay) => {
      window.setTimeout(focusInitialSpatial, delay);
    });
  }
});

// D-pad / keyboard focus scrolling is handled by the Big Picture focus engine
// (src/lib/tvNav.ts): it keeps the focused card inside the viewport and centers
// rails horizontally without fighting a second scroll listener.

function dispatchAndroidBack(): void {
  window.dispatchEvent(
    new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true }),
  );
}

function isEditableTarget(target: EventTarget | null): boolean {
  return target instanceof HTMLElement && !!target.closest('input, textarea, select, [contenteditable="true"]');
}

// Android app shell: disable pinch zoom, long-press text selection and
// browser context menus. Text fields keep their own editing/selection.
function initAndroidTouchGuards(): void {
  if (!document.documentElement.classList.contains('platform-android')) return;
  const isPlayerSurface = (event: Event) => {
    const target = event.target;
    return target instanceof Element && target.classList.contains('vp');
  };
  const blockMultiTouch = (event: TouchEvent) => {
    // The video player handles its own two-finger pinch-to-zoom gesture.
    if (isPlayerSurface(event)) return;
    if (event.touches.length > 1) event.preventDefault();
  };
  document.addEventListener('touchstart', blockMultiTouch, { passive: false });
  document.addEventListener('touchmove', blockMultiTouch, { passive: false });
  const blockGesture = (event: Event) => {
    if (isPlayerSurface(event)) return;
    event.preventDefault();
  };
  document.addEventListener('gesturestart', blockGesture, { passive: false });
  document.addEventListener('gesturechange', blockGesture, { passive: false });
  document.addEventListener('contextmenu', (event) => {
    if (isEditableTarget(event.target)) return;
    event.preventDefault();
  });
  document.addEventListener('selectstart', (event) => {
    if (isEditableTarget(event.target)) return;
    event.preventDefault();
  });
}

// Tauri's AppPlugin intercepts hardware/remote Back before our Activity
// callback when the WebView has history. Registering a back-button listener
// makes it forward Back to JS instead of calling webView.goBack().
if (document.documentElement.classList.contains('platform-android')) {
  void onBackButtonPress(() => dispatchAndroidBack()).catch(() => {
    /* outside Tauri or plugin unavailable */
  });
}

// Back/Escape fallback. Components (overlays, menus, player, item page) run
// first and call preventDefault(); if none handled it, navigate back to the
// previous screen. Hardware/remote Back on Android arrives as Escape too;
// on Android Home it exits the app (desktop Home leaves the window alone).
window.addEventListener('keydown', (event) => {
  if (event.key !== 'Escape') return;
  const root = document.documentElement;
  const android = root.classList.contains('platform-android');
  const bigpicture = root.classList.contains('platform-bigpicture');
  if (!android && !bigpicture) return;
  // setTimeout instead of queueMicrotask(): Android 9 factory WebViews are
  // Chromium 66 (no queueMicrotask) and timers always run after every
  // synchronous keydown listener had a chance to call preventDefault().
  window.setTimeout(() => {
    if (event.defaultPrevented) return;
    const target = event.target;
    if (target instanceof HTMLElement && /^(INPUT|TEXTAREA|SELECT)$/.test(target.tagName)) return;
    // Overlays close themselves on Escape and preventDefault; guard just in
    // case a freshly mounted overlay has not registered its listener yet.
    if (document.querySelector('.quick-access, .osk')) return;
    const routeName = router.currentRoute.value.name;
    if (routeName && routeName !== 'home') {
      if (routeName === 'setup') {
        if (window.history.state?.back) router.back();
        else if (android) void invoke('app_exit').catch(() => {});
        else void router.push({ name: 'home' });
        return;
      }
      if (window.history.state?.back || window.history.length > 1) router.back();
      else void router.push('/');
      return;
    }
    if (android) {
      void invoke('app_exit').catch(() => {
        void getCurrentWindow().close().catch(() => {});
      });
    }
  });
});
