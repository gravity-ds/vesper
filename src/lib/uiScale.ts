/**
 * Responsive Big Picture scale.
 *
 * The shell CSS was designed around a ~960×540 logical TV viewport (1080p at
 * 2× density) / ~1280×820 desktop window. A 34" 3440×1440 monitor at 1× or a
 * 4K TV would otherwise render that fixed UI tiny from a distance, so we zoom
 * the shell to keep the same proportion of the screen height on every Big
 * Picture display:
 *   - TV (Android TV / platform-tv): logical canvas 960×540 CSS px;
 *   - desktop windows: logical canvas 820 CSS px high, at least 1160 px wide.
 * `--bp-vh` / `--bp-vw` expose the logical viewport size so fluid sizes (poster
 * cards, hero type) use the same coordinates whether zoom is active or not.
 * Phones keep their own touch layout and are never zoomed.
 */
let scheduled = 0;

export function computeBigPictureZoom(): number {
  if (typeof document === 'undefined') return 1;
  const root = document.documentElement;
  if (!root.classList.contains('platform-bigpicture')) return 1;
  const w = Math.max(1, window.innerWidth || 1280);
  const h = Math.max(1, window.innerHeight || 820);
  const isTv = root.classList.contains('platform-tv') || root.classList.contains('platform-android');
  const targetH = isTv ? 540 : 820;
  const minW = isTv ? 960 : 1160;
  const raw = Math.min(h / targetH, w / minW);
  const minZoom = isTv ? 1 : 0.85;
  const maxZoom = isTv ? 3 : 2.8;
  const zoom = Math.max(minZoom, Math.min(maxZoom, raw));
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
  const zoom = computeBigPictureZoom();
  const w = Math.max(1, window.innerWidth || 1280);
  const h = Math.max(1, window.innerHeight || 820);
  const vw = w / zoom;
  const vh = h / zoom;
  root.style.setProperty('--bp-zoom', String(zoom));
  root.style.setProperty('--bp-vh', `${vh.toFixed(2)}px`);
  root.style.setProperty('--bp-vw', `${vw.toFixed(2)}px`);
  // Poster shelves (library/search) wrap in flex rows of whole columns.
  root.style.setProperty('--bp-lib-cols', String(computeLibraryColumns(vw)));
  root.classList.toggle('bp-zoomed', Math.abs(zoom - 1) > 0.01);
  // Short logical canvases (1080p TV at 2× density = 540px, tiny desktop
  // windows) use tighter hero/catalog proportions so nothing clips.
  root.classList.toggle('bp-compact', h / zoom < 660);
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
