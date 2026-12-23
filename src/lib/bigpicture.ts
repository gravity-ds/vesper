/**
 * Shared Big Picture shell state: input mode, Quick Access overlay and the
 * on-screen keyboard bridge. Plain reactive state (no Pinia) so the focus
 * engine, HUD and views can all read it without component coupling.
 */
import { reactive } from 'vue';
import { playUiSound, pulseHaptics, unlockAudio } from './feedback';

export type InputMode = 'keyboard' | 'gamepad' | 'mouse' | 'touch';

export const bp = reactive({
  inputMode: 'keyboard' as InputMode,
  quickAccessOpen: false,
  oskOpen: false,
  /** Transient volume OSD (percent) shown after gamepad volume keys. */
  volumeHud: null as number | null,
});

let volumeHudTimer: number | undefined;

export function showVolumeHud(percent: number): void {
  if (typeof window === 'undefined') return;
  bp.volumeHud = Math.max(0, Math.min(100, Math.round(percent)));
  if (volumeHudTimer !== undefined) window.clearTimeout(volumeHudTimer);
  volumeHudTimer = window.setTimeout(() => {
    volumeHudTimer = undefined;
    bp.volumeHud = null;
  }, 1400);
}

export function isBigPicture(): boolean {
  return typeof document !== 'undefined' && document.documentElement.classList.contains('platform-bigpicture');
}

export function isActualTv(): boolean {
  return typeof document !== 'undefined' && document.documentElement.classList.contains('platform-tv');
}

export function setInputMode(mode: InputMode): void {
  if (bp.inputMode === mode) {
    if (typeof document !== 'undefined' && !document.documentElement.classList.contains(`input-${mode}`)) {
      const root = document.documentElement;
      root.classList.remove('input-keyboard', 'input-gamepad', 'input-mouse', 'input-touch');
      root.classList.add(`input-${mode}`);
    }
    return;
  }
  bp.inputMode = mode;
  if (typeof document === 'undefined') return;
  const root = document.documentElement;
  root.classList.remove('input-keyboard', 'input-gamepad', 'input-mouse', 'input-touch');
  root.classList.add(`input-${mode}`);
}

// ------------------------------------------------------------ Quick Access

let quickAccessReturnFocus: HTMLElement | null = null;

export function getQuickAccessReturnFocus(): HTMLElement | null {
  return quickAccessReturnFocus;
}

export function toggleQuickAccess(force?: boolean): void {
  if (bp.oskOpen) return;
  const next = force ?? !bp.quickAccessOpen;
  if (next === bp.quickAccessOpen) return;
  if (next) {
    const active = document.activeElement;
    quickAccessReturnFocus = active instanceof HTMLElement && active !== document.body ? active : null;
    bp.quickAccessOpen = true;
    unlockAudio();
    playUiSound('open');
    pulseHaptics('open');
  } else {
    bp.quickAccessOpen = false;
    playUiSound('close');
    pulseHaptics('close');
  }
}

// -------------------------------------------------------- on-screen keyboard

export type OskField = HTMLInputElement | HTMLTextAreaElement;

let oskInput: OskField | null = null;
let oskOriginal = '';
let oskRestoringFocus = false;

/** True while closeOsk() hands focus back to the edited field. */
export function isOskRestoringFocus(): boolean {
  return oskRestoringFocus;
}

const TEXT_INPUT_TYPES = new Set(['text', 'search', 'url', 'email', 'password', 'tel']);

export function isTextField(el: EventTarget | null): el is HTMLInputElement | HTMLTextAreaElement {
  if (!el) return false;
  if (el instanceof HTMLTextAreaElement) return true;
  if (el instanceof HTMLInputElement) {
    const type = (el.getAttribute('type') ?? 'text').toLowerCase();
    return TEXT_INPUT_TYPES.has(type);
  }
  return false;
}

export function getOskInput(): OskField | null {
  return oskInput;
}

export function getOskOriginal(): string {
  return oskOriginal;
}

export function setNativeInputValue(input: OskField, value: string): void {
  const proto = input instanceof HTMLTextAreaElement ? HTMLTextAreaElement.prototype : HTMLInputElement.prototype;
  const setter = Object.getOwnPropertyDescriptor(proto, 'value')?.set;
  if (setter) setter.call(input, value);
  else input.value = value;
  input.dispatchEvent(new Event('input', { bubbles: true }));
}

export function openOskFor(input: OskField): void {
  if (bp.oskOpen) return;
  oskInput = input;
  oskOriginal = input.value;
  bp.oskOpen = true;
  unlockAudio();
  playUiSound('open');
  pulseHaptics('open');
  input.blur();
}

function focusSpatially(el: HTMLElement): void {
  document.querySelectorAll<HTMLElement>('[data-spatial-focus]').forEach((node) => {
    if (node !== el) node.removeAttribute('data-spatial-focus');
  });
  try {
    el.focus({ preventScroll: true });
  } catch {
    el.focus();
  }
  el.setAttribute('data-spatial-focus', '');
}

export function closeOsk(commit: boolean): void {
  if (!bp.oskOpen) return;
  const input = oskInput;
  if (input && !commit) {
    setNativeInputValue(input, oskOriginal);
  }
  oskInput = null;
  oskOriginal = '';
  bp.oskOpen = false;
  playUiSound('close');
  pulseHaptics('close');
  if (input && document.contains(input)) {
    window.setTimeout(() => {
      if (bp.oskOpen) return;
      oskRestoringFocus = true;
      focusSpatially(input);
      window.setTimeout(() => {
        oskRestoringFocus = false;
      }, 0);
    }, 40);
  }
}

export function oskValue(): string {
  return oskInput?.value ?? '';
}

export function oskInsert(text: string): void {
  const input = oskInput;
  if (!input) return;
  const value = input.value;
  const start = input.selectionStart ?? value.length;
  const end = input.selectionEnd ?? value.length;
  const next = value.slice(0, start) + text + value.slice(end);
  setNativeInputValue(input, next);
  const pos = start + text.length;
  try {
    input.setSelectionRange(pos, pos);
  } catch {
    /* some input types disallow selection */
  }
}

export function oskBackspace(): void {
  const input = oskInput;
  if (!input) return;
  const value = input.value;
  const start = input.selectionStart ?? value.length;
  const end = input.selectionEnd ?? value.length;
  if (start === end && start === 0) return;
  const from = start === end ? start - 1 : start;
  const next = value.slice(0, from) + value.slice(end);
  setNativeInputValue(input, next);
  try {
    input.setSelectionRange(from, from);
  } catch {
    /* ignore */
  }
}

export function oskClear(): void {
  const input = oskInput;
  if (!input) return;
  setNativeInputValue(input, '');
}
