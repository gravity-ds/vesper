<script setup lang="ts">
import { computed, onMounted, onUnmounted, ref } from 'vue';
import { listen } from '@tauri-apps/api/event';
import HandoffProgressHud from '@/components/HandoffProgressHud.vue';
import type { HandoffIncomingEvent } from '@/lib/types';
import { usePlayerStore } from '@/stores/player';
import { useUiStore } from '@/stores/ui';

const player = usePlayerStore();
const ui = useUiStore();

const FALLBACK_PROGRESS: Record<HandoffIncomingEvent['phase'], number> = {
  preparing: 20,
  syncing: 58,
  ready: 82,
  playing: 94,
  done: 100,
  cancelled: 0,
  failed: 0,
};

const FALLBACK_STAGE: Record<HandoffIncomingEvent['phase'], string> = {
  preparing: 'Готовим приёмник…',
  syncing: 'Синхронизируем позицию…',
  ready: 'Приёмник готов',
  playing: 'Запускаем воспроизведение…',
  done: 'Готово',
  cancelled: 'Передача отменена',
  failed: 'Ошибка передачи',
};

const incoming = ref<HandoffIncomingEvent | null>(null);
const leaving = ref(false);
let unlisten: (() => void) | null = null;
let holdTimer: number | null = null;
let clearTimer: number | null = null;

const title = computed(
  () =>
    incoming.value?.title?.trim() ||
    player.current?.title ||
    'Воспроизведение',
);
const stage = computed(() => {
  const ev = incoming.value;
  if (!ev) return '';
  return ev.stage?.trim() || FALLBACK_STAGE[ev.phase] || 'Передача…';
});
const progress = computed(() => {
  const ev = incoming.value;
  if (!ev) return 0;
  return typeof ev.progress === 'number' && Number.isFinite(ev.progress)
    ? ev.progress
    : FALLBACK_PROGRESS[ev.phase] ?? 15;
});
const done = computed(
  () => incoming.value?.phase === 'done' || progress.value >= 100,
);
const positionTicks = computed(() => {
  const ev = incoming.value;
  if (!ev) return 0;
  if (typeof ev.positionTicks === 'number' && Number.isFinite(ev.positionTicks)) {
    return Math.max(0, ev.positionTicks);
  }
  return player.status.positionTicks;
});
const durationTicks = computed(() => {
  const ev = incoming.value;
  if (!ev) return 0;
  if (typeof ev.durationTicks === 'number' && ev.durationTicks > 0) {
    return ev.durationTicks;
  }
  return player.status.durationTicks || player.current?.durationTicks || 0;
});

function clearTimers() {
  if (holdTimer != null) {
    window.clearTimeout(holdTimer);
    holdTimer = null;
  }
  if (clearTimer != null) {
    window.clearTimeout(clearTimer);
    clearTimer = null;
  }
}

function activate(event: HandoffIncomingEvent) {
  clearTimers();
  leaving.value = false;
  incoming.value = event;
}

function dismiss(delay = 0) {
  clearTimers();
  if (!incoming.value) return;
  holdTimer = window.setTimeout(() => {
    if (!incoming.value) return;
    leaving.value = true;
    clearTimer = window.setTimeout(() => {
      incoming.value = null;
      leaving.value = false;
      clearTimer = null;
    }, 220);
  }, delay);
}

function onEvent(event: HandoffIncomingEvent) {
  const cur = incoming.value;
  if (event.phase === 'failed' || event.phase === 'cancelled') {
    if (event.phase === 'failed' && cur && cur.id === event.id) {
      ui.toast(event.error || 'Не удалось принять воспроизведение', 'error', 6500);
    }
    if (cur && cur.id === event.id) dismiss(0);
    return;
  }
  if (event.phase === 'done') {
    if (cur && cur.id === event.id) {
      incoming.value = {
        ...cur,
        ...event,
        title: event.title ?? cur.title,
        phase: 'done',
        stage: event.stage?.trim() || 'Готово',
        progress: event.progress ?? 100,
      };
      dismiss(750);
    }
    return;
  }
  if (event.phase === 'playing') {
    if (cur && cur.id === event.id) {
      incoming.value = { ...cur, ...event, title: event.title ?? cur.title, phase: 'playing' };
      dismiss(700);
    } else {
      activate(event);
      dismiss(700);
    }
    return;
  }
  // preparing / syncing / ready
  if (!cur || cur.id !== event.id) {
    if (cur && event.phase !== 'preparing') return;
    activate(event);
    return;
  }
  incoming.value = { ...cur, ...event, title: event.title ?? cur.title };
}

onMounted(async () => {
  try {
    unlisten = await listen<HandoffIncomingEvent>('handoff://incoming', (event) => {
      onEvent(event.payload);
    });
  } catch {
    /* ignore outside Tauri */
  }
});

onUnmounted(() => {
  clearTimers();
  unlisten?.();
  unlisten = null;
  document.documentElement.classList.remove('vesper-handoff-in');
});
</script>

<template>
  <HandoffProgressHud
    v-if="incoming"
    :title="title"
    :stage="stage"
    :progress="progress"
    :leaving="leaving"
    :done="done"
    :position-ticks="positionTicks"
    :duration-ticks="durationTicks"
    kicker="ПРИЁМ"
  />
</template>
