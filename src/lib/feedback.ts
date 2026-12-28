/**
 * Big Picture feedback: subtle synthesized UI sounds (Web Audio, no asset
 * files) and haptics (Gamepad vibrationActuator with navigator.vibrate as a
 * fallback for Android devices/remotes). Both can be toggled in Settings /
 * Quick Access and are persisted in localStorage.
 */
import { reactive } from 'vue';

export type UiFeedbackKind = 'move' | 'confirm' | 'back' | 'tab' | 'open' | 'close' | 'error';

export interface FeedbackPrefs {
  sound: boolean;
  haptics: boolean;
}

const STORAGE_KEY = 'vesper.feedback.v1';

function loadPrefs(): FeedbackPrefs {
  try {
    const raw = localStorage.getItem(STORAGE_KEY);
    if (raw) {
      const parsed = JSON.parse(raw) as Partial<FeedbackPrefs>;
      return { sound: parsed.sound !== false, haptics: parsed.haptics !== false };
    }
  } catch {
    /* ignore storage/JSON errors */
  }
  return { sound: true, haptics: true };
}

export const feedbackPrefs = reactive<FeedbackPrefs>(loadPrefs());

function persistPrefs(): void {
  try {
    localStorage.setItem(STORAGE_KEY, JSON.stringify({ ...feedbackPrefs }));
  } catch {
    /* ignore */
  }
}

// ------------------------------------------------------------------ sound

type AudioCtor = typeof AudioContext;

let audioCtx: AudioContext | null = null;
let audioUnlocked = false;

function getAudio(): AudioContext | null {
  if (typeof window === 'undefined') return null;
  const Ctor: AudioCtor | undefined =
    window.AudioContext ??
    (window as unknown as { webkitAudioContext?: AudioCtor }).webkitAudioContext;
  if (!Ctor) return null;
  try {
    if (!audioCtx) audioCtx = new Ctor();
    return audioCtx;
  } catch {
    return null;
  }
}

/** A user gesture (key, click, gamepad button) must happen before audio starts. */
export function unlockAudio(): void {
  if (audioUnlocked || !feedbackPrefs.sound) return;
  const ctx = getAudio();
  if (!ctx) return;
  audioUnlocked = true;
  if (ctx.state === 'suspended') {
    void ctx.resume().catch(() => {});
  }
}

interface ToneSpec {
  freq: number;
  to?: number;
  duration: number;
  gain: number;
  type?: OscillatorType;
  delay?: number;
}

const SOUND_MAP: Record<UiFeedbackKind, ToneSpec[]> = {
  move: [{ freq: 1280, duration: 0.032, gain: 0.014, type: 'triangle' }],
  confirm: [
    { freq: 660, duration: 0.06, gain: 0.032, type: 'sine' },
    { freq: 990, duration: 0.09, gain: 0.028, type: 'sine', delay: 0.04 },
  ],
  back: [{ freq: 560, to: 360, duration: 0.085, gain: 0.026, type: 'sine' }],
  tab: [{ freq: 820, to: 980, duration: 0.06, gain: 0.02, type: 'triangle' }],
  open: [
    { freq: 520, duration: 0.07, gain: 0.022, type: 'sine' },
    { freq: 780, duration: 0.11, gain: 0.024, type: 'sine', delay: 0.055 },
  ],
  close: [{ freq: 680, to: 440, duration: 0.085, gain: 0.022, type: 'sine' }],
  error: [
    { freq: 240, duration: 0.11, gain: 0.024, type: 'square' },
    { freq: 190, duration: 0.13, gain: 0.02, type: 'square', delay: 0.1 },
  ],
};

