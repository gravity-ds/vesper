/**
 * Geometry and easing helpers for the content hand-off "liquid droplet"
 * transition: on the receiving client the stream blooms out of a drop at the
 * bottom edge until it fills the screen; on the source client the same shape
 * plays in reverse and condenses back into the drop.
 */

export interface LiquidDropletGeometry {
  /** Resting drop at the bottom edge (timeline t = 0). */
  beadX: number;
  beadY: number;
  beadR: number;
  /** Centre and radius once the blob fully covers the viewport (timeline t = 1). */
  endX: number;
  endY: number;
  maxR: number;
}

/** Fraction of the source collapse spent pulling the picture into the drop. */
const COLLAPSE_SHRINK_SHARE = 0.76;

export function prefersReducedMotion(): boolean {
  if (typeof window === 'undefined' || typeof window.matchMedia !== 'function') return false;
  return window.matchMedia('(prefers-reduced-motion: reduce)').matches;
}

export function liquidGeometry(w: number, h: number): LiquidDropletGeometry {
  const min = Math.min(w, h);
  const beadR = Math.max(20, Math.min(44, min * 0.047));
  const beadX = w / 2;
  // The drop peeks out from the bottom edge like a bead starting to rise.
  const beadY = h - beadR * 0.34;
  const endX = w / 2;
  const endY = h * 0.5;
  const far = Math.max(
    Math.hypot(endX, endY),
    Math.hypot(w - endX, endY),
    Math.hypot(endX, h - endY),
    Math.hypot(w - endX, h - endY),
  );
  return { beadX, beadY, beadR, endX, endY, maxR: far * 1.16 };
}

/** Fast start, long soft landing: the liquid rushes out, then settles. */
export function liquidEase(t: number): number {
  const x = Math.min(1, Math.max(0, t));
  return 1 - Math.pow(1 - x, 2.6);
}

/**
 * Closed organic blob around (cx, cy). `wobble` is the relative lobe
 * amplitude, `phase` (radians) rolls the lobes so the contour feels liquid.
 */
export function blobPath(
  cx: number,
  cy: number,
  r: number,
  wobble: number,
  phase: number,
): string {
  const radius = Math.max(0.01, r);
  const n = 40;
  const pts: Array<[number, number]> = new Array(n);
  for (let i = 0; i < n; i++) {
    const a = (i / n) * Math.PI * 2 - Math.PI / 2;
    const radial =
      1 +
      wobble *
        (0.52 * Math.sin(3 * a + phase) +
          0.3 * Math.sin(5 * a - phase * 1.4 + 0.8) +
          0.18 * Math.sin(2 * a + phase * 0.8 + 2.1));
    pts[i] = [cx + Math.cos(a) * radius * radial, cy + Math.sin(a) * radius * radial];
  }
  let d = `M${pts[0][0].toFixed(1)} ${pts[0][1].toFixed(1)}`;
  for (let i = 0; i < n; i++) {
    const p0 = pts[(i - 1 + n) % n];
    const p1 = pts[i];
    const p2 = pts[(i + 1) % n];
    const p3 = pts[(i + 2) % n];
    const c1x = p1[0] + (p2[0] - p0[0]) / 6;
    const c1y = p1[1] + (p2[1] - p0[1]) / 6;
    const c2x = p2[0] - (p3[0] - p1[0]) / 6;
    const c2y = p2[1] - (p3[1] - p1[1]) / 6;
    d += `C${c1x.toFixed(1)} ${c1y.toFixed(1)} ${c2x.toFixed(1)} ${c2y.toFixed(1)} ${p2[0].toFixed(1)} ${p2[1].toFixed(1)}`;
  }
  return `${d}Z`;
}

/** Timeline t in [0, 1]: 0 = small drop at bottom, 1 = covers the viewport. */
export function liquidBlobAt(geo: LiquidDropletGeometry, t: number, time: number): string {
  const x = Math.min(1, Math.max(0, t));
  const e = liquidEase(x);
  const cx = geo.beadX + (geo.endX - geo.beadX) * e;
  const cy = geo.beadY + (geo.endY - geo.beadY) * e;
  const r = geo.beadR + (geo.maxR - geo.beadR) * e;
  // Lobes bloom mid-way and calm down once the blob seals the screen.
  const wobble = 0.03 + 0.062 * Math.sin(Math.PI * x);
  return blobPath(cx, cy, r, wobble, time * 3.1);
}

/** Gently breathing drop that waits for the sender's "go" while the stream is ready. */
export function restingBeadPath(geo: LiquidDropletGeometry, time: number): string {
  const pulse = 0.925 + 0.07 * Math.sin(time * 2.2);
  const cy = geo.beadY + Math.sin(time * 1.5) * geo.beadR * 0.06;
  return blobPath(geo.beadX, cy, geo.beadR * pulse, 0.05, time * 1.8);
}

/** A filled opening blob (t = 1) for states where the whole picture is shown. */
export function fullBlobPath(geo: LiquidDropletGeometry): string {
  return blobPath(geo.endX, geo.endY, geo.maxR, 0.028, 0.6);
}

/**
 * Source collapse timeline s in [0, 1]: 0 = full picture, 1 = a closed
 * curtain. Mirrors the reveal (shrink to the drop) and then lets the drop
 * slide off the bottom edge.
 */
export function collapseBlobAt(geo: LiquidDropletGeometry, s: number, time: number): string {
  const x = Math.min(1, Math.max(0, s));
  if (x <= COLLAPSE_SHRINK_SHARE) {
    const u = x / COLLAPSE_SHRINK_SHARE;
    // Exact reverse of the reveal curve: the hole accelerates inward.
    return liquidBlobAt(geo, 1 - u, time * -1);
  }
  const d = (x - COLLAPSE_SHRINK_SHARE) / (1 - COLLAPSE_SHRINK_SHARE);
  const r = geo.beadR * Math.pow(1 - d, 1.7);
  const cy = geo.beadY + geo.beadR * 2.6 * Math.pow(d, 1.6);
  return blobPath(geo.beadX, cy, r, 0.05 * (1 - d), time * 2.2);
}
