<script setup lang="ts">
import { computed, onUnmounted, ref, watch } from 'vue';
import HandoffProgressHud from '@/components/HandoffProgressHud.vue';
import type { HandoffStatusEvent } from '@/lib/types';
import { useHandoffStore } from '@/stores/handoff';
import { usePlayerStore } from '@/stores/player';

const handoff = useHandoffStore();
const player = usePlayerStore();

const FALLBACK_PROGRESS: Record<HandoffStatusEvent['phase'] | 'done', number> = {
  preparing: 16,
  syncing: 48,
  switching: 76,
  cutting: 92,
  done: 100,
  failed: 0,
};

const FALLBACK_STAGE: Record<HandoffStatusEvent['phase'] | 'done', string> = {
  preparing: 'Готовим приёмник…',
  syncing: 'Синхронизируем позицию…',
  switching: 'Переключаем…',
  cutting: 'Передаём…',
  done: 'Готово',
  failed: 'Не удалось передать воспроизведение',
};

interface HudView {
  title: string;
  stage: string;
  progress: number;
  device: string | null;
  done: boolean;
  positionTicks: number;
  durationTicks: number;
}

const view = ref<HudView | null>(null);
const leaving = ref(false);

let lastStatus: HandoffStatusEvent | null = null;
let holdTimer: number | null = null;
let clearTimer: number | null = null;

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

function show(status: HandoffStatusEvent) {
  clearTimers();
  leaving.value = false;
  const title =
    status.title?.trim() ||
    lastStatus?.title?.trim() ||
    'Воспроизведение';
  const fallbackProgress = FALLBACK_PROGRESS[status.phase] ?? 15;
  const progress =
    typeof status.progress === 'number' && Number.isFinite(status.progress)
      ? status.progress
      : status.phase === 'failed'
        ? 0
        : fallbackProgress;
  const prev = view.value;
  const positionTicks =
    typeof status.positionTicks === 'number' && Number.isFinite(status.positionTicks)
      ? Math.max(0, status.positionTicks)
      : prev?.positionTicks ?? 0;
  const durationTicks =
    typeof status.durationTicks === 'number' && status.durationTicks > 0
      ? status.durationTicks
      : prev?.durationTicks ?? 0;
  view.value = {
    title,
    stage: status.stage?.trim() || FALLBACK_STAGE[status.phase] || 'Передача…',
    progress,
    device: status.targetDevice?.trim() || null,
    done: status.phase === 'done',
    positionTicks,
    durationTicks,
  };
}

const livePositionTicks = computed(() => {
  if (!view.value) return 0;
  const live = player.status.positionTicks;
  return live > 0 ? live : view.value.positionTicks;
});

const liveDurationTicks = computed(() => {
  if (!view.value) return 0;
  return (
    view.value.durationTicks ||
    player.status.durationTicks ||
    player.current?.durationTicks ||
    0
  );
});

function hideAfter(ms: number) {
  clearTimers();
  holdTimer = window.setTimeout(() => {
    if (!view.value) return;
    leaving.value = true;
    clearTimer = window.setTimeout(() => {
      view.value = null;
      leaving.value = false;
      clearTimer = null;
    }, 220);
  }, ms);
}

watch(
  () => handoff.status,
  (next) => {
    if (next) {
      lastStatus = next;
      if (next.phase === 'failed') {
        if (view.value) hideAfter(180);
        return;
      }
      show(next);
      return;
    }
    if (!lastStatus) return;
    const finished = !!handoff.sentToId;
    const target = lastStatus.targetDevice?.trim();
    lastStatus = null;
    if (!view.value) return;
    if (finished) {
      view.value = {
        ...view.value,
        stage: target ? `Передано на «${target}»` : 'Готово',
        progress: 100,
        done: true,
      };
      hideAfter(850);
    } else {
      hideAfter(180);
    }
  },
  { immediate: true },
);

onUnmounted(() => {
  clearTimers();
  document.documentElement.classList.remove('vesper-handoff-out');
});
</script>

<template>
  <HandoffProgressHud
    v-if="view"
    :title="view.title"
    :stage="view.stage"
    :progress="view.progress"
    :device="view.device"
    :leaving="leaving"
    :done="view.done"
    :position-ticks="livePositionTicks"
    :duration-ticks="liveDurationTicks"
    kicker="ПЕРЕДАЧА"
  />
</template>
