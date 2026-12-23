import { createPinia, setActivePinia } from 'pinia';
import { nextTick } from 'vue';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { usePlayerStore } from './player';
import { useSleepTimerStore } from './sleepTimer';

describe('sleep timer store', () => {
  beforeEach(() => {
    vi.useFakeTimers();
    vi.setSystemTime(new Date('2026-12-21T22:00:00Z'));
    setActivePinia(createPinia());
  });

  afterEach(() => {
    vi.useRealTimers();
    vi.restoreAllMocks();
  });

  function primePlayback() {
    const player = usePlayerStore();
    player.snapshot.status.loaded = true;
    player.snapshot.status.idle = false;
    player.snapshot.status.positionTicks = 1_000_000;
    player.snapshot.index = 0;
    player.snapshot.queue = [
      {
        uid: 'u1',
        itemId: 'i1',
        title: 'Movie',
        itemType: 'Movie',
        durationTicks: 60_000_000_000,
        isAudio: false,
      },
    ];
    return player;
  }

  it('counts down 3-2-1 and pauses playback when the timer expires', () => {
    const player = primePlayback();
    const pauseSpy = vi.spyOn(player, 'pause').mockResolvedValue();
    const timer = useSleepTimerStore();

    timer.start(5);
    expect(timer.active).toBe(true);
    expect(timer.label).toBe('05:00');
    expect(timer.countdown).toBeNull();

    vi.advanceTimersByTime(5 * 60_000 - 3000);
    expect(timer.countdown).toBe(3);
    expect(pauseSpy).not.toHaveBeenCalled();

    vi.advanceTimersByTime(1000);
    expect(timer.countdown).toBe(2);
    vi.advanceTimersByTime(1900);
    expect(timer.countdown).toBe(1);
    expect(pauseSpy).not.toHaveBeenCalled();

    vi.advanceTimersByTime(200);
    expect(pauseSpy).toHaveBeenCalledTimes(1);
    expect(timer.active).toBe(false);
    expect(timer.countdown).toBeNull();
  });

  it('cancels without pausing', () => {
    const player = primePlayback();
    const pauseSpy = vi.spyOn(player, 'pause').mockResolvedValue();
    const timer = useSleepTimerStore();

    timer.start(15);
    expect(timer.label).toBe('15:00');
    timer.cancel();
    vi.advanceTimersByTime(20 * 60_000);

    expect(timer.active).toBe(false);
    expect(pauseSpy).not.toHaveBeenCalled();
  });

  it('disarms when playback stops (queue cleared) but survives idle flickers', async () => {
    const player = primePlayback();
    const timer = useSleepTimerStore();

    timer.start(30);
    expect(timer.active).toBe(true);
    // Loading the next episode can briefly report idle: the timer must stay.
    player.snapshot.status.idle = true;
    await nextTick();
    expect(timer.active).toBe(true);
    player.snapshot.status.idle = false;
    await nextTick();
    // Stop/Back clears the queue and index.
    player.snapshot.queue = [];
    player.snapshot.index = null;
    await nextTick();
    expect(timer.active).toBe(false);
  });
});
