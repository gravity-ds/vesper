/**
 * Vesper Big Picture focus engine.
 *
 * Active on every non-phone platform (desktop + TV): spatial focus movement
 * for D-pad / arrow keys, full gamepad mapping (A/B/X/Y, LB/RB, Start/Guide,
 * stick with acceleration, rumble), focus memory per route, rail/grid aware
 * navigation, mouse/keyboard input-mode switching, UI sounds/haptics and the
 * on-screen keyboard bridge. Views keep standard focusable buttons/links;
 * this module turns them into a console-like focus surface.
 */
import {
  bp,
  getQuickAccessReturnFocus,
  isActualTv,
  isBigPicture,
  isOskRestoringFocus,
  isTextField,
  openOskFor,
  oskBackspace,
  oskInsert,
  setInputMode,
  showVolumeHud,
  toggleQuickAccess,
  type InputMode,
  type OskField,
} from './bigpicture';
import { playUiSound, pulseHaptics, unlockAudio } from './feedback';
import { usePlayerStore } from '@/stores/player';

export type Direction = 'up' | 'down' | 'left' | 'right';

const FOCUSABLE_SELECTOR = [
  'a[href]',
  'button:not([disabled])',
  'input:not([disabled]):not([type="hidden"])',
  'select:not([disabled])',
  'textarea:not([disabled])',
  '[tabindex]:not([tabindex="-1"])',
  '[role="button"]:not([aria-disabled="true"])',
  '[role="link"]:not([aria-disabled="true"])',
  '[role="tab"]:not([aria-disabled="true"])',
  '[role="switch"]:not([aria-disabled="true"])',
].join(',');

const DIR_KEYS: Record<string, Direction> = {
  ArrowUp: 'up',
  ArrowDown: 'down',
  ArrowLeft: 'left',
  ArrowRight: 'right',
};

const DIR_EVENT_KEYS: Record<Direction, string> = {
  up: 'ArrowUp',
  down: 'ArrowDown',
  left: 'ArrowLeft',
  right: 'ArrowRight',
};

/** Legacy Android TV / remote D-pad keyCodes, used as a fallback when `.key` is empty/Unidentified. */
const KEYCODE_DIRECTIONS: Record<number, Direction> = {
  19: 'up',
  20: 'down',
  21: 'left',
  22: 'right',
  37: 'left',
  38: 'up',
  39: 'right',
  40: 'down',
};

/**
 * Normalizes remote / gamepad / keyboard key names so controllers that send
 * DPAD_* / Select / GoBack (or only a keyCode) drive the same focus engine.
 */
export function normalizeNavigationKey(event: KeyboardEvent): string {
  const raw = event.key || '';
  switch (raw) {
    case 'DPAD_UP':
    case 'Up':
      return 'ArrowUp';
    case 'DPAD_DOWN':
    case 'Down':
      return 'ArrowDown';
    case 'DPAD_LEFT':
      return 'ArrowLeft';
    case 'DPAD_RIGHT':
      return 'ArrowRight';
    case 'DPAD_CENTER':
    case 'Select':
    case 'Accept':
    case 'OK':
      return 'Enter';
    case 'GoBack':
    case 'BrowserBack':
    case 'Back':
      return 'Escape';
    default:
      break;
  }
  if (raw && raw !== 'Unidentified') return raw;
  const code = event.keyCode || event.which || 0;
  const dir = KEYCODE_DIRECTIONS[code];
  if (dir) return DIR_EVENT_KEYS[dir];
  if (code === 13 || code === 23) return 'Enter';
  if (code === 4 || code === 461) return 'Escape';
  return raw;
}

/** Overlays that take over the candidate scope while open. */
const LAYERS_SELECTOR = [
  '.osk',
  '.quick-access',
  '.bp-sheet',
  '.bp-popover',
  '.hm-menu',
  '.tv-menu',
  '.queue-panel',
  '.modal-backdrop',
  '.vp-audio-popover',
  '.vp-subtitle-popover',
  '.vp-speed-popover',
  '.vp-sleep-popover',
  '[role="menu"]',
  '[role="dialog"]',
].join(',');

/** Elements used for horizontal scroll centering and focus-group detection. */
const RAIL_SELECTOR = [
  '.hm-strip',
  '.lib-rail',
  '.rail',
  '.home-row',
  '.poster-strip',
  '.wide-row',
  '.episode-list',
  '.more-row',
  '.cast-row',
  '.device-list',
  '.tv-links',
  '.tv-settings-tabs',
  '.tv-dock-tabs',
  '.osk-row',
  '.bp-row',
  '.queue-list',
  '.trackers-page .release-list',
  '.trackers-page .tracked-list',
].join(',');

const GROUP_SELECTOR = [
  '.tv-bar',
  '.hm-strip',
  '.lib-rail',
  '.rail',
  '.home-row',
  '.poster-strip',
  '.wide-row',
  '.episode-list',
  '.more-row',
  '.cast-row',
  '.device-list',
  '.player-bar',
  '.vp-controls',
  '.tv-settings-tabs',
  '.tv-dock-tabs',
  '.osk-row',
  '.bp-row',
  '.queue-list',
  '.library .grid',
  '.search-page .grid',
  '.trackers-page .release-list',
  '.trackers-page .tracked-list',
].join(',');

const GAMEPAD_DEADZONE = 0.55;
const GAMEPAD_POLL_MS = 16;
const STICK_INITIAL_DELAY_MS = 240;
const STICK_INTERVAL_MS = 110;
const STICK_FAST_INTERVAL_MS = 78;
const STICK_TURBO_INTERVAL_MS = 55;
/** Gamepad shoulder petals/triggers adjust volume; padded buttons (17+) too. */
const GAMEPAD_VOLUME_STEP = 5;
const GAMEPAD_VOLUME_DELAY_MS = 420;
const GAMEPAD_VOLUME_REPEAT_MS = 135;
const GAMEPAD_VOLUME_DOWN = [4, 6, 17, 19];
const GAMEPAD_VOLUME_UP = [5, 7, 18, 20];
/** Track up to extra paddles (some controllers report 17+ buttons). */
const GAMEPAD_BUTTON_COUNT = 21;
/** Hold A (or Enter/Space) this long on an episode/track to enqueue it. */
const LONG_PRESS_MS = 520;

interface PadHold {
  target: HTMLElement;
  start: number;
  fired: boolean;
}

interface PadState {
  dir: Direction | null;
  nextAt: number;
  startedAt: number;
  buttons: boolean[];
  hold: PadHold | null;
  volDir: -1 | 0 | 1;
  volNextAt: number;
}

let initialized = false;
let gamepadTimer: number | null = null;
const padStates = new Map<number, PadState>();

interface KeyHold {
  el: HTMLElement;
  target: HTMLElement;
  key: string;
  fired: boolean;
  timer: number;
}
let keyHold: KeyHold | null = null;

/**
 * Episode/track cards expose a hidden "+" queue button. D-pad navigation
 * skips it (data-focus-skip) and holding A / Enter / Space triggers it instead.
 */
