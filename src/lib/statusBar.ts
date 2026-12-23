import { api } from './api';

export interface StatusBarTone {
  /** Solid bar tint for older Android versions (`#rrggbb`). */
  color: string;
  /** True when the bar background is light enough to need dark system icons. */
  darkIcons: boolean;
}

export const DEFAULT_STATUS_BAR_TONE: StatusBarTone = {
  color: '#05070c',
  darkIcons: false,
};

// Matches the flat top scrim of the item hero (`#05070c` at low opacity).
const BASE_R = 5;
const BASE_G = 7;
const BASE_B = 12;
const TOP_BAND = 0.12;
const SCRIM_MIX = 0.34;
// Above this relative luminance dark icons read better than white ones.
const DARK_ICON_LUMINANCE = 0.2;

function clampByte(value: number): number {
  return Math.max(0, Math.min(255, Math.round(value)));
}

function linearChannel(value: number): number {
  const channel = value / 255;
  return channel <= 0.04045 ? channel / 12.92 : ((channel + 0.055) / 1.055) ** 2.4;
}

export function relativeLuminance(red: number, green: number, blue: number): number {
  return (
    0.2126 * linearChannel(red) +
    0.7152 * linearChannel(green) +
    0.0722 * linearChannel(blue)
  );
}

/**
 * Turns the average color of the poster's top band into a status bar tone.
 * The sampled color is lightly mixed with the hero scrim so older Android
 * builds (which paint an opaque bar) blend into the image edge, and the icon
 * contrast flips automatically on bright artwork.
 */
export function statusBarToneFromRgb(
  red: number,
  green: number,
  blue: number,
  scrim = SCRIM_MIX,
): StatusBarTone {
  const mix = Math.max(0, Math.min(0.85, scrim));
  const r = clampByte(red * (1 - mix) + BASE_R * mix);
  const g = clampByte(green * (1 - mix) + BASE_G * mix);
  const b = clampByte(blue * (1 - mix) + BASE_B * mix);
  const color = `#${[r, g, b].map((value) => value.toString(16).padStart(2, '0')).join('')}`;
  const luminance = relativeLuminance(r, g, b);
  return { color, darkIcons: luminance > DARK_ICON_LUMINANCE };
}

export function isMobileStatusBarPlatform(): boolean {
  if (typeof document === 'undefined') return false;
  return document.documentElement.classList.contains('platform-mobile');
}

/**
 * Samples the top band of an image. Returns null when the image cannot be
 * drawn to a canvas (network/CORS failure) so callers can fall back safely.
 */
export function sampleStatusBarTone(src: string): Promise<StatusBarTone | null> {
  if (typeof window === 'undefined' || typeof document === 'undefined' || !src) {
    return Promise.resolve(null);
  }
  return new Promise((resolve) => {
    const img = new Image();
    img.crossOrigin = 'anonymous';
    img.decoding = 'async';
    img.onload = () => {
      try {
        const width = img.naturalWidth || 0;
        const height = img.naturalHeight || 0;
        if (!width || !height) {
          resolve(null);
          return;
        }
        const bandHeight = Math.max(1, Math.round(height * TOP_BAND));
        const canvas = document.createElement('canvas');
        canvas.width = 24;
        canvas.height = 8;
        const ctx = canvas.getContext('2d', { willReadFrequently: true });
        if (!ctx) {
          resolve(null);
          return;
        }
        ctx.drawImage(img, 0, 0, width, bandHeight, 0, 0, canvas.width, canvas.height);
        const pixels = ctx.getImageData(0, 0, canvas.width, canvas.height).data;
        let red = 0;
        let green = 0;
        let blue = 0;
        let count = 0;
        for (let i = 0; i < pixels.length; i += 4) {
          if (pixels[i + 3] < 16) continue;
          red += pixels[i];
          green += pixels[i + 1];
          blue += pixels[i + 2];
          count += 1;
        }
        resolve(count ? statusBarToneFromRgb(red / count, green / count, blue / count) : null);
      } catch {
        resolve(null);
      }
    };
    img.onerror = () => resolve(null);
    img.src = src;
  });
}

export async function applyStatusBarTone(tone: StatusBarTone): Promise<void> {
  if (!isMobileStatusBarPlatform()) return;
  try {
    await api.setStatusBarStyle(tone.color, tone.darkIcons);
  } catch {
    // Older builds or non-Android shells simply keep their default bar.
  }
}

export function resetStatusBarTone(): void {
  if (!isMobileStatusBarPlatform()) return;
  void applyStatusBarTone(DEFAULT_STATUS_BAR_TONE);
}
