import { describe, expect, it } from 'vitest';
import {
  DEFAULT_STATUS_BAR_TONE,
  relativeLuminance,
  statusBarToneFromRgb,
} from './statusBar';

describe('statusBarToneFromRgb', () => {
  it('keeps white icons over dark artwork and returns a dark tint', () => {
    const tone = statusBarToneFromRgb(12, 16, 28);
    expect(tone.darkIcons).toBe(false);
    expect(tone.color).toBe('#0a0d17');
  });

  it('switches to dark icons over a bright poster top', () => {
    const tone = statusBarToneFromRgb(245, 240, 225);
    expect(tone.darkIcons).toBe(true);
    expect(relativeLuminance(0, 0, 0)).toBe(0);
    expect(relativeLuminance(255, 255, 255)).toBeCloseTo(1, 5);
  });

  it('blends the sampled color with the hero scrim', () => {
    const tone = statusBarToneFromRgb(200, 100, 50, 0.25);
    // 200*.75 + 5*.25 = 151 (0x97), 100*.75 + 7*.25 = 77 (0x4d), 50*.75 + 12*.25 = 41 (0x29)
    expect(tone.color).toBe('#974d29');
  });

  it('clamps out-of-range channels and scrim values', () => {
    expect(statusBarToneFromRgb(999, -20, 128, 2).color).toMatch(/^#[0-9a-f]{6}$/);
    expect(statusBarToneFromRgb(0, 0, 0, -1).color).toBe('#000000');
  });

  it('defaults to light icons on the app background', () => {
    expect(DEFAULT_STATUS_BAR_TONE).toEqual({ color: '#05070c', darkIcons: false });
  });
});
