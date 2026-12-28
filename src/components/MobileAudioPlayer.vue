<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, ref, watch } from 'vue';
import Icon from '@/components/Icon.vue';
import { formatTicks, imageUrl, TICKS_PER_SECOND } from '@/lib/format';
import type { QueueItem } from '@/lib/types';
import { usePlayerStore } from '@/stores/player';

const player = usePlayerStore();

const item = computed(() => player.current);
const isAudio = computed(() => !!item.value?.isAudio);

const artUrl = computed(() => {
  const it = item.value;
  if (!it?.imageItemId || !it.imageTag) return '';
  return imageUrl(it.imageItemId, 'Primary', { tag: it.imageTag, max: 900 });
});

const artist = computed(
  () => item.value?.artists?.trim() || item.value?.subtitle?.trim() || 'Неизвестный исполнитель',
);
const album = computed(() => {
  const value = item.value?.album?.trim() || '';
  return value && value !== artist.value ? value : '';
});

const durationSeconds = computed(() => {
  const ticks = player.status.durationTicks || item.value?.durationTicks || 0;
  return Math.max(0, ticks / TICKS_PER_SECOND);
});
const positionSeconds = computed(() => Math.max(0, (player.status.positionTicks || 0) / TICKS_PER_SECOND));
const bufferedSeconds = computed(() => {
  const buffered = Math.max(0, (player.status.bufferedTicks || 0) / TICKS_PER_SECOND);
  return Math.min(durationSeconds.value, Math.max(positionSeconds.value, buffered));
});

// Scrubbing: keep the thumb at the requested position until the engine lands
// near it (same handshake as the mini player, so seeks never rubber-band).
const seeking = ref<number | null>(null);
const seekAck = ref(false);
let seekTimer: number | null = null;
let seekAckTimer: number | null = null;

const seekingSeconds = computed(() =>
  seeking.value != null ? seeking.value : positionSeconds.value,
);
const seekSettled = computed(() => {
  if (seeking.value == null) return false;
  if (player.status.seeking) return false;
  if (!player.status.loaded) return false;
  if (!seekAck.value) return false;
  return Math.abs(positionSeconds.value - seeking.value) <= 2.5;
});

function clearSeeking(): void {
  if (seekTimer != null) {
    window.clearTimeout(seekTimer);
    seekTimer = null;
  }
  if (seekAckTimer != null) {
    window.clearTimeout(seekAckTimer);
    seekAckTimer = null;
  }
  seekAck.value = false;
  seeking.value = null;
}

watch(seekSettled, (settled) => {
  if (settled) clearSeeking();
});
watch(
  () => player.status.seeking,
  (value) => {
    if (value) seekAck.value = true;
  },
);
watch(
  () => item.value?.uid,
  () => clearSeeking(),
);

function onSeekInput(event: Event): void {
  seeking.value = Number((event.target as HTMLInputElement).value);
}
function onSeekCommit(event: Event): void {
  const seconds = Number((event.target as HTMLInputElement).value);
  seeking.value = seconds;
  seekAck.value = false;
  if (seekTimer != null) window.clearTimeout(seekTimer);
  if (seekAckTimer != null) window.clearTimeout(seekAckTimer);
  seekAckTimer = window.setTimeout(() => {
    seekAckTimer = null;
    if (seeking.value === seconds) seekAck.value = true;
  }, 300);
  seekTimer = window.setTimeout(() => {
    seekTimer = null;
    seeking.value = null;
  }, 10000);
  void player.seek(seconds * TICKS_PER_SECOND);
}

function skip(deltaSeconds: number): void {
  const total = durationSeconds.value;
  const current = positionSeconds.value;
  const target = Math.max(0, total > 0 ? Math.min(total, current + deltaSeconds) : current + deltaSeconds);
  // Reflect the jump immediately; the player's status catches up shortly.
  seeking.value = target;
  seekAck.value = true;
  if (seekTimer != null) window.clearTimeout(seekTimer);
  seekTimer = window.setTimeout(() => {
    seekTimer = null;
    seeking.value = null;
  }, 4000);
  void player.seek(target * TICKS_PER_SECOND);
}

