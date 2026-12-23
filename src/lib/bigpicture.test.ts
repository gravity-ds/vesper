import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import {
  bp,
  closeOsk,
  getOskInput,
  isTextField,
  oskBackspace,
  oskClear,
  oskInsert,
  openOskFor,
  setInputMode,
} from './bigpicture';
import { feedbackPrefs, setHapticsEnabled, setSoundEnabled } from './feedback';
import { computeBigPictureZoom, computeLibraryColumns } from './uiScale';

function setViewport(width: number, height: number): void {
  Object.defineProperty(window, 'innerWidth', { value: width, configurable: true });
  Object.defineProperty(window, 'innerHeight', { value: height, configurable: true });
}

describe('Big Picture responsive scale', () => {
  beforeEach(() => {
    document.documentElement.className = '';
  });

  it('is 1 on a 1280×820 desktop window and scales with 1080p / 34" 1440p / 4K', () => {
    document.documentElement.classList.add('platform-bigpicture', 'platform-desktop');

    setViewport(1280, 820);
    expect(computeBigPictureZoom()).toBe(1);

    setViewport(1920, 1080);
    expect(computeBigPictureZoom()).toBeCloseTo(1.32, 2);

    setViewport(3440, 1440);
    expect(computeBigPictureZoom()).toBeCloseTo(1.76, 2);

    setViewport(3840, 2160);
    expect(computeBigPictureZoom()).toBeCloseTo(2.63, 2);
  });

  it('keeps a 960×540 logical TV canvas on Android TV and scales 720p/1080p boxes', () => {
    document.documentElement.classList.add('platform-bigpicture', 'platform-tv', 'platform-android');

    setViewport(960, 540);
    expect(computeBigPictureZoom()).toBe(1);

    setViewport(1280, 720);
    expect(computeBigPictureZoom()).toBeCloseTo(1.33, 2);

    setViewport(1920, 1080);
    expect(computeBigPictureZoom()).toBe(2);
  });

  it('never zooms phone layouts', () => {
    document.documentElement.classList.add('platform-mobile');
    setViewport(390, 844);
    expect(computeBigPictureZoom()).toBe(1);
  });

  it('clamps very small windows to a readable minimum', () => {
    document.documentElement.classList.add('platform-bigpicture', 'platform-desktop');
    setViewport(900, 600);
    expect(computeBigPictureZoom()).toBe(0.85);
  });

  it('picks whole poster columns for the logical viewport width', () => {
    // 960×540 TV → 6 columns, 1280 desktop → 8, 3440×1440 logical (~2022) → 8.
    expect(computeLibraryColumns(960)).toBe(6);
    expect(computeLibraryColumns(1160)).toBe(7);
    expect(computeLibraryColumns(1280)).toBe(8);
    expect(computeLibraryColumns(2022)).toBe(8);
    expect(computeLibraryColumns(2560)).toBe(10);
    expect(computeLibraryColumns(320)).toBe(2);
  });
});

describe('input mode and feedback preferences', () => {
  beforeEach(() => {
    localStorage.clear();
    document.documentElement.className = '';
    feedbackPrefs.sound = true;
    feedbackPrefs.haptics = true;
    setInputMode('keyboard');
    bp.quickAccessOpen = false;
    bp.oskOpen = false;
  });

  afterEach(() => {
    vi.restoreAllMocks();
  });

  it('mirrors the active input mode as a class on <html>', () => {
    setInputMode('gamepad');
    expect(document.documentElement.classList.contains('input-gamepad')).toBe(true);
    expect(document.documentElement.classList.contains('input-keyboard')).toBe(false);
    setInputMode('keyboard');
    expect(document.documentElement.classList.contains('input-keyboard')).toBe(true);
  });

  it('persists sound and haptics toggles', () => {
    setSoundEnabled(false);
    setHapticsEnabled(false);
    const stored = JSON.parse(localStorage.getItem('vesper.feedback.v1') ?? '{}');
    expect(stored).toEqual({ sound: false, haptics: false });
    expect(feedbackPrefs.sound).toBe(false);
    expect(feedbackPrefs.haptics).toBe(false);

    setSoundEnabled(true);
    setHapticsEnabled(true);
    expect(JSON.parse(localStorage.getItem('vesper.feedback.v1') ?? '{}')).toEqual({
      sound: true,
      haptics: true,
    });
  });

  it('detects text fields without treating checkboxes/ranges as text entry', () => {
    const text = document.createElement('input');
    text.type = 'url';
    const check = document.createElement('input');
    check.type = 'checkbox';
    const range = document.createElement('input');
    range.type = 'range';
    const area = document.createElement('textarea');
    expect(isTextField(text)).toBe(true);
    expect(isTextField(area)).toBe(true);
    expect(isTextField(check)).toBe(false);
    expect(isTextField(range)).toBe(false);
  });
});

describe('on-screen keyboard input bridge', () => {
  beforeEach(() => {
    document.body.innerHTML = '';
    bp.oskOpen = false;
  });

  it('inserts, deletes, clears and can restore the original value', () => {
    const input = document.createElement('input');
    input.value = 'ab';
    document.body.appendChild(input);
    const events: string[] = [];
    input.addEventListener('input', () => events.push(input.value));

    openOskFor(input);
    expect(bp.oskOpen).toBe(true);
    expect(document.activeElement).not.toBe(input);
    expect(getOskInput()).toBe(input);

    oskInsert('c');
    expect(input.value).toBe('abc');
    oskBackspace();
    expect(input.value).toBe('ab');
    oskClear();
    expect(input.value).toBe('');

    closeOsk(false);
    expect(bp.oskOpen).toBe(false);
    expect(input.value).toBe('ab');
    expect(getOskInput()).toBeNull();
    expect(events.length).toBeGreaterThan(0);
  });

  it('keeps edits on commit', () => {
    const input = document.createElement('input');
    input.value = 'old';
    document.body.appendChild(input);
    openOskFor(input);
    oskClear();
    oskInsert('fallout');
    closeOsk(true);
    expect(input.value).toBe('fallout');
  });
});