function queueActionFor(el: HTMLElement | null): HTMLElement | null {
  if (!el) return null;
  if (!el.matches('.episode-main, .track-main')) return null;
  const host = el.closest('.episode, .track');
  return host?.querySelector<HTMLElement>('.episode-queue') ?? null;
}

let routeFocusPending = false;
let focusObserver: MutationObserver | null = null;
let mutationTimer: number | null = null;
let pendingTimers: number[] = [];

const focusMemory = new Map<string, string>();

function root(): HTMLElement {
  return document.documentElement;
}

function prefersReducedMotion(): boolean {
  try {
    return window.matchMedia('(prefers-reduced-motion: reduce)').matches;
  } catch {
    return false;
  }
}

// ------------------------------------------------------------ visibility & scope

function clearSpatialFocus(): void {
  document.querySelectorAll<HTMLElement>('[data-spatial-focus]').forEach((el) => {
    el.removeAttribute('data-spatial-focus');
  });
}

function isVisible(el: HTMLElement): boolean {
  const check = (
    el as HTMLElement & {
      checkVisibility?: (options?: Record<string, boolean>) => boolean;
    }
  ).checkVisibility;
  if (typeof check === 'function') {
    try {
      if (!check.call(el, { checkOpacity: true, checkVisibilityCSS: true })) return false;
    } catch {
      /* older engines: fall back to rect + computed style */
    }
  }
  const style = getComputedStyle(el);
  if (style.visibility === 'hidden' || style.display === 'none') return false;
  const rect = el.getBoundingClientRect();
  return rect.width >= 2 && rect.height >= 2;
}

function isRangeInput(el: EventTarget | null): el is HTMLInputElement {
  return el instanceof HTMLInputElement && el.type === 'range';
}

/** Text inputs, textareas, selects and sliders keep/native-handle keys. */
function isEditableTarget(target: EventTarget | null): boolean {
  if (!(target instanceof HTMLElement)) return false;
  if (target.isContentEditable) return true;
  if (target.closest('textarea, select, [contenteditable="true"]')) return true;
  if (target instanceof HTMLInputElement) {
    return !['button', 'checkbox', 'radio', 'submit', 'reset'].includes(target.type);
  }
  return false;
}

/** Open popovers/menus/dialogs constrain navigation to their own contents. */
function getScope(): ParentNode {
  const layers = Array.from(document.querySelectorAll<HTMLElement>(LAYERS_SELECTOR)).filter((el) => {
    if (el.getAttribute('aria-hidden') === 'true') return false;
    if (el.closest('[inert]')) return false;
    return isVisible(el);
  });
  if (layers.length) {
    const last = layers[layers.length - 1];
    if (last.classList.contains('modal-backdrop')) {
      const inner = last.querySelector<HTMLElement>('.modal, [role="dialog"]');
      if (inner && isVisible(inner)) return inner;
    }
    return last;
  }
  return document;
}

function collectCandidates(scope: ParentNode): HTMLElement[] {
  const nodes = Array.from(scope.querySelectorAll<HTMLElement>(FOCUSABLE_SELECTOR));
  if (scope instanceof HTMLElement && scope.matches(FOCUSABLE_SELECTOR)) {
    nodes.unshift(scope);
  }
  return nodes.filter((el) => {
    if (el.closest('.window-chrome')) return false;
    if (el.closest('[inert]')) return false;
    if (el.closest('[aria-hidden="true"]')) return false;
    if (el.hasAttribute('data-focus-skip')) return false;
    if (!isVisible(el)) return false;
    return true;
  });
}

// ------------------------------------------------------------ geometric picking

function pickCandidate(
  candidates: HTMLElement[],
  active: HTMLElement,
  dir: Direction,
  alignedOnly = false,
): HTMLElement | null {
  const ar = active.getBoundingClientRect();
  const acx = ar.left + ar.width / 2;
  const acy = ar.top + ar.height / 2;
  const horizontal = dir === 'left' || dir === 'right';
  let best: HTMLElement | null = null;
  let bestScore = Number.POSITIVE_INFINITY;

  for (const el of candidates) {
    if (el === active) continue;
    const r = el.getBoundingClientRect();
    const cx = r.left + r.width / 2;
    const cy = r.top + r.height / 2;
    const dx = cx - acx;
    const dy = cy - acy;
    let primary = 0;
    let orth = 0;
    if (dir === 'right') {
      if (dx <= 2) continue;
      primary = dx;
      orth = dy;
    } else if (dir === 'left') {
      if (dx >= -2) continue;
      primary = -dx;
      orth = dy;
    } else if (dir === 'down') {
      if (dy <= 2) continue;
      primary = dy;
      orth = dx;
    } else {
      if (dy >= -2) continue;
      primary = -dy;
      orth = dx;
    }
    const overlap = horizontal
      ? Math.min(ar.bottom, r.bottom) - Math.max(ar.top, r.top)
      : Math.min(ar.right, r.right) - Math.max(ar.left, r.left);
    const minSize = horizontal
      ? Math.min(ar.height, r.height)
      : Math.min(ar.width, r.width);
    const aligned = overlap > Math.max(3, minSize * 0.25);
    if (alignedOnly && !aligned) continue;
    const score = aligned
      ? primary + Math.abs(orth) * 0.55
      : primary + Math.abs(orth) * 2.4 + 620;
    if (score < bestScore) {
      bestScore = score;
      best = el;
    }
  }
  return best;
}

function focusGroup(el: HTMLElement): HTMLElement | null {
  const group = el.closest<HTMLElement>(GROUP_SELECTOR);
  return group && group !== document.body ? group : null;
}

// ------------------------------------------------------------------ focus memory

function routeKey(): string {
  return typeof location === 'undefined' ? '#/' : location.hash || '#/';
}

function elementKey(el: HTMLElement): string | null {
  const explicit = el.getAttribute('data-focus-key');
  if (explicit) return explicit;
  if (el.id) return `#${el.id}`;
  const label =
    el.getAttribute('aria-label') ||
    el.getAttribute('title') ||
    (el.textContent ?? '').replace(/\s+/g, ' ').trim();
  if (!label) return null;
  return `${el.tagName}:${label.slice(0, 48)}`;
}

function inOverlay(el: Element): boolean {
  const layer = el.closest(LAYERS_SELECTOR);
  return Boolean(layer && layer !== document.body && !layer.classList.contains('queue-panel'));
}

function rememberFocus(el: HTMLElement): void {
  if (!isBigPicture() || inOverlay(el)) return;
  if (el.closest('.window-chrome')) return;
  const key = elementKey(el);
  if (key) focusMemory.set(routeKey(), key);
}

function findRemembered(): HTMLElement | null {
  const key = focusMemory.get(routeKey());
  if (!key) return null;
  const candidates = collectCandidates(document);
  return candidates.find((el) => elementKey(el) === key) ?? null;
}

// ---------------------------------------------------------------- focus movement

