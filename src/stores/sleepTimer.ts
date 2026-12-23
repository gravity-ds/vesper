import { defineStore } from 'pinia';
import { computed, ref, watch } from 'vue';
import { formatSleepRemaining, sleepCountdownNumber } from '@/lib/sleepTimer';
import { usePlayerStore } from './player';
import { useUiStore } from './ui';

const TICK_MS = 200;

/**
 * Wall-clock sleep timer. Counts down independently of playback state, shows
 * a 3-2-1 warning during the last seconds and pauses playback when it expires.
 */
export const useSleepTimerStore = defineStore('sleepTimer', () => {
  const player = usePlayerStore();
  const ui = useUiStore();

  const endsAt = ref<number | null>(null);
  const now = ref(Date.now());
  const presetMinutes = ref<number | null>(null);
  let ticker: number | null = null;

  const active = computed(() => endsAt.value != null);
  const remainingMs = computed(() =>
    endsAt.value == null ? 0 : Math.max(0, endsAt.value - now.value),
  );
  const label = computed(() => formatSleepRemaining(remainingMs.value));
  const countdown = computed(() =>
    active.value ? sleepCountdownNumber(remainingMs.value) : null,
  );
  function clearTicker() {
    if (ticker != null) {
      window.clearInterval(ticker);
      ticker = null;
    }
  }

  function cancel() {
    clearTicker();
    endsAt.value = null;
    presetMinutes.value = null;
    now.value = Date.now();
  }

  function finish() {
    clearTicker();
    endsAt.value = null;
    presetMinutes.value = null;
    now.value = Date.now();
    const wasPlaying = !player.status.idle && !player.status.paused;
    if (wasPlaying) void player.pause();
    ui.toast(
      wasPlaying
        ? 'Таймер сна: воспроизведение на паузе'
        : 'Таймер сна завершён',
      'info',
      3600,
    );
  }

  function tick() {
    if (endsAt.value == null) return;
    now.value = Date.now();
    if (now.value >= endsAt.value) finish();
  }

  function start(minutes: number) {
    const durationMs = Math.max(1, Math.round(minutes * 60_000));
    const stamp = Date.now();
    now.value = stamp;
    endsAt.value = stamp + durationMs;
    presetMinutes.value = minutes;
    clearTicker();
    ticker = window.setInterval(tick, TICK_MS);
    // Feedback in both the video overlay and the Quick Access menu.
    ui.toast(`Таймер сна: пауза через ${formatSleepRemaining(durationMs)}`, 'info', 2200, {
      icon: 'clock',
    });
  }

  // Only a real stop (queue cleared by Stop/Back) disarms the timer. Transient
  // `idle` flickers while loading the next episode must not cancel it.
  watch(
    () => player.queue.length === 0 && player.current == null,
    (stopped) => {
      if (stopped && active.value) cancel();
    },
  );

  return {
    active,
    endsAt,
    remainingMs,
    label,
    countdown,
    presetMinutes,
    start,
    cancel,
  };
});