const progressPercent = computed(() => {
  const total = durationSeconds.value;
  if (total <= 0) return 0;
  return Math.min(100, Math.max(0, (seekingSeconds.value / total) * 100));
});
const bufferedPercent = computed(() => {
  const total = durationSeconds.value;
  if (total <= 0) return 0;
  return Math.min(100, Math.max(progressPercent.value, (bufferedSeconds.value / total) * 100));
});

const repeatMode = computed(() => player.snapshot.repeat);
const repeatLabel = computed(() => {
  if (repeatMode.value === 'one') return '1';
  if (repeatMode.value === 'all') return '∞';
  return '';
});
const repeatTitle = computed(() => {
  if (repeatMode.value === 'one') return 'Повтор: этот трек';
  if (repeatMode.value === 'all') return 'Повтор: вся очередь';
  return 'Повтор выключен';
});

const buffering = computed(() => !!item.value && player.busy);
const queueCount = computed(() => player.queue.length);

const upcoming = computed<QueueItem | null>(() => {
  const q = player.queue;
  const index = player.snapshot.index;
  if (index == null || !q.length) return null;
  const repeat = player.snapshot.repeat;
  if (repeat === 'one') return q[index] ?? null;
  if (index + 1 < q.length) return q[index + 1] ?? null;
  if (repeat === 'all' && q.length > 1) return q[0] ?? null;
  return null;
});

function toggleQueue(): void {
  player.showQueue = !player.showQueue;
}

async function stopPlayback(): Promise<void> {
  await player.stop();
  player.closeCinema();
  player.closeAudioPlayer();
  player.showQueue = false;
  player.error = null;
}

function onKeydown(event: KeyboardEvent): void {
  if (event.key !== 'Escape' || event.defaultPrevented) return;
  // The queue sheet on top handles its own Escape first.
  if (player.showQueue) return;
  event.preventDefault();
  event.stopImmediatePropagation();
  player.closeAudioPlayer();
}

onMounted(() => {
  document.documentElement.classList.add('mobile-audio-open');
  window.addEventListener('keydown', onKeydown, true);
});
onBeforeUnmount(() => {
  document.documentElement.classList.remove('mobile-audio-open');
  window.removeEventListener('keydown', onKeydown, true);
  clearSeeking();
});
</script>

