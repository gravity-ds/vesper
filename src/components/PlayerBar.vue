<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, onMounted, ref, watch } from 'vue';
import Icon from '@/components/Icon.vue';
import { formatTicks, imageUrl, TICKS_PER_SECOND } from '@/lib/format';
import { useHandoffStore } from '@/stores/handoff';
import { usePlayerStore } from '@/stores/player';

withDefaults(defineProps<{ flush?: boolean }>(), { flush: false });

const player = usePlayerStore();
const handoff = useHandoffStore();

const visible = computed(() => !!player.current);

const artUrl = computed(() => {
  const item = player.current;
  if (!item?.imageItemId || !item.imageTag) return '';
  return imageUrl(item.imageItemId, 'Primary', { tag: item.imageTag, max: 160 });
});

const durationSeconds = computed(() => {
  const d = player.status.durationTicks || player.current?.durationTicks || 0;
  return Math.max(0, d / TICKS_PER_SECOND);
});

const positionTicks = computed(() => player.status.positionTicks);

const seeking = ref<number | null>(null);
const seekAck = ref(false);
let seekTimer: number | null = null;
let seekAckTimer: number | null = null;
const seekingSeconds = computed(() =>
  seeking.value != null ? seeking.value : positionTicks.value / TICKS_PER_SECOND,
);

