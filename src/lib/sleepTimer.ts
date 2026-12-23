/** Warning window before sleep timer pauses playback (seconds). */
export const SLEEP_TIMER_WARNING_SECONDS = 3;

export interface SleepTimerPreset {
  minutes: number;
  label: string;
}

export const SLEEP_TIMER_PRESETS: readonly SleepTimerPreset[] = [
  { minutes: 5, label: '5 мин' },
  { minutes: 15, label: '15 мин' },
  { minutes: 30, label: '30 мин' },
  { minutes: 45, label: '45 мин' },
  { minutes: 60, label: '1 ч' },
  { minutes: 90, label: '1 ч 30 мин' },
  { minutes: 120, label: '2 ч' },
];

/** Format remaining sleep-timer time: `MM:SS` or `H:MM:SS`. */
export function formatSleepRemaining(remainingMs: number): string {
  const totalSeconds = Math.max(0, Math.ceil(remainingMs / 1000));
  const hours = Math.floor(totalSeconds / 3600);
  const minutes = Math.floor((totalSeconds % 3600) / 60);
  const seconds = totalSeconds % 60;
  const mm = String(minutes).padStart(2, '0');
  const ss = String(seconds).padStart(2, '0');
  return hours > 0 ? `${hours}:${mm}:${ss}` : `${mm}:${ss}`;
}

/**
 * Number shown in the on-video countdown during the last seconds of the timer,
 * or null outside the warning window.
 */
export function sleepCountdownNumber(
  remainingMs: number,
  warningSeconds = SLEEP_TIMER_WARNING_SECONDS,
): number | null {
  const windowMs = warningSeconds * 1000;
  if (remainingMs <= 0 || remainingMs > windowMs) return null;
  return Math.max(1, Math.ceil(remainingMs / 1000));
}