<template>
  <section
    v-if="isAudio"
    class="map"
    role="dialog"
    aria-modal="true"
    aria-label="Аудиоплеер"
  >
    <div
      class="map-ambient"
      :class="{ visible: !!artUrl }"
      :style="artUrl ? { backgroundImage: `url(${artUrl})` } : undefined"
      aria-hidden="true"
    />
    <div class="map-veil" aria-hidden="true" />

    <header class="map-head">
      <button
        class="map-round"
        type="button"
        aria-label="Свернуть плеер"
        title="Свернуть плеер"
        @click="player.closeAudioPlayer()"
      >
        <Icon name="left" :size="22" class="map-down" />
      </button>
      <div class="map-head-copy">
        <span class="map-eyebrow">Сейчас играет</span>
        <span class="map-album">{{ album || item?.itemType || 'Vesper' }}</span>
      </div>
      <button
        class="map-round map-queue-btn"
        :class="{ active: player.showQueue }"
        type="button"
        :aria-label="`Очередь воспроизведения, ${queueCount}`"
        :title="`Очередь · ${queueCount}`"
        @click="toggleQueue"
      >
        <Icon name="queue" :size="20" />
        <span v-if="queueCount" class="map-badge">{{ queueCount > 99 ? '99+' : queueCount }}</span>
      </button>
    </header>

    <div class="map-stage">
      <div class="map-art" :class="{ fallback: !artUrl, playing: player.isPlaying }">
        <img v-if="artUrl" :key="item?.uid" :src="artUrl" alt="" decoding="async" />
        <Icon v-else name="music" :size="76" />
      </div>
    </div>

    <div class="map-info">
      <h1 class="map-title" :title="item?.title">{{ item?.title || 'Сейчас играет' }}</h1>
      <p class="map-artist" :title="artist">{{ artist }}</p>
    </div>

    <div class="map-seek">
      <input
        class="map-range"
        type="range"
        min="0"
        :max="Math.max(1, Math.round(durationSeconds))"
        step="1"
        :value="seekingSeconds"
        :disabled="durationSeconds <= 0"
        :style="{ '--p': `${progressPercent}%`, '--b': `${bufferedPercent}%` }"
        aria-label="Позиция воспроизведения"
        @input="onSeekInput"
        @change="onSeekCommit"
      />
      <div class="map-times">
        <span>{{ formatTicks(seekingSeconds * TICKS_PER_SECOND) }}</span>
        <span>{{ formatTicks(durationSeconds * TICKS_PER_SECOND) }}</span>
      </div>
    </div>

    <div class="map-controls">
      <button
        class="map-ctl map-repeat"
        :class="{ active: repeatMode !== 'off' }"
        type="button"
        :title="repeatTitle"
        :aria-label="repeatTitle"
        @click="player.cycleRepeat()"
      >
        <Icon name="repeat" :size="22" />
        <span v-if="repeatLabel" class="map-repeat-badge">{{ repeatLabel }}</span>
      </button>
      <button
        class="map-ctl map-skip"
        type="button"
        aria-label="Предыдущий трек"
        title="Предыдущий трек"
        :disabled="!queueCount"
        @click="player.previous()"
      >
        <Icon name="prev" :size="28" />
      </button>
      <button
        class="map-play"
        :class="{ buffering }"
        type="button"
        :aria-label="buffering ? 'Буферизация' : player.isPlaying ? 'Пауза' : 'Воспроизвести'"
        :title="buffering ? 'Буферизация' : player.isPlaying ? 'Пауза' : 'Воспроизвести'"
        :aria-busy="buffering"
        @click="player.toggle()"
      >
        <span v-if="buffering" class="map-spinner" aria-hidden="true" />
        <Icon v-else :name="player.isPlaying ? 'pause' : 'play'" :size="30" />
      </button>
      <button
        class="map-ctl map-skip"
        type="button"
        aria-label="Следующий трек"
        title="Следующий трек"
        :disabled="!queueCount"
        @click="player.next()"
      >
        <Icon name="next" :size="28" />
      </button>
      <button
        class="map-ctl map-stop"
        type="button"
        aria-label="Остановить воспроизведение"
        title="Остановить воспроизведение"
        :disabled="!item"
        @click="stopPlayback"
      >
        <Icon name="stop" :size="19" />
      </button>
    </div>

    <div class="map-tools">
      <button class="map-pill" type="button" :disabled="!item" @click="skip(-10)">
        −10 сек
      </button>
      <button
        class="map-pill map-mute"
        :class="{ active: player.status.muted }"
        type="button"
        :aria-pressed="player.status.muted"
        :aria-label="player.status.muted ? 'Включить звук' : 'Выключить звук'"
        @click="player.setMuted(!player.status.muted)"
      >
        <Icon :name="player.status.muted ? 'mute' : 'volume'" :size="18" />
        <span>{{ player.status.muted ? 'Без звука' : 'Звук' }}</span>
      </button>
      <button class="map-pill" type="button" :disabled="!item" @click="skip(10)">
        +10 сек
      </button>
    </div>

    <button
      class="map-upnext"
      type="button"
      aria-label="Открыть очередь воспроизведения"
      @click="player.showQueue = true"
    >
      <span class="map-upnext-label">Далее</span>
      <span class="map-upnext-copy">
        <span class="map-upnext-title">{{ upcoming?.title || 'Конец очереди' }}</span>
        <span v-if="upcoming?.subtitle" class="map-upnext-sub">{{ upcoming.subtitle }}</span>
      </span>
      <Icon name="queue" :size="18" />
    </button>
  </section>
