/**
 * Compatibility helpers for old Android WebViews (Chromium 66 on the Android 9
 * TV emulator / factory images).
 *
 * Chromium 66 supports `gap` for CSS Grid but ignores it on flex containers.
 * The whole UI is built on flex + gap, so instead of duplicating every flex
 * rule with margin fallbacks this module emulates flex gap by adding margins
 * to flex items at runtime. It activates only when flex gap is not supported,
 * so modern WebViews and desktop builds are untouched.
 */

interface InlineOrigin {
  ml: string;
  mr: string;
  mt: string;
  mb: string;
}

const origins = new WeakMap<HTMLElement, InlineOrigin>();
const touched = new Set<HTMLElement>();
let active = false;
let scheduled = 0;
let observer: MutationObserver | null = null;

function supportsFlexGap(): boolean {
  const probe = document.createElement('div');
  probe.style.cssText =
    'position:absolute;left:-9999px;top:0;visibility:hidden;pointer-events:none;' +
    'display:flex;flex-direction:row;gap:12px;width:100px;height:10px;';
  const first = document.createElement('div');
  const second = document.createElement('div');
  first.style.cssText = second.style.cssText = 'width:10px;height:10px;flex:none;';
  probe.appendChild(first);
  probe.appendChild(second);
  document.body.appendChild(probe);
  const a = first.getBoundingClientRect();
  const b = second.getBoundingClientRect();
  const supported = b.left - a.right > 8;
  probe.parentNode?.removeChild(probe);
  return supported;
}

function resetTouched(): void {
  touched.forEach((el) => {
    const origin = origins.get(el);
    if (!origin) return;
    el.style.marginLeft = origin.ml;
    el.style.marginRight = origin.mr;
    el.style.marginTop = origin.mt;
    el.style.marginBottom = origin.mb;
  });
  touched.clear();
}

type MarginAdd = { ml?: number; mr?: number; mt?: number; mb?: number };

function addMargins(el: HTMLElement, add: MarginAdd): void {
  const ml = add.ml || 0;
  const mr = add.mr || 0;
  const mt = add.mt || 0;
  const mb = add.mb || 0;
  if (ml <= 0.01 && mr <= 0.01 && mt <= 0.01 && mb <= 0.01) return;
  let origin = origins.get(el);
  if (!origin) {
    origin = {
      ml: el.style.marginLeft,
      mr: el.style.marginRight,
      mt: el.style.marginTop,
      mb: el.style.marginBottom,
    };
    origins.set(el, origin);
  }
  const style = getComputedStyle(el);
  const baseL = parseFloat(style.marginLeft) || 0;
  const baseR = parseFloat(style.marginRight) || 0;
  const baseT = parseFloat(style.marginTop) || 0;
  const baseB = parseFloat(style.marginBottom) || 0;
  if (ml > 0.01) el.style.marginLeft = `${baseL + ml}px`;
  if (mr > 0.01) el.style.marginRight = `${baseR + mr}px`;
  if (mt > 0.01) el.style.marginTop = `${baseT + mt}px`;
  if (mb > 0.01) el.style.marginBottom = `${baseB + mb}px`;
  touched.add(el);
}

function flexChildren(container: HTMLElement): HTMLElement[] {
  const result: HTMLElement[] = [];
  for (let i = 0; i < container.children.length; i += 1) {
    const child = container.children[i] as HTMLElement;
    const style = getComputedStyle(child);
    if (style.display === 'none') continue;
    if (style.position === 'absolute' || style.position === 'fixed') continue;
    result.push(child);
  }
  return result;
}