function focusElement(el: HTMLElement, options: { sound?: boolean } = {}): void {
  const prev = document.activeElement;
  clearSpatialFocus();
  try {
    el.focus({ preventScroll: true });
  } catch {
    el.focus();
  }
  if (document.activeElement !== el) {
    // Some controls (or detached nodes) refuse focus; fall back to plain focus.
    try {
      el.focus();
    } catch {
      /* ignore */
    }
  }
  el.setAttribute('data-spatial-focus', '');
  const rail = el.closest(RAIL_SELECTOR);
  try {
    el.scrollIntoView({
      block: 'nearest',
      inline: rail ? 'center' : 'nearest',
      behavior: prefersReducedMotion() ? 'auto' : 'smooth',
    });
  } catch {
    /* older engines without options object */
    try {
      el.scrollIntoView();
    } catch {
      /* ignore */
    }
  }
  if (options.sound !== false && prev !== el) {
    playUiSound('move');
    pulseHaptics('move');
  }
}

function rangeAtEdge(input: HTMLInputElement, dir: Direction): boolean {
  const min = input.min !== '' ? Number(input.min) : 0;
  const max = input.max !== '' ? Number(input.max) : 100;
  const current = Number(input.value) || 0;
  return (dir === 'right' && current >= max) || (dir === 'left' && current <= min);
}

interface RangeHold {
  input: HTMLInputElement;
  dir: Direction;
  startedAt: number;
  lastAt: number;
}
let rangeHold: RangeHold | null = null;

function resetRangeHold(input?: HTMLInputElement): void {
  if (!input || (rangeHold && rangeHold.input === input)) rangeHold = null;
}

function adjustRange(input: HTMLInputElement, dir: Direction): void {
  const min = input.min !== '' ? Number(input.min) : 0;
  const max = input.max !== '' ? Number(input.max) : 100;
  const baseStep = Number(input.step) || 1;
  const current = Number(input.value) || 0;
  const dirSign = dir === 'right' || dir === 'up' ? 1 : -1;
  let step = baseStep;
  // Opt-in hold acceleration (e.g. the video seek bar): starts at the base
  // step, then grows the step the longer the key/stick is held.
  if (input.hasAttribute('data-seek-accelerate')) {
    const now = performance.now();
    if (
      !rangeHold ||
      rangeHold.input !== input ||
      rangeHold.dir !== dir ||
      now - rangeHold.lastAt > 450
    ) {
      rangeHold = { input, dir, startedAt: now, lastAt: now };
    } else {
      rangeHold.lastAt = now;
    }
    const held = now - rangeHold.startedAt;
    const factor =
      held < 350 ? 1 : held < 700 ? 2 : held < 1100 ? 4 : held < 1700 ? 8 : held < 2600 ? 14 : 20;
    step = baseStep * factor;
  } else {
    resetRangeHold();
  }
  const next = Math.min(max, Math.max(min, current + step * dirSign));
  if (next === current) return;
  input.value = String(next);
  input.dispatchEvent(new Event('input', { bubbles: true }));
  input.dispatchEvent(new Event('change', { bubbles: true }));
  playUiSound('move');
  pulseHaptics('move');
}