</template>

<style scoped lang="scss">
.map {
  position: fixed;
  inset: 0;
  z-index: 80;
  display: flex;
  flex-direction: column;
  height: 100vh;
  height: 100dvh;
  padding: calc(env(safe-area-inset-top, 0px) + 10px) 22px
    calc(env(safe-area-inset-bottom, 0px) + 14px);
  box-sizing: border-box;
  overflow: hidden;
  color: #fff;
  background: #06080d;
  isolation: isolate;
  overscroll-behavior: contain;
  touch-action: manipulation;
}
.map-ambient {
  position: absolute;
  inset: -18%;
  z-index: -2;
  background-position: center;
  background-size: cover;
  filter: blur(58px) saturate(1.25) brightness(0.62);
  opacity: 0;
  transform: scale(1.12);
  transition: opacity 0.4s ease;
  pointer-events: none;
}
.map-ambient.visible {
  opacity: 0.85;
}
.map-veil {
  position: absolute;
  inset: 0;
  z-index: -1;
  background:
    radial-gradient(120% 62% at 50% 24%, rgba(10, 13, 20, 0.18), rgba(6, 8, 13, 0.82) 78%),
    linear-gradient(180deg, rgba(6, 8, 13, 0.36) 0%, rgba(6, 8, 13, 0.72) 48%, #06080d 100%);
  pointer-events: none;
}

.map-head {
  display: flex;
  align-items: center;
  gap: 12px;
  flex: none;
  min-height: 44px;
}
.map-round {
  position: relative;
  width: 42px;
  height: 42px;
  flex: none;
  display: grid;
  place-items: center;
  padding: 0;
  border-radius: 50%;
  border: 1px solid rgba(255, 255, 255, 0.14);
  background: rgba(16, 20, 30, 0.55);
  color: rgba(255, 255, 255, 0.94);
  -webkit-backdrop-filter: blur(14px);
  backdrop-filter: blur(14px);
  transition:
    background-color 0.16s ease,
    border-color 0.16s ease,
    transform 0.14s ease;
}
.map-round:active {
  transform: scale(0.94);
}
.map-round.active {
  border-color: rgba(245, 197, 24, 0.65);
  background: rgba(245, 197, 24, 0.16);
  color: var(--accent, #f5c518);
}
.map-down {
  transform: rotate(-90deg);
}
.map-head-copy {
  flex: 1 1 auto;
  min-width: 0;
  display: flex;
  flex-direction: column;
  align-items: center;
  gap: 2px;
  text-align: center;
}
.map-eyebrow {
  font-size: 9.5px;
  font-weight: 750;
  letter-spacing: 0.16em;
  text-transform: uppercase;
  color: rgba(255, 255, 255, 0.52);
}
.map-album {
  max-width: 100%;
  font-size: 12.5px;
  font-weight: 600;
  color: rgba(255, 255, 255, 0.9);
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}
.map-badge {
  position: absolute;
  top: -3px;
  right: -4px;
  min-width: 18px;
  height: 18px;
  padding: 0 5px;
  box-sizing: border-box;
  display: grid;
  place-items: center;
  border-radius: 999px;
  background: var(--accent, #f5c518);
  color: #151105;
  font-size: 10px;
  font-weight: 800;
  line-height: 1;
  box-shadow: 0 0 0 2px #06080d;
}

.map-stage {
  flex: 1 1 auto;
  min-height: 0;
  display: flex;
  align-items: center;
  justify-content: center;
  padding: 18px 0 14px;
}
.map-art {
  position: relative;
  height: 100%;
  max-height: min(74vw, 340px);
  aspect-ratio: 1 / 1;
  border-radius: 24px;
  overflow: hidden;
  background: #141926;
  box-shadow:
    0 26px 60px rgba(0, 0, 0, 0.52),
    0 2px 0 rgba(255, 255, 255, 0.06) inset;
  transition: transform 0.35s cubic-bezier(0.22, 1, 0.36, 1);
}
.map-art:not(.playing) {
  transform: scale(0.965);
}
.map-art.fallback {
  display: grid;
  place-items: center;
  color: rgba(245, 197, 24, 0.7);
  background:
    radial-gradient(circle at 30% 20%, rgba(245, 197, 24, 0.2), transparent 58%),
    #121726;
}
.map-art img {
  width: 100%;
  height: 100%;
  display: block;
  object-fit: cover;
}

.map-info {
  flex: none;
  min-width: 0;
  text-align: center;
  padding-bottom: 12px;
}
.map-title {
  margin: 0;
  font-size: 23px;
  line-height: 1.14;
  font-weight: 750;
  letter-spacing: -0.01em;
  color: #fff;
  display: -webkit-box;
  -webkit-box-orient: vertical;
  -webkit-line-clamp: 2;
  overflow: hidden;
  overflow-wrap: anywhere;
}
.map-artist {
  margin: 6px 0 0;
  font-size: 14.5px;
  font-weight: 500;
  color: rgba(255, 255, 255, 0.62);
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}

.map-seek {
  flex: none;
  padding: 2px 0 0;
}
.map-range {
  -webkit-appearance: none;
  appearance: none;
  display: block;
  width: 100%;
  height: 28px;
  margin: 0;
  padding: 0;
  background: transparent;
  cursor: pointer;
}
.map-range:disabled {
  opacity: 0.5;
}
.map-range::-webkit-slider-runnable-track {
  height: 6px;
  border-radius: 999px;
  background: linear-gradient(
    90deg,
    var(--accent, #f5c518) 0 var(--p, 0%),
    rgba(255, 255, 255, 0.36) var(--p, 0%) var(--b, 0%),
    rgba(255, 255, 255, 0.14) var(--b, 0%) 100%
  );
}
.map-range::-webkit-slider-thumb {
  -webkit-appearance: none;
  appearance: none;
  width: 14px;
  height: 14px;
  margin-top: -4px;
  box-sizing: border-box;
  border: none;
  border-radius: 50%;
  background: var(--accent, #f5c518);
  box-shadow: 0 0 0 5px rgba(245, 197, 24, 0.16);
}
.map-times {
  display: flex;
  justify-content: space-between;
  padding: 2px 2px 0;
  font-size: 11px;
  font-weight: 550;
  color: rgba(255, 255, 255, 0.46);
  font-variant-numeric: tabular-nums;
}

.map-controls {
  flex: none;
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 6px;
  padding: 8px 2px 2px;
}
.map-ctl {
  position: relative;
  width: 46px;
  height: 46px;
  flex: none;
  display: grid;
  place-items: center;
  padding: 0;
  border: none;
  border-radius: 50%;
  background: transparent;
  color: rgba(255, 255, 255, 0.86);
  transition:
    background-color 0.16s ease,
    color 0.16s ease,
    transform 0.14s ease;
}
.map-ctl:active:not(:disabled) {
  transform: scale(0.92);
  background: rgba(255, 255, 255, 0.08);
}
.map-ctl:disabled {
  opacity: 0.35;
}
.map-ctl.active {
  color: var(--accent, #f5c518);
  background: rgba(245, 197, 24, 0.12);
}
.map-skip {
  width: 52px;
  height: 52px;
}
.map-repeat-badge {
  position: absolute;
  top: 4px;
  right: 2px;
  min-width: 14px;
  height: 14px;
  padding: 0 3px;
  box-sizing: border-box;
  display: grid;
  place-items: center;
  border-radius: 999px;
  background: var(--accent, #f5c518);
  color: #151105;
  font-size: 8.5px;
  font-weight: 800;
  line-height: 1;
}
.map-play {
  width: 68px;
  height: 68px;
  flex: none;
  display: grid;
  place-items: center;
  padding: 0;
  border: none;
  border-radius: 50%;
  background: var(--accent, #f5c518);
  color: #151105;
  box-shadow: 0 12px 28px rgba(245, 197, 24, 0.22);
  transition:
    transform 0.15s ease,
    background-color 0.16s ease;
}
.map-play:active {
  transform: scale(0.94);
  background: #ffdc5e;
}
.map-play.buffering {
  background: rgba(245, 197, 24, 0.9);
}
.map-spinner {
  width: 26px;
  height: 26px;
  box-sizing: border-box;
  border-radius: 50%;
  border: 3px solid rgba(21, 17, 5, 0.25);
  border-top-color: #151105;
  animation: map-spin 0.85s linear infinite;
}
@keyframes map-spin {
  to {
    transform: rotate(360deg);
  }
}

.map-tools {
  flex: none;
  display: flex;
  align-items: center;
  justify-content: center;
  gap: 10px;
  padding: 10px 0 12px;
}
.map-pill {
  min-height: 38px;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  gap: 6px;
  padding: 0 15px;
  border-radius: 999px;
  border: 1px solid rgba(255, 255, 255, 0.11);
  background: rgba(255, 255, 255, 0.055);
  color: rgba(255, 255, 255, 0.86);
  font-size: 12.5px;
  font-weight: 650;
  white-space: nowrap;
  transition:
    background-color 0.16s ease,
    border-color 0.16s ease,
    transform 0.14s ease;
}
.map-pill:active:not(:disabled) {
  transform: scale(0.96);
  background: rgba(255, 255, 255, 0.1);
}
.map-pill:disabled {
  opacity: 0.4;
}
.map-pill.active {
  border-color: rgba(245, 197, 24, 0.55);
  background: rgba(245, 197, 24, 0.14);
  color: var(--accent, #f5c518);
}
.map-mute {
  min-width: 104px;
}

.map-upnext {
  flex: none;
  width: 100%;
  display: flex;
  align-items: center;
  gap: 10px;
  padding: 10px 12px;
  box-sizing: border-box;
  border-radius: 16px;
  border: 1px solid rgba(255, 255, 255, 0.09);
  background: rgba(255, 255, 255, 0.045);
  color: rgba(255, 255, 255, 0.72);
  text-align: left;
  transition: background-color 0.16s ease;
}
.map-upnext:active {
  background: rgba(255, 255, 255, 0.08);
}
.map-upnext-label {
  flex: none;
  font-size: 9.5px;
  font-weight: 750;
  letter-spacing: 0.13em;
  text-transform: uppercase;
  color: rgba(245, 197, 24, 0.86);
  padding-right: 10px;
  border-right: 1px solid rgba(255, 255, 255, 0.12);
}
.map-upnext-copy {
  flex: 1 1 auto;
  min-width: 0;
  display: flex;
  flex-direction: column;
  gap: 1px;
}
.map-upnext-title {
  font-size: 12.5px;
  font-weight: 650;
  color: rgba(255, 255, 255, 0.9);
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}
.map-upnext-sub {
  font-size: 11px;
  color: rgba(255, 255, 255, 0.46);
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}

@media (max-height: 640px) {
  .map-stage {
    padding: 10px 0;
  }
  .map-title {
    font-size: 20px;
  }
  .map-controls {
    padding-top: 2px;
  }
  .map-tools {
    padding: 6px 0 8px;
  }
  .map-play {
    width: 60px;
    height: 60px;
  }
}
@media (prefers-reduced-motion: reduce) {
  .map-ambient,
  .map-art,
  .map-round,
  .map-ctl,
  .map-play,
  .map-pill,
  .map-upnext {
    transition: none;
  }
  .map-spinner {
    animation-duration: 1.8s;
  }
}
:global(html.mobile-audio-open),
:global(html.mobile-audio-open body) {
  overflow: hidden;
}
.map-enter-active,
.map-leave-active {
  transition:
    transform 0.34s cubic-bezier(0.22, 1, 0.36, 1),
    opacity 0.24s ease;
}
.map-enter-from,
.map-leave-to {
  transform: translateY(5%);
  opacity: 0;
}
</style>