function playTone(ctx: AudioContext, spec: ToneSpec, baseDelay = 0): void {
  try {
    const start = ctx.currentTime + baseDelay + (spec.delay ?? 0);
    const osc = ctx.createOscillator();
    const gain = ctx.createGain();
    osc.type = spec.type ?? 'sine';
    osc.frequency.setValueAtTime(spec.freq, start);
    if (spec.to) {
      osc.frequency.exponentialRampToValueAtTime(Math.max(40, spec.to), start + spec.duration);
    }
    gain.gain.setValueAtTime(0.0001, start);
    gain.gain.exponentialRampToValueAtTime(Math.max(0.0002, spec.gain), start + 0.008);
    gain.gain.exponentialRampToValueAtTime(0.0001, start + spec.duration);
    osc.connect(gain);
    gain.connect(ctx.destination);
    osc.start(start);
    osc.stop(start + spec.duration + 0.02);
    osc.onended = () => {
      try {
        osc.disconnect();
        gain.disconnect();
      } catch {
        /* ignore */
      }
    };
  } catch {
    /* audio graph failures must never break navigation */
  }
}

export function playUiSound(kind: UiFeedbackKind): void {
  if (!feedbackPrefs.sound) return;
  const ctx = getAudio();
  if (!ctx) return;
  if (ctx.state === 'suspended') {
    void ctx.resume().catch(() => {});
  }
  for (const tone of SOUND_MAP[kind]) {
    playTone(ctx, tone);
  }
}

export function setSoundEnabled(enabled: boolean): void {
  feedbackPrefs.sound = enabled;
  persistPrefs();
  if (enabled) {
    audioUnlocked = true;
    const ctx = getAudio();
    if (ctx && ctx.state === 'suspended') void ctx.resume().catch(() => {});
    playUiSound('confirm');
  }
}

// ------------------------------------------------------------------ haptics

interface RumbleSpec {
  duration: number;
  strong: number;
  weak: number;
  vibrate: number | number[];
}

const RUMBLE_MAP: Record<UiFeedbackKind, RumbleSpec> = {
  move: { duration: 10, strong: 0, weak: 0.18, vibrate: 6 },
  confirm: { duration: 36, strong: 0.18, weak: 0.34, vibrate: 24 },
  back: { duration: 22, strong: 0.12, weak: 0.14, vibrate: 14 },
  tab: { duration: 18, strong: 0.08, weak: 0.2, vibrate: 10 },
  open: { duration: 26, strong: 0.12, weak: 0.24, vibrate: 18 },
  close: { duration: 18, strong: 0.08, weak: 0.14, vibrate: 12 },
  error: { duration: 70, strong: 0.35, weak: 0.35, vibrate: [28, 36, 28] },
};

interface PadVibrationActuator {
  playEffect?: (
    type: string,
    params: {
      startDelay?: number;
      duration: number;
      strongMagnitude: number;
      weakMagnitude: number;
    },
  ) => Promise<unknown> | void;
}

function connectedPads(): Gamepad[] {
  if (typeof navigator === 'undefined' || typeof navigator.getGamepads !== 'function') return [];
  const pads: Gamepad[] = [];
  try {
    for (const pad of navigator.getGamepads()) {
      if (pad && pad.connected) pads.push(pad);
    }
  } catch {
    /* ignore */
  }
  return pads;
}

export function pulseHaptics(kind: UiFeedbackKind, padIndex?: number): void {
  if (!feedbackPrefs.haptics || typeof navigator === 'undefined') return;
  const spec = RUMBLE_MAP[kind];
  let rumbled = false;
  for (const pad of connectedPads()) {
    if (padIndex != null && pad.index !== padIndex) continue;
    const actuator = (pad as Gamepad & { vibrationActuator?: PadVibrationActuator }).vibrationActuator;
    if (!actuator || typeof actuator.playEffect !== 'function') continue;
    try {
      const result = actuator.playEffect('dual-rumble', {
        startDelay: 0,
        duration: spec.duration,
        strongMagnitude: spec.strong,
        weakMagnitude: spec.weak,
      });
      if (result && typeof (result as Promise<unknown>).catch === 'function') {
        (result as Promise<unknown>).catch(() => {});
      }
      rumbled = true;
    } catch {
      /* ignore unsupported effect */
    }
  }
  if (!rumbled) {
    try {
      if (typeof navigator.vibrate === 'function') navigator.vibrate(spec.vibrate);
    } catch {
      /* ignore */
    }
  }
}

export function setHapticsEnabled(enabled: boolean): void {
  feedbackPrefs.haptics = enabled;
  persistPrefs();
  if (enabled) pulseHaptics('confirm');
}