function applyContainer(container: HTMLElement): void {
  const style = getComputedStyle(container);
  const rowGap = parseFloat(style.rowGap) || 0;
  const colGap = parseFloat(style.columnGap) || 0;
  if (rowGap <= 0.01 && colGap <= 0.01) return;
  const children = flexChildren(container);
  if (children.length < 2) return;
  const direction = style.flexDirection || 'row';
  const wrap = style.flexWrap === 'wrap' || style.flexWrap === 'wrap-reverse';
  const horizontal = direction === 'row' || direction === 'row-reverse';
  const reverse = direction === 'row-reverse' || direction === 'column-reverse';

  if (!wrap) {
    for (let i = 1; i < children.length; i += 1) {
      if (horizontal) {
        if (reverse) addMargins(children[i], { mr: colGap });
        else addMargins(children[i], { ml: colGap });
      } else {
        if (reverse) addMargins(children[i], { mb: rowGap });
        else addMargins(children[i], { mt: rowGap });
      }
    }
    return;
  }

  if (horizontal) {
    // Group items into visual lines by their top edge.
    const tops: number[] = children.map((child) => Math.round(child.getBoundingClientRect().top));
    let firstTop = tops[0];
    if (style.flexWrap === 'wrap-reverse') {
      firstTop = Math.max(...tops);
    }
    const lineTops: number[] = [];
    for (let i = 0; i < children.length; i += 1) {
      const matchedLine = lineTops.findIndex((top) => Math.abs(top - tops[i]) <= 2);
      const isNewLine = matchedLine === -1;
      if (isNewLine) lineTops.push(tops[i]);
      const isFirstLine = Math.abs(tops[i] - firstTop) <= 2;
      const add: MarginAdd = {};
      if (!isFirstLine) add.mt = rowGap;
      if (!isNewLine) {
        if (reverse) add.mr = colGap;
        else add.ml = colGap;
      }
      addMargins(children[i], add);
    }
    return;
  }

  // Column wrap: group items into columns by left edge.
  const lefts: number[] = children.map((child) => Math.round(child.getBoundingClientRect().left));
  const firstLeft = reverse ? Math.max(...lefts) : lefts[0];
  const columnLefts: number[] = [];
  for (let i = 0; i < children.length; i += 1) {
    const matchedColumn = columnLefts.findIndex((left) => Math.abs(left - lefts[i]) <= 2);
    const isNewColumn = matchedColumn === -1;
    if (isNewColumn) columnLefts.push(lefts[i]);
    const isFirstColumn = Math.abs(lefts[i] - firstLeft) <= 2;
    const add: MarginAdd = {};
    if (!isFirstColumn) add.ml = colGap;
    if (!isNewColumn) add.mt = rowGap;
    addMargins(children[i], add);
  }
}

const RAIL_HEIGHT_VAR = '--legacy-rail-card-h';

/**
 * Chromium 66 cannot resolve percentage heights inside a <button> flex
 * container, so the Library carousel gets the exact remaining rail height
 * from JS. This keeps cards between the toolbar and the hint bar / mini player
 * on any header height (two-row toolbars, Now Playing bar visible, etc.).
 */
function syncLegacyRailHeight(): void {
  const html = document.documentElement;
  const rail = document.querySelector<HTMLElement>('.library .lib-rail');
  if (!rail) {
    html.style.removeProperty(RAIL_HEIGHT_VAR);
    return;
  }
  const style = getComputedStyle(rail);
  const padding = (parseFloat(style.paddingTop) || 0) + (parseFloat(style.paddingBottom) || 0);
  const inner = Math.max(96, Math.round(rail.clientHeight - padding));
  html.style.setProperty(RAIL_HEIGHT_VAR, `${inner}px`);
}

function applyAll(): void {
  if (!active) return;
  scheduled = 0;
  const root = document.body;
  if (!root) return;
  resetTouched();
  syncLegacyRailHeight();
  const elements = root.querySelectorAll<HTMLElement>('*');
  const containers: HTMLElement[] = [];
  for (let i = 0; i < elements.length; i += 1) {
    const el = elements[i];
    const style = getComputedStyle(el);
    if (style.display !== 'flex' && style.display !== 'inline-flex') continue;
    const rowGap = parseFloat(style.rowGap) || 0;
    const colGap = parseFloat(style.columnGap) || 0;
    if (rowGap > 0.01 || colGap > 0.01) containers.push(el);
  }
  for (let i = 0; i < containers.length; i += 1) applyContainer(containers[i]);
}

function schedule(): void {
  if (!active || scheduled) return;
  scheduled = window.requestAnimationFrame(() => {
    try {
      applyAll();
    } catch (err) {
      /* layout polyfill must never break the app */
      (window as unknown as { __legacyGapError?: string }).__legacyGapError = String(err);
    }
  });
}

export function refreshLegacyLayout(): void {
  schedule();
}

export function initLegacyCompat(): void {
  if (active) return;
  if (typeof document === 'undefined' || !document.body) return;
  if (supportsFlexGap()) return;
  active = true;
  document.documentElement.classList.add('legacy-flex-gap');
  const root = document.body;
  if (!root) return;
  observer = new MutationObserver((mutations) => {
    for (let i = 0; i < mutations.length; i += 1) {
      if (mutations[i].addedNodes.length || mutations[i].removedNodes.length) {
        schedule();
        break;
      }
    }
  });
  observer.observe(root, { childList: true, subtree: true });
  window.addEventListener('resize', schedule);
  // Initial pass right after mount, then one more after images/fonts settle.
  try {
    applyAll();
  } catch (err) {
    (window as unknown as { __legacyGapError?: string }).__legacyGapError = String(err);
  }
  window.setTimeout(schedule, 120);
  window.setTimeout(schedule, 600);
}
