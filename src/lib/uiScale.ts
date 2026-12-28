/**
 * Responsive Big Picture scale + user scaling preference.
 *
 * The shell CSS was designed around a ~960×540 logical TV viewport (1080p at
 * 2× density) / ~1280×820 desktop window. The automatic base zoom maps that
 * logical canvas onto the actual window; the Settings slider multiplies it so
 * users can make the whole UI smaller/larger on any screen (default 50% on a
 * 1080p TV = half the old automatic size).
 *
 * `--bp-vw` / `--bp-vh` stay based on the automatic logical canvas while the
 * effective zoom includes the user scale, so both fixed-pixel chrome and
 * fluid viewport-based sizes shrink/grow together.
 * Phones keep their own touch layout and are never zoomed.
 */
import { reactive } from 'vue';

export const UI_SCALE_MIN = 30;
export const UI_SCALE_MAX = 150;
export const UI_SCALE_STEP = 5;
export const UI_SCALE_DEFAULT = 50;
const UI_SCALE_STORAGE_KEY = 'vesper.uiScale.v1';

export function clampUiScale(value: number): number {
  const numeric = Number.isFinite(value) ? value : UI_SCALE_DEFAULT;
  const stepped = Math.round(numeric / UI_SCALE_STEP) * UI_SCALE_STEP;
  return Math.max(UI_SCALE_MIN, Math.min(UI_SCALE_MAX, stepped));
}

function loadUiScale(): number {
  try {
    if (typeof localStorage === 'undefined') return UI_SCALE_DEFAULT;
    const raw = localStorage.getItem(UI_SCALE_STORAGE_KEY);
    if (raw !== null) {
      const parsed = Number(raw);
      if (Number.isFinite(parsed)) return clampUiScale(parsed);
    }
  } catch {
    /* ignore storage errors */
  }
  return UI_SCALE_DEFAULT;
}

export const uiScalePrefs = reactive<{ scale: number }>({
  scale: loadUiScale(),
});

let scheduled = 0;

function isTvLike(): boolean {
  if (typeof document === 'undefined') return false;
  const root = document.documentElement;
  return root.classList.contains('platform-tv') || root.classList.contains('platform-android');
}

/** Automatic fit-to-screen zoom before the user preference is applied. */
export function computeBigPictureBaseZoom(): number {
  if (typeof document === 'undefined') return 1;
  const root = document.documentElement;
  if (!root.classList.contains('platform-bigpicture')) return 1;
  const w = Math.max(1, window.innerWidth || 1280);
  const h = Math.max(1, window.innerHeight || 820);
  const isTv = isTvLike();
  const targetH = isTv ? 540 : 820;
  const minW = isTv ? 960 : 1160;
  const raw = Math.min(h / targetH, w / minW);
  const minZoom = isTv ? 1 : 0.85;
  const maxZoom = isTv ? 3 : 2.8;
  const zoom = Math.max(minZoom, Math.min(maxZoom, raw));
  return Math.round(zoom * 100) / 100;
}

/** Effective zoom = automatic fit × user slider percent (with readable clamps). */
export function computeBigPictureZoom(scalePercent: number = uiScalePrefs.scale): number {
  if (typeof document === 'undefined') return 1;
  const root = document.documentElement;
  if (!root.classList.contains('platform-bigpicture')) return 1;
  const base = computeBigPictureBaseZoom();
  const isTv = isTvLike();
  const factor = clampUiScale(scalePercent) / 100;
  const minZoom = isTv ? 0.8 : 0.85;
  const maxZoom = isTv ? 4 : 4;
  const zoom = Math.max(minZoom, Math.min(maxZoom, base * factor));
  return Math.round(zoom * 100) / 100;
}

/**
 * Number of poster columns for the library / search shelves at a logical
 * viewport width. Kept in JS because CSS grid track sizing (unlike flex rows)
 * miscomputes item heights inside a zoomed shell; CSS then splits the row into
 * exactly this many equal columns.
 */
export function computeLibraryColumns(vw: number): number {
  const width = Math.max(1, vw);
  const gap = Math.max(12, Math.min(24, width * 0.012));
  const target = Math.max(140, Math.min(230, width * 0.105));
  return Math.max(2, Math.floor((width - 28 + gap) / (target + gap)));
}

export function setUiScale(scale: number): void {
  const next = clampUiScale(scale);
  if (uiScalePrefs.scale === next) return;
  uiScalePrefs.scale = next;
  try {
    if (typeof localStorage !== 'undefined') {
      localStorage.setItem(UI_SCALE_STORAGE_KEY, String(next));
    }
  } catch {
    /* ignore storage errors */
  }
  applyUiScale();
}

export function applyUiScale(): void {
  if (typeof document === 'undefined') return;
  const root = document.documentElement;
  if (!root.classList.contains('platform-bigpicture')) {
    root.style.removeProperty('--bp-zoom');
    root.style.removeProperty('--bp-vh');
    root.style.removeProperty('--bp-vw');
    root.style.removeProperty('--bp-lib-cols');
    root.classList.remove('bp-zoomed', 'bp-compact');
    return;
  }
  const base = computeBigPictureBaseZoom();
  const zoom = computeBigPictureZoom();
  const w = Math.max(1, window.innerWidth || 1280);
  const h = Math.max(1, window.innerHeight || 820);
  // Logical design viewport stays anchored to the automatic fit; the user
  // scale is applied by the effective zoom so fluid sizes shrink too.
  const vw = w / base;
  const vh = h / base;
  root.style.setProperty('--bp-zoom', String(zoom));
  root.style.setProperty('--bp-vh', `${vh.toFixed(2)}px`);
  root.style.setProperty('--bp-vw', `${vw.toFixed(2)}px`);
  // Poster shelves (library/search) wrap in flex rows of whole columns.
  root.style.setProperty('--bp-lib-cols', String(computeLibraryColumns(vw)));
  root.classList.toggle('bp-zoomed', Math.abs(zoom - 1) > 0.01);
  // Short logical canvases (1080p TV at 2× density = 540px, tiny desktop
  // windows) use tighter hero/catalog proportions so nothing clips.
  root.classList.toggle('bp-compact', vh < 660);
}

export function initUiScale(): void {
  applyUiScale();
  window.addEventListener('resize', () => {
    if (scheduled) window.cancelAnimationFrame(scheduled);
    scheduled = window.requestAnimationFrame(() => {
      scheduled = 0;
      applyUiScale();
    });
  });
  // Font/DPI changes can move the window between screens with different scale.
  try {
    window.matchMedia('(resolution: 1dppx)').addEventListener?.('change', applyUiScale);
  } catch {
    /* older engines */
  }
}
