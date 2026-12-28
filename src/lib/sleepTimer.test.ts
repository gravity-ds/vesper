import { describe, expect, it } from 'vitest';
import {
  formatSleepRemaining,
  sleepCountdownNumber,
  SLEEP_TIMER_PRESETS,
} from './sleepTimer';

describe('sleep timer helpers', () => {
  it('formats remaining time', () => {
    expect(formatSleepRemaining(0)).toBe('00:00');
    expect(formatSleepRemaining(1)).toBe('00:01');
    expect(formatSleepRemaining(45 * 60_000)).toBe('45:00');
    expect(formatSleepRemaining(90 * 60_000)).toBe('1:30:00');
    expect(formatSleepRemaining(5 * 60_000 - 400)).toBe('05:00');
    expect(formatSleepRemaining(-5000)).toBe('00:00');
  });

  it('shows the 3-2-1 countdown only during the final seconds', () => {
    expect(sleepCountdownNumber(4000)).toBeNull();
    expect(sleepCountdownNumber(3000)).toBe(3);
    expect(sleepCountdownNumber(2500)).toBe(3);
    expect(sleepCountdownNumber(2000)).toBe(2);
    expect(sleepCountdownNumber(1)).toBe(1);
    expect(sleepCountdownNumber(0)).toBeNull();
  });

  it('ships positive presets in ascending order', () => {
    const minutes = SLEEP_TIMER_PRESETS.map((preset) => preset.minutes);
    expect(minutes.length).toBeGreaterThan(0);
    expect(minutes).toEqual([...minutes].sort((a, b) => a - b));
    expect(minutes.every((value) => value > 0)).toBe(true);
  });
});