function initialCandidate(scope: ParentNode): HTMLElement | null {
  const candidates = collectCandidates(scope);
  if (scope !== document) {
    const auto = scope instanceof HTMLElement ? scope.querySelector<HTMLElement>('[data-autofocus]') : null;
    if (auto && candidates.includes(auto)) return auto;
    const inner = Array.from(scope.querySelectorAll<HTMLElement>('[data-autofocus]')).find((el) => candidates.includes(el));
    return inner ?? candidates[0] ?? null;
  }

  const contentCandidates = candidates.filter((el) => !el.closest('.sidebar'));
  const pick = (selector: string): HTMLElement | null => {
    try {
      const el = document.querySelector<HTMLElement>(selector);
      return el && contentCandidates.includes(el) ? el : null;
    } catch {
      return null;
    }
  };

  const hash = location.hash || '#/';
  // Home waits for its catalog instead of landing on the header; error/empty
  // states have their own .hm-play action and get focused normally.
  if (hash === '#/' || hash.startsWith('#/?')) {
    return pick('.hm-play');
  }
  if (/^#\/item\//.test(hash)) {
    return (
      pick('.item-page .hero-play') ??
      pick('.item-page .tv-dock-tab.active') ??
      pick('.item-page .tv-dock-tab') ??
      null
    );
  }
  if (/^#\/library\//.test(hash)) {
    const card = pick('.library .grid .media-card, .library .lib-rail .lib-card');
    if (card) return card;
    // While the first page is loading there is no card yet: keep focus
    // pending so it lands on the first poster instead of a toolbar button.
    if (!document.querySelector('.library .empty-state')) return null;
  }
  if (/^#\/search/.test(hash)) {
    return pick('.search-page .search-input') ?? pick('.search-page .grid .media-card');
  }
  if (/^#\/settings/.test(hash)) {
    return (
      pick('.settings-page .tv-settings-tab.active') ??
      pick('.settings-page .tv-settings-tab') ??
      pick('.settings-pane-active button, .tv-pane-active button, .tv-pane-active input')
    );
  }
  if (/^#\/setup/.test(hash)) {
    return pick('.setup input') ?? pick('.setup .btn.primary');
  }
  const routeRules: Array<[RegExp, string[]]> = [
    [/^#\/remote/, ['main .btn.primary', 'main .device-row', 'main .card button']],
    [/^#\/downloads/, ['main .btn.primary', 'main .torrent-row', 'main .card button']],
    [/^#\/trackers/, ['main .btn.primary', 'main .tab.active', 'main .chip', 'main .card button']],
  ];
  for (const [pattern, selectors] of routeRules) {
    if (!pattern.test(hash)) continue;
    for (const selector of selectors) {
      const el = pick(selector);
      if (el) return el;
    }
  }

  const generic = [
    '.item-page .hero-play',
    'main .btn.primary',
    '.hero-btn.primary',
    '.hero-actions .btn.primary',
    '.grid .media-card',
    '.lib-rail .lib-card',
    'main .media-card',
    'main .card button',
    'main .card input',
    'main button',
    'main input',
    '.setup .btn.primary',
    '.setup input',
    '.setup button',
  ];
  for (const selector of generic) {
    const el = pick(selector);
    if (el) return el;
  }
  const content = candidates.filter((el) => el.closest('main, .setup'));
  return content[0] ?? candidates[0] ?? null;
}

function routeTransitionRunning(): boolean {
  return Boolean(
    document.querySelector(
      '.route-leave-active, .route-enter-active, .page-leave-active, .page-enter-active',
    ),
  );
}

function focusInitialIfNeeded(force = false): void {
  if (!isBigPicture()) return;
  if (bp.quickAccessOpen || bp.oskOpen) return;
  if (document.querySelector('.vp, .handoff-stage.is-entered, .wheel-layer')) return;
  if (routeTransitionRunning()) return;

  const scope = getScope();
  const candidates = collectCandidates(scope);
  const active = document.activeElement instanceof HTMLElement ? document.activeElement : null;

  // Tab links keep DOM focus on the old tab after the route changes (gamepad A
  // / mouse click). Move it to the newly active tab so LB/RB and Down continue
  // from the right place.
  if (scope === document && active && active.closest('.sidebar') && !active.classList.contains('active')) {
    const activeTab = document.querySelector<HTMLElement>(
      '.sidebar .tv-link.active, .sidebar .tv-icon.active',
    );
    if (activeTab && activeTab !== active && isVisible(activeTab) && candidates.includes(activeTab)) {
      focusElement(activeTab, { sound: false });
      routeFocusPending = false;
      return;
    }
  }

  if (!force && active && active !== document.body && isVisible(active) && candidates.includes(active)) {
    routeFocusPending = false;
    return;
  }

  if (scope === document) {
    const remembered = findRemembered();
    if (remembered) {
      focusElement(remembered, { sound: false });
      routeFocusPending = false;
      return;
    }
  }
  const target = initialCandidate(scope);
  if (target) {
    focusElement(target, { sound: false });
    routeFocusPending = false;
  }
}

function focusInitialSpatial(): void {
  if (!isBigPicture()) return;
  focusInitialIfNeeded();
}

function scheduleInitialFocus(): void {
  if (!isBigPicture()) return;
  routeFocusPending = true;
  pendingTimers.forEach((id) => window.clearTimeout(id));
  pendingTimers = [];
  [50, 140, 320, 620, 1000, 1700, 2800].forEach((delay) => {
    pendingTimers.push(
      window.setTimeout(() => {
        if (routeFocusPending) focusInitialIfNeeded();
      }, delay),
    );
  });
  window.setTimeout(() => focusInitialIfNeeded(), 0);
}

function moveFocus(dir: Direction, options: { sound?: boolean } = {}): void {
  if (!isBigPicture()) return;
  const scope = getScope();
  let candidates = collectCandidates(scope);
  if (!candidates.length) return;

  const activeEl = document.activeElement;
  const active = activeEl instanceof HTMLElement ? activeEl : null;

  // Sliders are adjusted with Left/Right instead of being skipped. At the
  // min/max edge the key falls through so focus can leave the slider.
  if (
    active &&
    isRangeInput(active) &&
    (dir === 'left' || dir === 'right') &&
    !rangeAtEdge(active, dir)
  ) {
    adjustRange(active, dir);
    return;
  }

  const horizontal = dir === 'left' || dir === 'right';
  const activeInHeader = !!active?.closest('.sidebar');
  const activeInContent = !!active?.closest('main');
  // Left/Right stays inside the content zone; Up/Down bridges to the header.
  if (horizontal && active && !activeInHeader) {
    candidates = candidates.filter((el) => !el.closest('.sidebar'));
  }

  // Vertical navigation stays inside the page first: Up from the catalog goes
  // to the hero actions (Home) or to the controls above the current section;
  // only then does it reach the global header. Down from the header enters
  // Home's hero actions instead of jumping straight into the poster rail.
  if (active && active !== document.body && scope === document) {
    if (dir === 'up' && activeInContent) {
      let pool = candidates.filter((el) => el.closest('main'));
      if (active.closest('.hm-catalog')) {
        const copyPool = pool.filter((el) => el.closest('.hm-copy'));
        if (copyPool.length) pool = copyPool;
      }
      const ar = active.getBoundingClientRect();
      const above = pool.filter(
        (el) => el !== active && el.getBoundingClientRect().bottom <= ar.top + 6,
      );
      const next = pickCandidate(above, active, dir, false);
      if (next) {
        focusElement(next, options);
        return;
      }
    } else if (dir === 'down' && activeInHeader) {
      const ar = active.getBoundingClientRect();
      const homeCopy = candidates.filter(
        (el) =>
          el.closest('.hm-copy') &&
          !el.closest('.sidebar') &&
          el.getBoundingClientRect().top >= ar.bottom - 6,
      );
      if (homeCopy.length) {
        const next = pickCandidate(homeCopy, active, dir, false);
        if (next) {
          focusElement(next, options);
          return;
        }
      }
    }
  }

  const group = active && scope === document ? focusGroup(active) : null;
  const constrained = horizontal && group;
  if (constrained && group) {
    candidates = candidates.filter((el) => focusGroup(el) === group);
  }

  if (active && active !== document.body && candidates.includes(active)) {
    const next = pickCandidate(candidates, active, dir, Boolean(constrained));
    if (next) {
      focusElement(next, options);
    } else if (constrained && group) {
      // Horizontal rails wrap end-to-start so long TV shelves are quicker to
      // traverse with a D-pad / stick.
      const members = candidates
        .filter((el) => el !== active)
        .sort((a, b) => a.getBoundingClientRect().left - b.getBoundingClientRect().left);
      const wrapped = dir === 'right' ? members[0] : members[members.length - 1];
      if (wrapped) focusElement(wrapped, options);
    } else if (active.closest('.vp') && !active.classList.contains('vp')) {
      // At the edge of the player controls hand focus back to the video surface.
      const player = document.querySelector<HTMLElement>('.vp');
      if (player && active !== player) {
        clearSpatialFocus();
        player.focus({ preventScroll: true });
        player.setAttribute('data-spatial-focus', '');
      }
    }
    return;
  }

  if (active && active !== document.body) {
    const origin = active.getBoundingClientRect();
    if (origin.width >= 2 && origin.height >= 2) {
      const next = pickCandidate(candidates, active, dir, false);
      if (next) {
        focusElement(next, options);
        return;
      }
    }
  }

  const start = initialCandidate(scope);
  if (start) {
    focusElement(start, options);
    return;
  }
  const fallback = dir === 'up' || dir === 'left' ? candidates[candidates.length - 1] : candidates[0];
  focusElement(fallback, options);
}

// ------------------------------------------------------------------ input events

function sendSyntheticKey(key: string): void {
  const target =
    document.activeElement instanceof HTMLElement ? document.activeElement : document.body;
  target.dispatchEvent(new KeyboardEvent('keydown', { key, bubbles: true, cancelable: true }));
}

function switchTab(direction: number): void {
  if (bp.quickAccessOpen || bp.oskOpen) return;
  window.dispatchEvent(new CustomEvent('vesper:switch-tab', { detail: direction }));
  playUiSound('tab');
  pulseHaptics('tab');
}

function onKeydown(event: KeyboardEvent): void {
  if (event.defaultPrevented || event.altKey || event.ctrlKey || event.metaKey) return;
  if (!isBigPicture()) return;

  const rawKey = event.key || '';
  const key = normalizeNavigationKey(event);

  // Any real key press switches the shell to keyboard hints.
  if (event.isTrusted) {
    setInputMode('keyboard');
    routeFocusPending = false;
  }

  // Some Android TV remotes report DPAD_CENTER/Select instead of a native
  // Enter that would activate the focused control; click it ourselves.
  if (key === 'Enter' && rawKey !== 'Enter' && rawKey !== ' ' && !bp.oskOpen) {
    if (isTextField(event.target)) {
      event.preventDefault();
      unlockAudio();
      openOskFor(event.target);
      return;
    }
    if (!isEditableTarget(event.target)) {
      event.preventDefault();
      unlockAudio();
      activateFocusedGamepad();
      return;
    }
  }

  // Escape: leave a text field first; overlays/views handle the rest.
  if (key === 'Escape') {
    if (isEditableTarget(event.target) && !isRangeInput(event.target as Element | null)) {
      const target = event.target as HTMLElement;
      if (!(target instanceof HTMLSelectElement)) {
        event.preventDefault();
        target.blur();
        return;
      }
    }
    return;
  }

  // Physical keyboard still types into the on-screen keyboard preview.
  if (bp.oskOpen && event.isTrusted && !event.ctrlKey && !event.metaKey && !event.altKey) {
    if (rawKey.length === 1 && rawKey !== ' ') {
      event.preventDefault();
      unlockAudio();
      oskInsert(rawKey);
      playUiSound('move');
      return;
    }
    if (rawKey === 'Backspace') {
      event.preventDefault();
      unlockAudio();
      oskBackspace();
      playUiSound('move');
      return;
    }
  }

  // Quick Access / tabs / on-screen keyboard.
  if (key === 'F1') {
    event.preventDefault();
    unlockAudio();
    toggleQuickAccess();
    return;
  }
  if (key === 'F2' && isTextField(event.target)) {
    event.preventDefault();
    openOskFor(event.target);
    return;
  }
  if ((key === 'PageUp' || key === 'PageDown') && !isEditableTarget(event.target)) {
    event.preventDefault();
    unlockAudio();
    switchTab(key === 'PageDown' ? 1 : -1);
    return;
  }
  // On real Android TV boxes, OK/Enter on a text field opens our on-screen
  // keyboard; desktop forms keep native Enter (submit / newline).
  if (key === 'Enter' && event.isTrusted && isActualTv() && isTextField(event.target) && !bp.oskOpen) {
    event.preventDefault();
    openOskFor(event.target);
    return;
  }

  // Long press (hold Enter / Space) on an episode or track adds it to the
  // queue; a short press still activates it (plays). We take over the key so
  // the browser does not click the card on keydown before we know the intent.
  if ((key === 'Enter' || key === ' ') && !isEditableTarget(event.target)) {
    if (keyHold) {
      if (key === keyHold.key) event.preventDefault();
      return;
    }
    const active = document.activeElement instanceof HTMLElement ? document.activeElement : null;
    const target = !event.repeat ? queueActionFor(active) : null;
    if (active && target) {
      event.preventDefault();
      unlockAudio();
      const hold: KeyHold = {
        el: active,
        target,
        key,
        fired: false,
        timer: window.setTimeout(() => {
          if (!keyHold || keyHold !== hold || hold.fired) return;
          hold.fired = true;
          if (document.contains(hold.target)) hold.target.click();
          playUiSound('confirm');
          pulseHaptics('confirm');
        }, LONG_PRESS_MS),
      };
      keyHold = hold;
      return;
    }
  }

  // Confirm feedback for native Enter/Space activation (pointer clicks are
  // handled by the document click listener below).
  if ((key === 'Enter' || key === ' ') && !event.defaultPrevented) {
    const el = document.activeElement;
    if (
      el instanceof HTMLElement &&
      el !== document.body &&
      !isEditableTarget(el) &&
      el.matches('button, a[href], [role="button"], [role="link"], [role="switch"], .hm-card')
    ) {
      unlockAudio();
      playUiSound('confirm');
      pulseHaptics('confirm');
    }
  }

  const dir = DIR_KEYS[key];
  if (!dir) return;

  // Cinema player: arrows on the video surface belong to the player itself.
  if (root().classList.contains('vesper-cinema')) {
    const active = document.activeElement;
    if (
      !(active instanceof HTMLElement) ||
      !active.closest('.vp') ||
      active.classList.contains('vp')
    ) {
      return;
    }
  }
  if (document.querySelector('.handoff-stage.is-entered, .wheel-layer')) return;

  // Range sliders: Left/Right adjust; at the min/max edge they leave the
  // slider; Up/Down leave it immediately.
  if (isRangeInput(event.target)) {
    if (dir === 'left' || dir === 'right') {
      if (!rangeAtEdge(event.target, dir)) {
        event.preventDefault();
        unlockAudio();
        adjustRange(event.target, dir);
        return;
      }
    }
  } else if (isEditableTarget(event.target)) {
    const el = event.target;
    const singleLine =
      el instanceof HTMLInputElement &&
      !['range', 'checkbox', 'radio', 'button', 'submit', 'reset'].includes(el.type);
    if (!singleLine || (dir !== 'up' && dir !== 'down')) return;
  }

  event.preventDefault();
  unlockAudio();
  moveFocus(dir);
}

function onKeyup(event: KeyboardEvent): void {
  if (
    rangeHold &&
    isRangeInput(event.target) &&
    (event.key === 'ArrowLeft' || event.key === 'ArrowRight' || event.key === 'ArrowUp' || event.key === 'ArrowDown')
  ) {
    resetRangeHold(event.target);
  }
  if (!keyHold || event.key !== keyHold.key) return;
  window.clearTimeout(keyHold.timer);
  const { el, fired } = keyHold;
  keyHold = null;
  event.preventDefault();
  if (fired) return;
  // Released before the long-press threshold: normal activation.
  if (document.contains(el)) {
    unlockAudio();
    el.click();
    playUiSound('confirm');
    pulseHaptics('confirm');
  }
}

interface PointerHold {
  target: HTMLElement;
  queue: HTMLElement;
  timer: number;
  fired: boolean;
}
let pointerHold: PointerHold | null = null;
let swallowClickUntil = 0;
let swallowClickTarget: HTMLElement | null = null;

function endPointerHold(): void {
  if (!pointerHold) return;
  window.clearTimeout(pointerHold.timer);
  pointerHold = null;
}

function onPointerUp(): void {
  endPointerHold();
}

function onPointerCancel(): void {
  endPointerHold();
}

function onSuppressClick(event: MouseEvent, capture = false): void {
  if (!swallowClickTarget || performance.now() > swallowClickUntil) return;
  if (event.target instanceof Node && swallowClickTarget.contains(event.target)) {
    event.stopPropagation();
    event.preventDefault();
    if (capture) {
      swallowClickTarget = null;
      swallowClickUntil = 0;
    }
  }
}

/** Hold the mouse/touch on an episode or track (~520 ms) to add it to the queue. */
function onPointerDown(event: PointerEvent): void {
  const target = event.target as HTMLElement | null;
  if (target && target.closest('.window-chrome')) return;
  if (keyHold) {
    window.clearTimeout(keyHold.timer);
    keyHold = null;
  }
  endPointerHold();
  clearSpatialFocus();
  routeFocusPending = false;
  if (isBigPicture()) {
    setInputMode(event.pointerType === 'touch' ? 'touch' : 'mouse');
  }
  if (!isBigPicture() || event.button !== 0) return;
  const media = target?.closest<HTMLElement>('.episode-main, .track-main') ?? null;
  const queue = queueActionFor(media);
  if (!media || !queue) return;
  const hold: PointerHold = {
    target: media,
    queue,
    fired: false,
    timer: window.setTimeout(() => {
      if (pointerHold !== hold || hold.fired) return;
      hold.fired = true;
      swallowClickTarget = hold.target;
      swallowClickUntil = performance.now() + 700;
      if (document.contains(hold.queue)) hold.queue.click();
      playUiSound('confirm');
      pulseHaptics('confirm');
    }, LONG_PRESS_MS),
  };
  pointerHold = hold;
}

let lastPointerModeAt = 0;

function onPointerMove(event: PointerEvent): void {
  if (!isBigPicture()) return;
  if (event.pointerType === 'touch') return;
  const now = performance.now();
  if (now - lastPointerModeAt < 80) return;
  lastPointerModeAt = now;
  if (bp.inputMode !== 'mouse') setInputMode('mouse');
}

function onDocumentClick(event: MouseEvent): void {
  if (!isBigPicture()) return;
  // Android TV remote OK (DPAD_CENTER) on an already-focused text input does
  // not produce Enter; reopen our on-screen keyboard from the click instead.
  const field =
    event.target instanceof Element ? event.target.closest<HTMLElement>('input, textarea') : null;
  if (
    field &&
    isActualTv() &&
    isTextField(field) &&
    !bp.oskOpen &&
    !isOskRestoringFocus() &&
    (!field.hasAttribute('readonly') || field.hasAttribute('data-vesper-tv-field')) &&
    !(field as HTMLInputElement).disabled
  ) {
    openOskFor(field as OskField);
    return;
  }
  // event.detail === 0 covers keyboard/gamepad programmatic clicks (already
  // handled above / in activateFocusedGamepad): only real pointer clicks here.
  if (event.detail === 0) return;
  const target =
    event.target instanceof Element
      ? event.target.closest(
          'button, a[href], [role="button"], [role="link"], [role="switch"], .hm-card, input[type="checkbox"], input[type="radio"], select',
        )
      : null;
  if (!target || target.closest('.window-chrome')) return;
  if (target instanceof HTMLButtonElement && target.disabled) return;
  setInputMode('mouse');
  unlockAudio();
  playUiSound('confirm');
  pulseHaptics('confirm');
}

function onFocusIn(event: FocusEvent): void {
  const target = event.target instanceof HTMLElement ? event.target : null;
  document.querySelectorAll<HTMLElement>('[data-spatial-focus]').forEach((el) => {
    if (el !== target) el.removeAttribute('data-spatial-focus');
  });
  if (target && target !== document.body) {
    markTvTextField(target);
    rememberFocus(target);
  }
}

/**
 * Android TV: keep native text inputs readonly so focusing them never raises
 * the system IME (Latin only and it swallows the remote's DPAD_CENTER). With
 * readonly, DPAD_CENTER/Enter reach the page as Enter and open our own OSK,
 * which writes values through the native setter. Applied to fields created
 * later (Vue views, dialogs) through the mutation observer in init.
 */
function markTvTextField(el: HTMLElement): void {
  if (!isActualTv() || !isBigPicture()) return;
  if (!isTextField(el) || el.hasAttribute('data-vesper-tv-field')) return;
  // Genuinely read-only fields must stay non-editable and never open the OSK.
  if (el.hasAttribute('readonly')) return;
  if (el instanceof HTMLInputElement && el.disabled) return;
  el.setAttribute('readonly', '');
  el.setAttribute('data-vesper-tv-field', '');
}

function markTvTextFields(root: ParentNode = document): void {
  if (!isActualTv() || !isBigPicture()) return;
  if (root instanceof HTMLElement && isTextField(root)) markTvTextField(root);
  root.querySelectorAll<HTMLElement>('input, textarea').forEach(markTvTextField);
}

let tvFieldObserver: MutationObserver | null = null;

/** Horizontal rails: a regular vertical mouse wheel scrolls them sideways. */
const WHEEL_RAIL_SELECTOR = [
  '.hm-strip',
  '.lib-rail',
  '.episode-list',
  '.more-row',
  '.cast-row',
  '.tv-links',
  '.tv-settings-tabs',
  '.tv-dock-tabs',
  '.season-tabs',
  '.device-list',
].join(',');

interface SmoothScrollState {
  target: number;
  raf: number;
  last: number;
}
const smoothScrolls = new WeakMap<HTMLElement, SmoothScrollState>();

/** Eased wheel scrolling (one rAF loop per element) instead of jerky jumps. */
function smoothScrollBy(el: HTMLElement, axis: 'x' | 'y', delta: number): boolean {
  const max =
    axis === 'x'
      ? Math.max(0, el.scrollWidth - el.clientWidth)
      : Math.max(0, el.scrollHeight - el.clientHeight);
  if (max <= 0 || delta === 0) return false;
  const current = axis === 'x' ? el.scrollLeft : el.scrollTop;
  let state = smoothScrolls.get(el);
  if (!state) {
    state = { target: current, raf: 0, last: 0 };
    smoothScrolls.set(el, state);
  }
  // Between gestures (or after a drag) start from the real position.
  if (!state.raf) state.target = current;
  state.target = Math.min(max, Math.max(0, state.target + delta));
  if (!state.raf) {
    state.last = performance.now();
    const step = (now: number) => {
      const s = state as SmoothScrollState;
      const dt = Math.min(64, Math.max(1, now - s.last));
      s.last = now;
      const cur = axis === 'x' ? el.scrollLeft : el.scrollTop;
      const diff = s.target - cur;
      if (Math.abs(diff) < 0.6) {
        if (axis === 'x') el.scrollLeft = s.target;
        else el.scrollTop = s.target;
        s.raf = 0;
        return;
      }
      // Exponential ease-out: quick start, soft landing, frame-rate independent.
      const alpha = 1 - Math.exp(-dt / 70);
      const next = cur + diff * alpha;
      if (axis === 'x') el.scrollLeft = next;
      else el.scrollTop = next;
      s.raf = window.requestAnimationFrame(step);
    };
    state.raf = window.requestAnimationFrame(step);
  }
  return true;
}

function findVerticalScroller(start: Element | null): HTMLElement | null {
  let el: HTMLElement | null =
    start instanceof HTMLElement ? start : start?.parentElement ?? null;
  while (el && el !== document.body && el !== document.documentElement) {
    if (el.scrollHeight > el.clientHeight + 2) {
      const oy = getComputedStyle(el).overflowY;
      if (oy === 'auto' || oy === 'scroll' || oy === 'overlay') return el;
    }
    el = el.parentElement;
  }
  return null;
}

function onWheel(event: WheelEvent): void {
  if (!isBigPicture() || event.ctrlKey || event.metaKey || event.defaultPrevented) return;
  if (bp.quickAccessOpen || bp.oskOpen) return;
  const target = event.target instanceof Element ? event.target : null;
  if (!target) return;
  if (target.closest('.quick-access, .osk, .vp, .queue-panel, .tv-menu, .hm-menu, .modal-backdrop, [role="menu"]')) return;
  // Horizontal trackpad/shift+wheel gestures keep their native direction.
  if (Math.abs(event.deltaY) <= Math.abs(event.deltaX) * 1.1) return;
  const isPagePixels = event.deltaMode === 0;
  const rail = target.closest<HTMLElement>(WHEEL_RAIL_SELECTOR);
  if (rail && rail.scrollWidth > rail.clientWidth + 4) {
    const amount = isPagePixels ? event.deltaY : event.deltaY * (event.deltaMode === 2 ? rail.clientWidth : 42);
    if (smoothScrollBy(rail, 'x', amount)) {
      event.preventDefault();
      return;
    }
  }
  const scroller = findVerticalScroller(target);
  if (scroller) {
    const amount = isPagePixels
      ? event.deltaY
      : event.deltaY * (event.deltaMode === 2 ? scroller.clientHeight : 42);
    if (smoothScrollBy(scroller, 'y', amount)) event.preventDefault();
  }
}

// ------------------------------------------------------------------- gamepad

function connectedGamepads(): Gamepad[] {
  if (typeof navigator.getGamepads !== 'function') return [];
  const result: Gamepad[] = [];
  try {
    for (const pad of navigator.getGamepads()) {
      if (pad && pad.connected) result.push(pad);
    }
  } catch {
    /* ignore */
  }
  return result;
}

function buttonPressed(pad: Gamepad, index: number): boolean {
  const button = pad.buttons[index];
  return Boolean(button && (button.pressed || button.value > 0.5));
}

function gamepadDirection(pad: Gamepad): Direction | null {
  const ax = pad.axes[0] ?? 0;
  const ay = pad.axes[1] ?? 0;
  let vertical = 0;
  let horizontal = 0;
  if (buttonPressed(pad, 12)) vertical = -1;
  else if (buttonPressed(pad, 13)) vertical = 1;
  if (buttonPressed(pad, 14)) horizontal = -1;
  else if (buttonPressed(pad, 15)) horizontal = 1;
  if (vertical === 0 && Math.abs(ay) > GAMEPAD_DEADZONE) vertical = ay < 0 ? -1 : 1;
  if (horizontal === 0 && Math.abs(ax) > GAMEPAD_DEADZONE) horizontal = ax < 0 ? -1 : 1;
  if (vertical !== 0 && horizontal !== 0) {
    if (Math.abs(ax) > Math.abs(ay) + 0.15) vertical = 0;
    else horizontal = 0;
  }
  if (vertical < 0) return 'up';
  if (vertical > 0) return 'down';
  if (horizontal < 0) return 'left';
  if (horizontal > 0) return 'right';
  return null;
}

function triggerBpAction(kind: 'x' | 'y'): void {
  const scope = getScope();
  const host: ParentNode = scope === document ? document : scope;
  const candidates = collectCandidates(scope);
  const el = Array.from(host.querySelectorAll<HTMLElement>(`[data-bp-action="${kind}"]`)).find(
    (node) => candidates.includes(node) && isVisible(node),
  );
  if (!el) return;
  el.click();
  playUiSound('confirm');
  pulseHaptics('confirm');
}

function activateFocusedGamepad(): void {
  const scope = getScope();
  const candidates = collectCandidates(scope);
  let el = document.activeElement instanceof HTMLElement ? document.activeElement : null;

  if (!el || el === document.body || !candidates.includes(el)) {
    focusInitialIfNeeded(true);
    el = document.activeElement instanceof HTMLElement ? document.activeElement : null;
    if (!el || el === document.body) return;
  }

  // Text fields open the on-screen keyboard instead of the native IME.
  if (isTextField(el)) {
    openOskFor(el);
    return;
  }
  if (isRangeInput(el)) return;

  const isPlayerSurface =
    el.classList.contains('vp') ||
    (root().classList.contains('vesper-cinema') && !el.closest('.vp'));

  if (!isPlayerSurface && el.matches('button, a[href], input, select, textarea, [role="button"], [role="link"], [role="tab"], [role="switch"]')) {
    el.click();
    playUiSound('confirm');
    pulseHaptics('confirm');
    return;
  }

  sendSyntheticKey('Enter');
  playUiSound('confirm');
  pulseHaptics('confirm');
}

function gamepadDirectionAction(dir: Direction): void {
  unlockAudio();
  // Cinema: while the video surface itself is focused the player handles
  // arrows (seek / volume / show controls).
  if (root().classList.contains('vesper-cinema')) {
    const active = document.activeElement;
    if (
      !(active instanceof HTMLElement) ||
      !active.closest('.vp') ||
      active.classList.contains('vp')
    ) {
      sendSyntheticKey(DIR_EVENT_KEYS[dir]);
      return;
    }
  }
  const active = document.activeElement;
  if (isRangeInput(active) && (dir === 'left' || dir === 'right')) {
    adjustRange(active, dir);
    return;
  }
  moveFocus(dir);
}

function handleGamepadBack(): void {
  const overlayFeedback = bp.quickAccessOpen || bp.oskOpen;
  sendSyntheticKey('Escape');
  if (!overlayFeedback) {
    playUiSound('back');
    pulseHaptics('back');
  }
}

function gamepadVolumeStep(direction: -1 | 1): void {
  const player = usePlayerStore();
  const current = Math.round(player.status.volume);
  const next = Math.max(0, Math.min(100, current + direction * GAMEPAD_VOLUME_STEP));
  unlockAudio();
  showVolumeHud(next);
  if (next === current) return;
  void player.setVolume(next);
  playUiSound('move');
  pulseHaptics('move');
}

function pollGamepads(): void {
  if (!isBigPicture()) return;
  const pads = connectedGamepads();
  if (!pads.length) {
    padStates.clear();
    return;
  }
  const now = performance.now();
  const seen = new Set<number>();

  for (const pad of pads) {
    seen.add(pad.index);
    const dir = gamepadDirection(pad);
    const buttons: boolean[] = [];
    for (let i = 0; i < GAMEPAD_BUTTON_COUNT; i += 1) buttons[i] = buttonPressed(pad, i);
    const anyPressed = buttons.some(Boolean);

    if (dir || anyPressed) {
      if (bp.inputMode !== 'gamepad') setInputMode('gamepad');
    }

    const state: PadState = padStates.get(pad.index) ?? {
      dir: null,
      nextAt: 0,
      startedAt: 0,
      buttons: new Array<boolean>(GAMEPAD_BUTTON_COUNT).fill(false),
      hold: null,
      volDir: 0,
      volNextAt: 0,
    };
    const prev = state.buttons;
    const edge = (index: number): boolean => Boolean(buttons[index] && !prev[index]);

    // Direction repeat with acceleration (stick and d-pad alike).
    if (dir) {
      if (state.dir !== dir) {
        state.dir = dir;
        state.startedAt = now;
        state.nextAt = now + STICK_INITIAL_DELAY_MS;
        gamepadDirectionAction(dir);
      } else if (now >= state.nextAt) {
        const held = now - state.startedAt;
        const interval =
          held > 1200
            ? STICK_TURBO_INTERVAL_MS
            : held > 600
              ? STICK_FAST_INTERVAL_MS
              : STICK_INTERVAL_MS;
        state.nextAt = now + interval;
        gamepadDirectionAction(dir);
      }
    } else {
      state.dir = null;
    }

    if (edge(0)) {
      unlockAudio();
      const active = document.activeElement instanceof HTMLElement ? document.activeElement : null;
      const queueTarget = queueActionFor(active);
      if (queueTarget) {
        // Defer activation: short press plays the episode/track, long press
        // adds it to the queue (with the familiar confirm pulse).
        state.hold = { target: queueTarget, start: now, fired: false };
      } else {
        activateFocusedGamepad();
      }
    }
    if (state.hold) {
      if (buttons[0]) {
        if (!state.hold.fired && now - state.hold.start >= LONG_PRESS_MS) {
          state.hold.fired = true;
          if (document.contains(state.hold.target)) state.hold.target.click();
          playUiSound('confirm');
          pulseHaptics('confirm');
        }
      } else {
        const fired = state.hold.fired;
        state.hold = null;
        if (!fired) activateFocusedGamepad();
      }
    }
    if (edge(1) || edge(8)) {
      handleGamepadBack();
    }
    if (edge(2)) {
      unlockAudio();
      triggerBpAction('x');
    }
    if (edge(3)) {
      unlockAudio();
      triggerBpAction('y');
    }
    // Shoulder petals / triggers (LB/RB, LT/RT) and extra paddles adjust
    // volume in 5% steps; holding repeats after a short delay.
    const volDownHeld = GAMEPAD_VOLUME_DOWN.some((index) => buttons[index]);
    const volUpHeld = GAMEPAD_VOLUME_UP.some((index) => buttons[index]);
    const volDir: -1 | 0 | 1 = volDownHeld === volUpHeld ? 0 : volUpHeld ? 1 : -1;
    const volDownEdge = GAMEPAD_VOLUME_DOWN.some((index) => edge(index));
    const volUpEdge = GAMEPAD_VOLUME_UP.some((index) => edge(index));
    if (volDownEdge || volUpEdge) {
      const step: -1 | 1 = volDir !== 0 ? volDir : volUpEdge ? 1 : -1;
      gamepadVolumeStep(step);
      state.volDir = step;
      state.volNextAt = now + GAMEPAD_VOLUME_DELAY_MS;
    } else if (volDir !== 0 && state.volDir === volDir) {
      if (now >= state.volNextAt) {
        gamepadVolumeStep(volDir);
        state.volNextAt = now + GAMEPAD_VOLUME_REPEAT_MS;
      }
    } else if (volDir === 0) {
      state.volDir = 0;
    }
    if (edge(9) || edge(16)) {
      unlockAudio();
      if (!bp.oskOpen) toggleQuickAccess();
    }

    state.buttons = buttons;
    padStates.set(pad.index, state);
  }

  for (const index of padStates.keys()) {
    if (!seen.has(index)) padStates.delete(index);
  }
}

function ensureGamepadLoop(): void {
  if (gamepadTimer == null && typeof navigator.getGamepads === 'function' && isBigPicture()) {
    gamepadTimer = window.setInterval(pollGamepads, GAMEPAD_POLL_MS);
  }
}

function onGamepadConnected(): void {
  if (!isBigPicture()) return;
  setInputMode('gamepad');
  ensureGamepadLoop();
}

// ------------------------------------------------------------ observer & init

function onHashChange(): void {
  if (!isBigPicture()) return;
  scheduleInitialFocus();
}

function startObserver(): void {
  if (focusObserver || typeof MutationObserver === 'undefined') return;
  focusObserver = new MutationObserver(() => {
    if (!routeFocusPending) return;
    if (mutationTimer != null) return;
    mutationTimer = window.setTimeout(() => {
      mutationTimer = null;
      if (routeFocusPending) focusInitialIfNeeded();
    }, 90);
  });
  if (document.body) {
    focusObserver.observe(document.body, { childList: true, subtree: true });
  }
}

function defaultInputMode(): InputMode {
  if (typeof document === 'undefined') return 'keyboard';
  if (!isBigPicture()) return 'touch';
  if (connectedGamepads().length) return 'gamepad';
  return 'keyboard';
}

export function initTvNavigation(): void {
  if (initialized) return;
  initialized = true;

  setInputMode(defaultInputMode());
  window.addEventListener('keydown', onKeydown);
  window.addEventListener('keyup', onKeyup);
  window.addEventListener('pointerup', onPointerUp, true);
  window.addEventListener('pointercancel', onPointerCancel, true);
  document.addEventListener('click', (event) => onSuppressClick(event, true), true);
  document.addEventListener('click', onSuppressClick);
  document.addEventListener('pointerdown', onPointerDown, true);
  window.addEventListener('pointermove', onPointerMove, { passive: true });
  document.addEventListener('click', onDocumentClick);
  document.addEventListener('focusin', onFocusIn, true);
  window.addEventListener('hashchange', onHashChange);
  window.addEventListener('wheel', onWheel, { passive: false });

  if (typeof navigator.getGamepads === 'function') {
    window.addEventListener('gamepadconnected', onGamepadConnected);
    ensureGamepadLoop();
  }

  if (!isBigPicture()) return;
  startObserver();
  scheduleInitialFocus();
  if (isActualTv()) {
    markTvTextFields();
    if (typeof MutationObserver !== 'undefined' && document.body) {
      tvFieldObserver = new MutationObserver(() => markTvTextFields());
      tvFieldObserver.observe(document.body, { childList: true, subtree: true });
    }
  }
  [400, 1000, 2000].forEach((delay) => {
    window.setTimeout(() => {
      if (routeFocusPending) focusInitialIfNeeded();
    }, delay);
  });
}

/** Exposed for tests/automation: move focus as if an arrow key was pressed. */
export function moveSpatialFocus(direction: Direction, options: { sound?: boolean } = { sound: false }): void {
  moveFocus(direction, options);
}

/** Navigate programmatically (e.g. after a view finishes loading), keeping user focus. */
export function requestInitialFocus(): void {
  focusInitialIfNeeded();
}

/** Restore focus after closing an overlay (Quick Access etc.). */
export function restoreQuickAccessFocus(): void {
  const target = getQuickAccessReturnFocus();
  if (target && document.contains(target) && isVisible(target)) {
    focusElement(target, { sound: false });
    return;
  }
  focusInitialIfNeeded(true);
}

export { focusInitialSpatial };