function clearSeeking() {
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

watch(
  () => player.current?.uid,
  () => {
    clearSeeking();
  },
);

const seekSettled = computed(() => {
  if (seeking.value == null) return false;
  if (player.status.seeking) return false;
  if (!player.status.loaded) return false;
  if (!seekAck.value) return false;
  return Math.abs(positionTicks.value / TICKS_PER_SECOND - seeking.value) <= 2.5;
});

watch(seekSettled, (settled) => {
  if (settled) clearSeeking();
});

watch(
  () => player.status.seeking,
  (value) => {
    if (value) seekAck.value = true;
  },
);

function onSeekInput(event: Event) {
  seeking.value = Number((event.target as HTMLInputElement).value);
}
function onSeekCommit(event: Event) {
  const seconds = Number((event.target as HTMLInputElement).value);
  // Keep the slider at the requested target until the seek lands in mpv.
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

const volumeDragging = ref<number | null>(null);
const volumeValue = computed(() =>
  volumeDragging.value != null ? volumeDragging.value : Math.round(player.status.volume),
);
function onVolumeInput(event: Event) {
  volumeDragging.value = Number((event.target as HTMLInputElement).value);
}
function onVolumeCommit(event: Event) {
  const value = Number((event.target as HTMLInputElement).value);
  volumeDragging.value = null;
  void player.setVolume(value);
}

// Big Picture: the inline volume slider is replaced by a round volume button
// (like the mute button) opening a small popover, so D-pad navigation moves
// freely across the transport controls without landing on a slider.
const bigPicture = document.documentElement.classList.contains('platform-bigpicture');
const volumeOpen = ref(false);
const volumeBtnRef = ref<HTMLElement | null>(null);
const volumePopRef = ref<HTMLElement | null>(null);
const volumePopInput = ref<HTMLInputElement | null>(null);

function focusSpatial(el: HTMLElement | null): void {
  if (!el) return;
  document.querySelectorAll<HTMLElement>('[data-spatial-focus]').forEach((node) => {
    if (node !== el) node.removeAttribute('data-spatial-focus');
  });
  try {
    el.focus({ preventScroll: true });
  } catch {
    el.focus();
  }
  el.setAttribute('data-spatial-focus', '');
}

function openVolumePopover(): void {
  if (!bigPicture || volumeOpen.value) return;
  volumeOpen.value = true;
  void nextTick(() => focusSpatial(volumePopInput.value));
}

function closeVolumePopover(restoreFocus = true): void {
  if (!volumeOpen.value) return;
  volumeOpen.value = false;
  if (restoreFocus) {
    void nextTick(() => focusSpatial(volumeBtnRef.value));
  }
}

function toggleVolumePopover(): void {
  if (volumeOpen.value) closeVolumePopover(true);
  else openVolumePopover();
}

function onDocPointerDown(event: PointerEvent): void {
  if (!volumeOpen.value) return;
  const target = event.target as Node | null;
  if (!target) return;
  if (volumePopRef.value?.contains(target) || volumeBtnRef.value?.contains(target)) return;
  closeVolumePopover(false);
}

// Capture phase: Escape closes the volume popover before view/player handlers.
function onVolumeKeydown(event: KeyboardEvent): void {
  if (event.key === 'Escape' && volumeOpen.value) {
    event.preventDefault();
    event.stopImmediatePropagation();
    closeVolumePopover(true);
  }
}

onMounted(() => {
  if (!bigPicture) return;
  document.addEventListener('pointerdown', onDocPointerDown, true);
  window.addEventListener('keydown', onVolumeKeydown, true);
});
onBeforeUnmount(() => {
  document.removeEventListener('pointerdown', onDocPointerDown, true);
  window.removeEventListener('keydown', onVolumeKeydown, true);
});
watch(
  () => player.current?.uid,
  () => closeVolumePopover(false),
);

const seekPercent = computed(() => {
  const total = durationSeconds.value;
  if (total <= 0) return 0;
  return Math.min(100, Math.max(0, (seekingSeconds.value / total) * 100));
});
const volumePercent = computed(() => Math.min(100, Math.max(0, volumeValue.value)));

const repeatLabel = computed(() => {
  if (player.snapshot.repeat === 'one') return '1';
  if (player.snapshot.repeat === 'all') return '∞';
  return '';
});
const repeatTitle = computed(() => {
  if (player.snapshot.repeat === 'one') return 'Повтор: один трек';
  if (player.snapshot.repeat === 'all') return 'Повтор: вся очередь';
  return 'Повтор выключен';
});

const disabled = computed(() => !player.current);

const mobileLayout = document.documentElement.classList.contains('platform-mobile');

function openVideoPlayer() {
  if (player.isVideo) player.openCinema();
}

function openNowPlaying() {
  if (player.isVideo) player.openCinema();
  else if (mobileLayout && player.current?.isAudio) player.openAudioPlayer();
}

const mobileAudioClickable = computed(
  () => mobileLayout && !!player.current?.isAudio,
);

const buffering = computed(() => !!player.current && player.busy);

/** Stop playback and make sure no overlay (cinema / queue / quick menu) lingers. */
async function stopPlayback() {
  await player.stop();
  player.closeCinema();
  player.showQueue = false;
  player.error = null;
}
</script>

<template>
  <footer v-if="visible" class="player-bar" :class="{ playing: player.isPlaying, flush }" aria-label="Управление воспроизведением">
    <div class="player-error" v-if="player.error">{{ player.error }}</div>
    <div class="player-grid">
      <button
        class="now"
        :class="{ clickable: player.isVideo || mobileAudioClickable }"
        type="button"
        :title="player.isVideo || mobileAudioClickable ? 'Открыть плеер' : ''"
        :aria-label="player.isVideo || mobileAudioClickable ? 'Открыть плеер' : undefined"
        @click="openNowPlaying"
      >
        <span class="cover" :class="{ audio: player.current?.isAudio }">
          <img v-if="artUrl" :src="artUrl" alt="" />
          <Icon v-else :name="player.current?.isAudio ? 'music' : 'film'" :size="20" />
          <span class="eq eq-cover" :class="{ playing: player.isPlaying, paused: !player.isPlaying }" aria-hidden="true">
            <i /><i /><i />
          </span>
        </span>
        <span class="meta">
          <span class="title" :title="player.current?.title">{{ player.current?.title ?? 'Ничего не играет' }}</span>
          <span class="subtitle" :title="player.current?.subtitle ?? ''">
            {{ player.current?.subtitle || (player.current?.isAudio ? 'Музыка' : 'Видео') }}
            <span v-if="buffering" class="buffering"> · {{ player.current?.isAudio ? 'буферизация…' : 'загрузка…' }}</span>
          </span>
        </span>
      </button>

      <div class="center">
        <div class="controls">
          <button
            class="btn ghost icon"
            :class="{ active: player.snapshot.repeat !== 'off' }"
            type="button"
            :title="repeatTitle"
            :aria-label="repeatTitle"
            @click="player.cycleRepeat()"
          >
            <Icon name="repeat" :size="17" />
            <span v-if="repeatLabel" class="repeat-badge">{{ repeatLabel }}</span>
          </button>
          <button class="btn ghost icon" type="button" title="Предыдущий" aria-label="Предыдущий" :disabled="disabled" @click="player.previous()">
            <Icon name="prev" :size="18" />
          </button>
          <button
            class="btn primary play-btn"
            :class="{ 'is-buffering': buffering }"
            type="button"
            :title="buffering ? 'Буферизация…' : player.isPlaying ? 'Пауза' : 'Играть'"
            :aria-label="buffering ? 'Буферизация' : player.isPlaying ? 'Пауза' : 'Играть'"
            :aria-busy="buffering"
            :disabled="disabled"
            @click="player.toggle()"
          >
            <span v-if="buffering" class="bp-spinner" aria-hidden="true" />
            <Icon v-else :name="player.isPlaying ? 'pause' : 'play'" :size="20" />
          </button>
          <button class="btn ghost icon" type="button" title="Следующий" aria-label="Следующий" :disabled="disabled" @click="player.next()">
            <Icon name="next" :size="18" />
          </button>
          <button class="btn ghost icon" type="button" title="Остановить" aria-label="Остановить" :disabled="disabled" @click="stopPlayback">
            <Icon name="stop" :size="15" />
          </button>
        </div>
        <div class="seek">
          <span class="time">{{ formatTicks(seekingSeconds * TICKS_PER_SECOND) }}</span>
          <input
            class="range"
            type="range"
            min="0"
            :max="Math.max(1, Math.round(durationSeconds))"
            step="1"
            :value="seekingSeconds"
            :disabled="!player.current || durationSeconds <= 0"
            :style="{ '--p': seekPercent + '%' }"
            aria-label="Позиция воспроизведения"
            @input="onSeekInput"
            @change="onSeekCommit"
          />
          <span class="time">{{ formatTicks(durationSeconds * TICKS_PER_SECOND) }}</span>
        </div>
      </div>

      <div class="side">
        <button
          class="btn ghost icon"
          :class="{ active: bigPicture && player.status.muted }"
          type="button"
          :title="player.status.muted ? 'Включить звук' : 'Выключить звук'"
          :aria-label="player.status.muted ? 'Включить звук' : 'Выключить звук'"
          :aria-pressed="bigPicture ? player.status.muted : undefined"
          @click="player.setMuted(!player.status.muted)"
        >
          <Icon :name="bigPicture ? 'mute' : player.status.muted ? 'mute' : 'volume'" :size="19" />
        </button>
        <button
          v-if="bigPicture"
          ref="volumeBtnRef"
          class="btn ghost icon volume-toggle"
          :class="{ active: volumeOpen }"
          type="button"
          title="Громкость"
          aria-label="Громкость"
          aria-haspopup="dialog"
          :aria-expanded="volumeOpen"
          @click.stop="toggleVolumePopover"
        >
          <Icon name="volume" :size="19" />
        </button>
        <input
          v-if="!bigPicture"
          class="range volume"
          type="range"
          min="0"
          max="100"
          step="1"
          :value="volumeValue"
          :style="{ '--p': volumePercent + '%' }"
          aria-label="Громкость"
          @input="onVolumeInput"
          @change="onVolumeCommit"
        />
        <button
          v-if="player.isVideo"
          class="btn ghost icon"
          type="button"
          title="Открыть плеер"
          aria-label="Открыть плеер"
          @click="openVideoPlayer"
        >
          <Icon name="fullscreen" :size="18" />
        </button>
        <button
          class="btn ghost icon"
          :class="{ active: handoff.busy }"
          type="button"
          title="Передать на другое устройство (удерживайте T)"
          aria-label="Передать на другое устройство"
          @click="handoff.openWheel({ mode: 'click' })"
        >
          <Icon name="cast" :size="19" />
        </button>
        <button
          class="btn ghost icon queue-toggle"
          :class="{ active: player.showQueue }"
          type="button"
          :title="`Очередь (${player.queue.length})`"
          aria-label="Очередь"
          @click="player.showQueue = !player.showQueue"
        >
          <Icon name="queue" :size="19" />
          <span v-if="player.queue.length" class="queue-count">{{ player.queue.length }}</span>
        </button>

        <div
          v-if="bigPicture && volumeOpen"
          ref="volumePopRef"
          class="volume-pop bp-popover"
          role="dialog"
          aria-label="Громкость"
          @click.stop
        >
          <div class="volume-pop-head">
            <span>Громкость</span>
            <b>{{ Math.round(volumeValue) }}%</b>
          </div>
          <input
            ref="volumePopInput"
            class="range volume-pop-range"
            type="range"
            min="0"
            max="100"
            step="1"
            :value="volumeValue"
            :style="{ '--p': volumePercent + '%' }"
            aria-label="Громкость"
            @input="onVolumeInput"
            @change="onVolumeCommit"
          />
        </div>
      </div>
    </div>
  </footer>
</template>

<style scoped lang="scss">
.player-bar {
  --glass-yellow: #f5c518;
  position: fixed;
  left: calc(var(--sidebar-w) + 16px);
  right: 16px;
  bottom: 14px;
  z-index: 50;
  height: var(--player-h);
  padding: 8px 16px 9px;
  border-radius: 21px;
  border: 1px solid rgba(255, 255, 255, 0.12);
  background: #10131c;
  display: flex;
  flex-direction: column;
  justify-content: center;
}
.player-bar.flush {
  left: 16px;
}
.player-error {
  position: absolute;
  top: -38px;
  left: 14px;
  right: 14px;
  padding: 6px 12px;
  border-radius: 999px;
  border: 1px solid rgba(255, 92, 122, 0.32);
  background: #1a0e14;
  font-size: 12.5px;
  color: #ff9fb1;
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}
.player-grid {
  display: grid;
  grid-template-columns: minmax(180px, 1fr) minmax(300px, 1.5fr) minmax(170px, 1fr);
  align-items: center;
  gap: 16px;
}
.now {
  display: flex;
  align-items: center;
  gap: 12px;
  min-width: 0;
  padding: 0 8px 0 0;
  border: none;
  background: none;
  color: inherit;
  font: inherit;
  text-align: left;
  cursor: default;
}
.now.clickable {
  cursor: pointer;
}
.now.clickable:hover .title {
  color: var(--glass-yellow);
}
.meta {
  display: flex;
  flex-direction: column;
  min-width: 0;
}
.cover {
  position: relative;
  width: 52px;
  height: 52px;
  border-radius: 14px;
  overflow: hidden;
  flex: none;
  background: rgba(255, 255, 255, 0.06);
  display: grid;
  place-items: center;
  color: rgba(255, 255, 255, 0.6);
  border: 1px solid rgba(255, 255, 255, 0.14);
  transition: border-color 0.18s ease;
}
.now.clickable:hover .cover {
  transform: scale(1.05);
  border-color: rgba(245, 197, 24, 0.6);
}
.cover img {
  width: 100%;
  height: 100%;
  object-fit: cover;
}
.eq-cover {
  position: absolute;
  left: 4px;
  bottom: 4px;
  height: 17px;
  padding: 3px 4px;
  border-radius: 6px;
  background: #10131c;
  border: 1px solid rgba(255, 255, 255, 0.1);
  color: rgba(255, 255, 255, 0.65);
}
.eq-cover i {
  width: 3px;
}
.eq-cover.playing {
  color: var(--glass-yellow);
}
.meta {
  min-width: 0;
}
.title {
  display: block;
  font-size: 14px;
  font-weight: 650;
  color: #fff;
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
  transition: color 0.2s ease;
}
.subtitle {
  display: block;
  font-size: 12.5px;
  color: rgba(255, 255, 255, 0.55);
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}
.buffering {
  color: var(--glass-yellow);
  animation: buffering-pulse 1.4s ease-in-out infinite;
}
@keyframes buffering-pulse {
  50% {
    opacity: 0.5;
  }
}
.center {
  display: flex;
  flex-direction: column;
  gap: 4px;
  align-items: center;
  min-width: 0;
}
.controls {
  display: flex;
  align-items: center;
  gap: 2px;
}
.btn.icon {
  position: relative;
  width: 34px;
  height: 34px;
  padding: 0;
  border-radius: 50%;
  border: none;
  background: transparent;
  color: rgba(255, 255, 255, 0.72);
  transition:
    background-color 0.18s ease,
    color 0.18s ease,
    transform 0.16s ease;
}
.btn.icon:hover:not(:disabled) {
  background: rgba(255, 255, 255, 0.1);
  border-color: transparent;
  color: #fff;
}
.btn.icon:active:not(:disabled) {
  transform: scale(0.93);
}
.btn.icon.active {
  background: rgba(245, 197, 24, 0.14);
  border-color: transparent;
  color: var(--glass-yellow);
}
.play-btn,
.btn.primary.play-btn {
  width: 42px;
  height: 42px;
  padding: 0;
  margin: 0 5px;
  border: none;
  border-radius: 50%;
  background: var(--accent);
  color: #0a0b0f;
}
.play-btn:hover:not(:disabled),
.btn.primary.play-btn:hover:not(:disabled) {
  background: var(--accent-strong);
  color: #0a0b0f;
}
.play-btn:active:not(:disabled) {
  background: #d9ad10;
}
.play-btn:disabled {
  opacity: 0.45;
}
.repeat-badge {
  position: absolute;
  margin-left: 13px;
  margin-top: -11px;
  font-size: 9px;
  font-weight: 800;
  background: var(--glass-yellow);
  color: #0a0b0f;
  border-radius: 5px;
  padding: 0 3px;
  line-height: 1.3;
}
.seek {
  display: flex;
  align-items: center;
  gap: 9px;
  width: 100%;
}
.time {
  font-size: 11px;
  color: rgba(255, 255, 255, 0.48);
  font-variant-numeric: tabular-nums;
  min-width: 38px;
  text-align: center;
}
.range {
  -webkit-appearance: none;
  appearance: none;
  flex: 1;
  min-width: 0;
  height: 18px;
  margin: 0;
  padding: 0;
  background: transparent;
  cursor: pointer;
}
.range::-webkit-slider-runnable-track {
  height: 4px;
  border-radius: 999px;
  background: rgba(255, 255, 255, 0.2);
}
.range::-webkit-slider-thumb {
  -webkit-appearance: none;
  appearance: none;
  width: 12px;
  height: 12px;
  margin-top: -4px;
  box-sizing: border-box;
  border-radius: 50%;
  background: var(--glass-yellow);
  border: 2px solid var(--glass-yellow);
  transition: transform 0.12s ease;
}
.range:hover::-webkit-slider-thumb {
  transform: scale(1.18);
}
.range:focus-visible {
  outline: none;
}
.range:focus-visible::-webkit-slider-thumb {
  outline: 2px solid var(--tv-focus);
  outline-offset: 2px;
}
.range:disabled {
  opacity: 0.5;
  cursor: default;
}
.volume {
  width: 84px;
  flex: none;
}
.side {
  position: relative;
  display: flex;
  align-items: center;
  justify-content: flex-end;
  gap: 2px;
}
.volume-pop {
  position: absolute;
  right: 0;
  bottom: calc(100% + 36px);
  z-index: 60;
  width: 280px;
  display: flex;
  flex-direction: column;
  gap: 8px;
  padding: 12px 14px 14px;
  border-radius: 14px;
  border: 1px solid rgba(255, 255, 255, 0.14);
  background: #10131c;
  box-shadow: 0 18px 40px rgba(0, 0, 0, 0.45);
}
.volume-pop-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  font-size: 12.5px;
  color: rgba(255, 255, 255, 0.6);
}
.volume-pop-head b {
  color: #fff;
  font-variant-numeric: tabular-nums;
}
.volume-pop-range {
  width: 100%;
  flex: none;
  height: 24px;
}
.volume-pop-range::-webkit-slider-runnable-track {
  height: 6px;
  border-radius: 999px;
  background: linear-gradient(
    90deg,
    var(--glass-yellow) 0 var(--p, 0%),
    rgba(255, 255, 255, 0.2) var(--p, 0%) 100%
  );
}
.volume-pop-range::-webkit-slider-thumb {
  width: 16px;
  height: 16px;
  margin-top: -5px;
  background: var(--glass-yellow);
  border: none;
}
.queue-count {
  position: absolute;
  top: 1px;
  right: 0;
  font-size: 9.5px;
  font-weight: 800;
  background: var(--glass-yellow);
  color: #0a0b0f;
  padding: 0 4px;
  border-radius: 6px;
  line-height: 1.4;
}
@media (max-width: 1180px) {
  .player-grid {
    grid-template-columns: minmax(150px, 1fr) minmax(260px, 1.5fr) auto;
    gap: 12px;
  }
  .volume {
    display: none;
  }
}
@media (max-width: 860px) {
  .player-bar {
    left: calc(56px + 12px);
    right: 12px;
    bottom: 10px;
    padding: 8px 12px;
  }
  .player-bar.flush {
    left: 12px;
  }
  .side {
    display: none;
  }
  .player-grid {
    grid-template-columns: minmax(0, 1fr) minmax(220px, 1.6fr);
  }
}
</style>
