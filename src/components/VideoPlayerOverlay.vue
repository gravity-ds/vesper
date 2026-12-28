<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, onMounted, ref, watch } from 'vue';
import { getCurrentWindow } from '@tauri-apps/api/window';
import Icon from '@/components/Icon.vue';
import { api } from '@/lib/api';
import { formatTicks, imageUrl, TICKS_PER_SECOND } from '@/lib/format';
import { SLEEP_TIMER_PRESETS } from '@/lib/sleepTimer';
import { focusInitialSpatial } from '@/lib/tvNav';
import type {
  AudioLevelingMode,
  AudioTrackInfo,
  SubtitleTrackInfo,
  TimelineMarker,
  TimelineMarkerKind,
  VideoScalingMode,
} from '@/lib/types';
import { useHandoffStore } from '@/stores/handoff';
import { usePlayerStore } from '@/stores/player';
import { useSleepTimerStore } from '@/stores/sleepTimer';

const player = usePlayerStore();
const handoff = useHandoffStore();
const sleep = useSleepTimerStore();

const rootRef = ref<HTMLElement | null>(null);
const isFullscreen = ref(false);
const seeking = ref<number | null>(null);
const pendingSeek = ref<number | null>(null);
const seekAck = ref(false);
const volumeDragging = ref<number | null>(null);
const controlsVisible = ref(true);
const audioMenuOpen = ref(false);
const subtitleMenuOpen = ref(false);
const speedMenuOpen = ref(false);
const sleepMenuOpen = ref(false);
const switchingAudio = ref<number | null>(null);
const switchingSubtitle = ref(false);
const zoomHint = ref<string | null>(null);
const AUTO_NEXT_SECONDS = 10;
const AUTO_NEXT_RING_RADIUS = 15;
const AUTO_NEXT_RING_CIRCUMFERENCE = 2 * Math.PI * AUTO_NEXT_RING_RADIUS;
const autoNextCountdown = ref(AUTO_NEXT_SECONDS);
const autoNextProgress = ref(1);
const autoNextTriggered = ref(false);

let hideTimer: number | null = null;
let pendingSeekTimer: number | null = null;
let seekAckTimer: number | null = null;
let scalingTimer: number | null = null;
let zoomHintTimer: number | null = null;
let autoNextTimer: number | null = null;
let autoNextRemainingMs = AUTO_NEXT_SECONDS * 1000;
let autoNextLastTick = 0;
let unlistenResize: (() => void) | null = null;

const scalingLabels: Record<VideoScalingMode, string> = {
  fit: 'Вписать',
  fill: 'Заполнить',
  auto: 'Авто',
};
const scalingDescriptions: Record<VideoScalingMode, string> = {
  fit: 'кадр целиком, без обрезки',
  fill: 'на весь экран, края кадра обрезаются',
  auto: 'автоматически по соотношению сторон',
};
const scalingLabel = computed(() => scalingLabels[player.videoScaling] ?? 'Авто');
const scalingTitle = computed(
  () =>
    `Масштаб видео: ${scalingLabel.value} (${scalingDescriptions[player.videoScaling] ?? ''}). ` +
    'Нажмите для переключения: Вписать → Заполнить → Авто. ' +
    'Щипок двумя пальцами / Ctrl+колесо / Z — заполнить экран или вернуть оригинал',
);

const audioLevelingLabels: Record<AudioLevelingMode, string> = {
  off: 'Выкл',
  comfort: 'Комфорт',
  night: 'Ночной',
};
const audioLevelingShortLabel = computed(() =>
  player.audioLeveling === 'off' ? '' : audioLevelingLabels[player.audioLeveling],
);
const audioLevelingTitle = computed(
  () =>
    `Выравнивание громкости: ${audioLevelingLabels[player.audioLeveling] ?? 'Выкл'}. ` +
    'Нажмите для переключения: Выкл → Комфорт → Ночной',
);

function flashHint(text: string) {
  zoomHint.value = text;
  if (zoomHintTimer != null) window.clearTimeout(zoomHintTimer);
  zoomHintTimer = window.setTimeout(() => {
    zoomHint.value = null;
    zoomHintTimer = null;
  }, 1300);
}

async function cycleAudioLeveling() {
  const order: AudioLevelingMode[] = ['off', 'comfort', 'night'];
  const next = order[(order.indexOf(player.audioLeveling) + 1) % order.length];
  await player.setAudioLeveling(next);
  if (player.audioLeveling === next) {
    flashHint(`Выравнивание громкости: ${audioLevelingLabels[next]}`);
  }
  wake();
}

function cycleScaling() {
  void player.cycleVideoScaling();
  wake();
}

function scheduleScalingRefresh() {
  if (scalingTimer != null) window.clearTimeout(scalingTimer);
  scalingTimer = window.setTimeout(() => {
    scalingTimer = null;
    void player.refreshScaling();
  }, 90);
}

const durationSeconds = computed(() => {
  const d = player.status.durationTicks || player.current?.durationTicks || 0;
  return Math.max(0, d / TICKS_PER_SECOND);
});
const positionSeconds = computed(() => player.status.positionTicks / TICKS_PER_SECOND);
// While the user drags the slider we follow the pointer; after release we keep
// the slider pinned to the requested target until the seek has actually landed
// in mpv (so stale time-pos updates never yank it back).
const displaySeconds = computed(() => {
  if (seeking.value != null) return seeking.value;
  if (pendingSeek.value != null) return pendingSeek.value;
  return positionSeconds.value;
});
const seekingNow = computed(() => pendingSeek.value != null || !!player.status.seeking);
const progressPercent = computed(() => {
  if (durationSeconds.value <= 0) return 0;
  return Math.min(100, Math.max(0, (displaySeconds.value / durationSeconds.value) * 100));
});
const volumeValue = computed(() =>
  volumeDragging.value != null ? volumeDragging.value : Math.round(player.status.volume),
);
// Keep the loading curtain until frames/position really start moving, not
// just until mpv reports `file-loaded` (otherwise a black gap is visible while
// the first frame is being decoded/uploaded). A paused-but-loaded item (e.g.
// handoff preparation) shows its controls without a spinner, while the blurred
// pre-start layer stays until playback really advances.
// Mount can happen while the engine is still buffering (`loaded` is true
// during BUFFERING on Android): only treat already-advancing picture as
// started, otherwise the pre-start blur/reveal must still play.
const playbackStarted = ref(
  player.status.loaded &&
    !player.status.buffering &&
    !player.status.paused &&
    player.status.positionTicks > 0,
);
const pausedFrameReady = ref(player.status.loaded && player.status.paused);
const loadedBaselineTicks = ref<number | null>(
  player.status.loaded ? player.status.positionTicks : null,
);
const waitingForPlaybackStart = computed(() => {
  const st = player.status;
  if (!st.loaded) return true;
  if (playbackStarted.value || pausedFrameReady.value) return false;
  if (st.paused) return false;
  return true;
});
const loading = computed(() => waitingForPlaybackStart.value);
const videoLive = computed(() => !loading.value && player.status.loaded);
const BLUR_REVEAL_MS = 720;

function setVideoBlur(strength: number, durationMs = 0) {
  void api.playerSetVideoBlur(strength, durationMs).catch(() => {});
}
const spinning = computed(
  () => player.status.buffering || !!player.status.stalled || seekingNow.value,
);
const title = computed(() => player.current?.title ?? '');
const subtitle = computed(() => player.current?.subtitle ?? '');
const artUrl = computed(() => {
  const item = player.current;
  if (!item?.imageItemId || !item.imageTag) return '';
  // Cached thumbnail feeds the heavily blurred pre-playback backdrop, so the
  // blur appears immediately on open.
  return imageUrl(item.imageItemId, 'Primary', { tag: item.imageTag, max: 240 });
});

const LANGUAGE_LABELS: Record<string, string> = {
  rus: 'Русский',
  ru: 'Русский',
  ukr: 'Украинский',
  uk: 'Украинский',
  eng: 'Английский',
  en: 'Английский',
  deu: 'Немецкий',
  ger: 'Немецкий',
  fre: 'Французский',
  fra: 'Французский',
  spa: 'Испанский',
  ita: 'Итальянский',
  jpn: 'Японский',
  kor: 'Корейский',
  zho: 'Китайский',
  chi: 'Китайский',
  pol: 'Польский',
  tur: 'Турецкий',
  ces: 'Чешский',
  cze: 'Чешский',
  bel: 'Белорусский',
  kaz: 'Казахский',
  geo: 'Грузинский',
  hye: 'Армянский',
};

function languageLabel(code?: string | null): string {
  const key = (code ?? '').trim().toLowerCase();
  if (!key) return '';
  return LANGUAGE_LABELS[key] ?? key.toUpperCase();
}

function channelsLabel(channels?: number | null): string {
  if (!channels || channels <= 0) return '';
  if (channels === 1) return 'Моно';
  if (channels === 2) return 'Стерео';
  if (channels === 6) return '5.1';
  if (channels === 8) return '7.1';
  return `${channels} кан.`;
}

function audioTrackTitle(track: AudioTrackInfo): string {
  const title = track.title?.trim();
  if (title) return title;
  const language = languageLabel(track.language);
  if (language) return language;
  const display = track.displayTitle?.trim();
  if (display) {
    const head = display.split(/\s+-\s+/)[0]?.trim();
    if (head) return head;
  }
  return `Дорожка ${track.streamIndex}`;
}

function audioTrackMeta(track: AudioTrackInfo): string {
  const parts: string[] = [];
  if (track.title?.trim()) {
    const language = languageLabel(track.language);
    if (language) parts.push(language);
  }
  const profile = track.profile?.trim();
  if (profile) parts.push(profile);
  else if (track.codec?.trim()) parts.push(track.codec.trim().toUpperCase());
  const layout = track.channelLayout?.trim() || channelsLabel(track.channels);
  if (layout) parts.push(layout);
  if (!parts.length) {
    const display = track.displayTitle?.trim();
    if (display) {
      const tail = display
        .split(/\s+-\s+/)
        .slice(1)
        .join(' · ');
      if (tail) parts.push(tail);
    }
  }
  return parts.join(' · ');
}

const audioTracks = computed(() => player.audioTracks);
const hasAudioChoices = computed(() => audioTracks.value.length > 1);
const activeAudio = computed<AudioTrackInfo | null>(() => {
  const aid = player.status.audioTrack;
  if (aid != null) {
    const active = audioTracks.value.find((track) => track.aid === aid);
    if (active) return active;
  }
  return audioTracks.value.find((track) => track.isDefault) ?? audioTracks.value[0] ?? null;
});
const audioButtonLabel = computed(() =>
  activeAudio.value ? audioTrackTitle(activeAudio.value) : 'Озвучка',
);
const audioButtonTitle = computed(() =>
  activeAudio.value
    ? `Озвучка: ${audioTrackTitle(activeAudio.value)}. Нажмите, чтобы выбрать дорожку`
    : 'Выбор озвучки',
);

function isActiveAudio(track: AudioTrackInfo): boolean {
  return activeAudio.value?.aid === track.aid;
}

const subtitleTracks = computed(() => player.subtitleTracks);
const hasSubtitleChoices = computed(() => subtitleTracks.value.length > 0);
const activeSubtitle = computed<SubtitleTrackInfo | null>(() => {
  const sid = player.status.subtitleTrack;
  if (sid == null) return null;
  return subtitleTracks.value.find((track) => track.sid === sid) ?? null;
});
const subtitleButtonTitle = computed(() =>
  activeSubtitle.value
    ? `Субтитры: ${subtitleTrackTitle(activeSubtitle.value)}. Нажмите, чтобы выбрать`
    : 'Субтитры',
);

function subtitleTrackTitle(track: SubtitleTrackInfo): string {
  const title = track.title?.trim();
  if (title) return title;
  const lang = languageLabel(track.language);
  if (lang) return lang;
  return `Субтитры ${track.streamIndex}`;
}

function subtitleTrackMeta(track: SubtitleTrackInfo): string {
  const parts: string[] = [];
  const lang = languageLabel(track.language);
  if (lang && track.title?.trim()) parts.push(lang);
  if (track.codec?.trim()) parts.push(track.codec.trim().toUpperCase());
  if (track.isForced) parts.push('принудительные');
  if (track.isExternal) parts.push('внешние');
  return parts.join(' · ');
}

function isTvUi(): boolean {
  return document.documentElement.classList.contains('platform-bigpicture');
}
// Big Picture shell (TV remote / gamepad / keyboard): the player's volume
// control is a plain mute toggle, no inline slider to get stuck on.
const tvUi = isTvUi();

/** Focus a player control on TV remotes (D-pad), marking it for the focus ring. */
function focusTvFirst(selectors: string[]): boolean {
  if (!isTvUi()) return false;
  for (const selector of selectors) {
    const el = document.querySelector<HTMLElement>(selector);
    if (!el) continue;
    el.focus({ preventScroll: true });
    el.setAttribute('data-spatial-focus', '');
    return true;
  }
  return false;
}

function focusAudioButton(): void {
  if (!isTvUi()) return;
  void nextTick(() => focusTvFirst(['.vp-audio', '.vp-pill-close']));
}

function focusSubtitleButton(): void {
  if (!isTvUi()) return;
  void nextTick(() => focusTvFirst(['.vp-subtitle', '.vp-pill-close']));
}

function focusSpeedButton(): void {
  if (!isTvUi()) return;
  void nextTick(() => focusTvFirst(['.vp-speed-btn', '.vp-pill-close']));
}

function focusSleepButton(): void {
  if (!isTvUi()) return;
  void nextTick(() => focusTvFirst(['.vp-sleep', '.vp-pill-close']));
}

function closeSleepMenu(restoreFocus = true) {
  if (!sleepMenuOpen.value) return;
  sleepMenuOpen.value = false;
  wake();
  if (restoreFocus) focusSleepButton();
}

function closeAudioMenu() {
  if (!audioMenuOpen.value) return;
  audioMenuOpen.value = false;
  wake();
  focusAudioButton();
}

function closeSubtitleMenu() {
  if (!subtitleMenuOpen.value) return;
  subtitleMenuOpen.value = false;
  wake();
  focusSubtitleButton();
}

function onMenuScrimClick() {
  if (speedMenuOpen.value) closeSpeedMenu();
  if (audioMenuOpen.value) closeAudioMenu();
  if (subtitleMenuOpen.value) closeSubtitleMenu();
  if (sleepMenuOpen.value) closeSleepMenu();
}

function toggleAudioMenu() {
  if (!hasAudioChoices.value) return;
  if (audioMenuOpen.value) {
    closeAudioMenu();
    return;
  }
  if (speedMenuOpen.value) speedMenuOpen.value = false;
  if (subtitleMenuOpen.value) subtitleMenuOpen.value = false;
  if (sleepMenuOpen.value) sleepMenuOpen.value = false;
  audioMenuOpen.value = true;
  controlsVisible.value = true;
  clearHideTimer();
  void nextTick(() => {
    document.querySelector('.vp-audio-track.active')?.scrollIntoView({ block: 'nearest' });
    focusTvFirst(['.vp-audio-popover .vp-audio-track.active', '.vp-audio-popover .vp-audio-track']);
  });
}

function toggleSubtitleMenu() {
  if (!hasSubtitleChoices.value) return;
  if (subtitleMenuOpen.value) {
    closeSubtitleMenu();
    return;
  }
  if (speedMenuOpen.value) speedMenuOpen.value = false;
  if (audioMenuOpen.value) audioMenuOpen.value = false;
  if (sleepMenuOpen.value) sleepMenuOpen.value = false;
  subtitleMenuOpen.value = true;
  controlsVisible.value = true;
  clearHideTimer();
  void nextTick(() => {
    document
      .querySelector('.vp-subtitle-popover .vp-audio-track.active')
      ?.scrollIntoView({ block: 'nearest' });
    focusTvFirst([
      '.vp-subtitle-popover .vp-audio-track.active',
      '.vp-subtitle-popover .vp-audio-track',
    ]);
  });
}

async function selectSubtitle(track: SubtitleTrackInfo | null) {
  if (switchingSubtitle.value) return;
  const targetIndex = track ? track.streamIndex : -1;
  const currentIndex = activeSubtitle.value?.streamIndex ?? -1;
  subtitleMenuOpen.value = false;
  if (targetIndex === currentIndex) {
    wake();
    focusSubtitleButton();
    return;
  }
  switchingSubtitle.value = true;
  try {
    await player.setSubtitleStreamIndex(targetIndex);
  } finally {
    switchingSubtitle.value = false;
    wake();
    focusSubtitleButton();
  }
}

async function selectAudioTrack(track: AudioTrackInfo) {
  if (switchingAudio.value != null) return;
  const wasActive = isActiveAudio(track);
  audioMenuOpen.value = false;
  if (wasActive) {
    wake();
    focusAudioButton();
    return;
  }
  switchingAudio.value = track.aid;
  try {
    await player.setAudioTrack(track.aid);
  } finally {
    switchingAudio.value = null;
    wake();
    focusAudioButton();
  }
}

const speeds = [0.5, 0.75, 1, 1.25, 1.5, 2];
const speedLabel = computed(() => {
  const s = player.status.speed || 1;
  return `${Number(s.toFixed(2))}×`;
});

function isActiveSpeed(speed: number): boolean {
  return Math.abs((player.status.speed || 1) - speed) < 0.01;
}

function closeSpeedMenu() {
  if (!speedMenuOpen.value) return;
  speedMenuOpen.value = false;
  wake();
  focusSpeedButton();
}

function toggleSpeedMenu() {
  if (speedMenuOpen.value) {
    closeSpeedMenu();
    return;
  }
  if (audioMenuOpen.value) audioMenuOpen.value = false;
  if (subtitleMenuOpen.value) subtitleMenuOpen.value = false;
  if (sleepMenuOpen.value) sleepMenuOpen.value = false;
  speedMenuOpen.value = true;
  controlsVisible.value = true;
  clearHideTimer();
  void nextTick(() => {
    focusTvFirst(['.vp-speed-popover .vp-speed-option.active', '.vp-speed-popover .vp-speed-option']);
  });
}

async function selectSpeed(speed: number) {
  speedMenuOpen.value = false;
  if (!isActiveSpeed(speed)) await player.setSpeed(speed);
  wake();
  focusSpeedButton();
}

const sleepButtonTitle = computed(() =>
  sleep.active ? `Таймер сна: пауза через ${sleep.label}` : 'Таймер сна',
);

function toggleSleepMenu() {
  if (sleepMenuOpen.value) {
    closeSleepMenu();
    return;
  }
  if (audioMenuOpen.value) audioMenuOpen.value = false;
  if (subtitleMenuOpen.value) subtitleMenuOpen.value = false;
  if (speedMenuOpen.value) speedMenuOpen.value = false;
  sleepMenuOpen.value = true;
  controlsVisible.value = true;
  clearHideTimer();
  void nextTick(() => {
    focusTvFirst([
      '.vp-sleep-popover .vp-sleep-option.active',
      '.vp-sleep-popover .vp-sleep-option',
    ]);
  });
}

function selectSleepPreset(minutes: number) {
  sleep.start(minutes);
  sleepMenuOpen.value = false;
  wake();
  focusSleepButton();
}

function cancelSleepTimer() {
  sleep.cancel();
  sleepMenuOpen.value = false;
  wake();
  focusSleepButton();
}

function skipRelative(deltaSeconds: number) {
  const target = Math.max(0, Math.min(durationSeconds.value || Infinity, displaySeconds.value + deltaSeconds));
  seekToSeconds(target);
}

const MARKER_META: Record<TimelineMarkerKind, { label: string; skip: string }> = {
  intro: { label: 'Заставка', skip: 'Пропустить заставку' },
  outro: { label: 'Титры', skip: 'Пропустить титры' },
  recap: { label: 'Повтор', skip: 'Пропустить повтор' },
  preview: { label: 'Превью', skip: 'Пропустить превью' },
  commercial: { label: 'Реклама', skip: 'Пропустить рекламу' },
};

const totalTicks = computed(
  () => player.status.durationTicks || player.current?.durationTicks || 0,
);

const timelineMarkers = computed<TimelineMarker[]>(() => {
  const total = totalTicks.value;
  if (total <= 0) return [];
  return player.timelineMarkers
    .map((marker) => ({
      ...marker,
      startTicks: Math.max(0, Math.min(total, marker.startTicks)),
      endTicks: Math.max(0, Math.min(total, marker.endTicks)),
    }))
    .filter((marker) => marker.endTicks > marker.startTicks)
    .sort((a, b) => a.startTicks - b.startTicks);
});

const activeMarker = computed<TimelineMarker | null>(() => {
  if (loading.value || !player.status.loaded) return null;
  const position = player.status.positionTicks;
  return timelineMarkers.value.find(
    (marker) => position >= marker.startTicks && position < marker.endTicks,
  ) ?? null;
});

function markerTitle(marker: TimelineMarker): string {
  const base = MARKER_META[marker.kind]?.label ?? 'Метка';
  const raw = marker.label?.trim();
  return raw && raw.toLowerCase() !== base.toLowerCase() ? `${base} · ${raw}` : base;
}

function markerStyle(marker: TimelineMarker): Record<string, string> {
  const total = totalTicks.value;
  if (total <= 0) return { display: 'none' };
  const left = Math.max(0, Math.min(100, (marker.startTicks / total) * 100));
  const width = Math.max(0, Math.min(100 - left, ((marker.endTicks - marker.startTicks) / total) * 100));
  return { left: `${left}%`, width: `${width}%` };
}

function skipLabel(kind: TimelineMarkerKind): string {
  return MARKER_META[kind]?.skip ?? 'Пропустить';
}

function skipActiveMarker() {
  const marker = activeMarker.value;
  if (!marker) return;
  seekToSeconds(marker.endTicks / TICKS_PER_SECOND);
}

function isEpisodeItem(item: { itemType?: string | null } | null | undefined): boolean {
  return (item?.itemType ?? '').trim().toLowerCase() === 'episode';
}

const nextQueueItem = computed(() => {
  const index = player.snapshot.index;
  if (index == null) return null;
  if (!isEpisodeItem(player.current)) return null;
  const next = player.queue[index + 1];
  return next && isEpisodeItem(next) ? next : null;
});

const outroStartTicks = computed<number | null>(() => {
  let start: number | null = null;
  for (const marker of timelineMarkers.value) {
    if (marker.kind === 'outro' && (start == null || marker.startTicks > start)) {
      start = marker.startTicks;
    }
  }
  return start;
});

// Once credits start, keep the countdown armed through the whole credits/preview
// tail (even if the outro segment ends earlier or a preview marker follows).
const autoNextActive = computed(() => {
  if (!nextQueueItem.value) return false;
  const start = outroStartTicks.value;
  if (start == null) return false;
  return player.status.positionTicks >= start;
});

const autoNextVisible = computed(() => autoNextActive.value && !autoNextTriggered.value);

const autoNextRingOffset = computed(
  () => AUTO_NEXT_RING_CIRCUMFERENCE * (1 - Math.max(0, Math.min(1, autoNextProgress.value))),
);

function clearAutoNextTimer() {
  if (autoNextTimer != null) {
    window.clearInterval(autoNextTimer);
    autoNextTimer = null;
  }
}

function resetAutoNextCountdown() {
  clearAutoNextTimer();
  autoNextTriggered.value = false;
  autoNextRemainingMs = AUTO_NEXT_SECONDS * 1000;
  autoNextLastTick = 0;
  autoNextCountdown.value = AUTO_NEXT_SECONDS;
  autoNextProgress.value = 1;
}

async function playNextEpisode() {
  const index = player.snapshot.index;
  if (index == null) return;
  if (!player.queue[index + 1]) return;
  await player.playIndex(index + 1);
  // If the switch failed (store already showed the error toast), allow the
  // countdown button to be used again instead of staying hidden.
  if (player.snapshot.index === index && autoNextActive.value) {
    autoNextTriggered.value = false;
    startAutoNextCountdown();
  }
}

function goToNextEpisode() {
  if (!autoNextActive.value || autoNextTriggered.value) return;
  autoNextTriggered.value = true;
  clearAutoNextTimer();
  void playNextEpisode();
}

function tickAutoNext() {
  if (autoNextTriggered.value) return;
  const now = Date.now();
  const elapsed = autoNextLastTick > 0 ? Math.min(now - autoNextLastTick, 1000) : 0;
  autoNextLastTick = now;
  if (
    player.status.paused ||
    audioMenuOpen.value ||
    subtitleMenuOpen.value ||
    speedMenuOpen.value ||
    sleepMenuOpen.value
  ) {
    return;
  }
  autoNextRemainingMs = Math.max(0, autoNextRemainingMs - elapsed);
  autoNextProgress.value = autoNextRemainingMs / (AUTO_NEXT_SECONDS * 1000);
  autoNextCountdown.value = Math.max(0, Math.ceil(autoNextRemainingMs / 1000));
  if (autoNextRemainingMs <= 0) {
    autoNextTriggered.value = true;
    clearAutoNextTimer();
    void playNextEpisode();
  }
}

function startAutoNextCountdown() {
  resetAutoNextCountdown();
  autoNextLastTick = Date.now();
  autoNextTimer = window.setInterval(tickAutoNext, 100);
}

watch(
  autoNextActive,
  (active) => {
    if (active) startAutoNextCountdown();
    else resetAutoNextCountdown();
  },
  { immediate: true },
);

watch(
  () => player.current?.uid,
  () => {
    seeking.value = null;
    clearPendingSeek();
    resetAutoNextCountdown();
    playbackStarted.value = false;
    pausedFrameReady.value = false;
    loadedBaselineTicks.value = null;
    setVideoBlur(1, 0);
    controlsVisible.value = true;
    audioMenuOpen.value = false;
    subtitleMenuOpen.value = false;
    speedMenuOpen.value = false;
    sleepMenuOpen.value = false;
    switchingAudio.value = null;
    switchingSubtitle.value = false;
    scheduleHide();
  },
);

// Only make the WebView page transparent once the video picture is actually
// ready. Before that the overlay keeps an opaque dark background so the
// desktop never flashes through the transparent window.
watch(
  videoLive,
  (live) => {
    document.documentElement.classList.toggle('vesper-video-live', live);
  },
  { immediate: true },
);

watch(
  () => player.status.loaded,
  (loaded) => {
    if (!loaded) {
      playbackStarted.value = false;
      pausedFrameReady.value = false;
      loadedBaselineTicks.value = null;
    } else if (loadedBaselineTicks.value == null) {
      loadedBaselineTicks.value = player.status.positionTicks;
      // A paused-but-loaded item (seamless hand-off preparation) already has
      // its first frame ready: keep the loading curtain hidden when it is
      // later unpaused by the sender's Go, instead of flashing "Запуск…", but
      // keep the pre-start blur until playback actually starts.
      if (player.status.paused) pausedFrameReady.value = true;
    }
  },
);

watch(
  () => player.status.positionTicks,
  (ticks) => {
    if (!player.status.loaded) return;
    if (loadedBaselineTicks.value == null) loadedBaselineTicks.value = ticks;
    if (!playbackStarted.value && ticks > (loadedBaselineTicks.value ?? ticks) + 50_000) {
      playbackStarted.value = true;
    }
  },
);

watch(
  () => player.status.paused,
  (paused) => {
    if (paused && player.status.loaded && !playbackStarted.value) {
      pausedFrameReady.value = true;
    }
  },
);

watch(playbackStarted, (started) => {
  if (started) setVideoBlur(0, BLUR_REVEAL_MS);
  else setVideoBlur(1, 0);
});

const seekSettled = computed(() => {
  const target = pendingSeek.value;
  if (target == null) return false;
  const st = player.status;
  if (st.seeking) return false;
  if (!st.loaded) return false;
  if (!seekAck.value) return false;
  return Math.abs(st.positionTicks / TICKS_PER_SECOND - target) <= 2.5;
});

watch(seekSettled, (settled) => {
  if (settled) clearPendingSeek();
});

// The backend reports `seeking=true` as soon as the seek command is accepted.
// Do not release the local target before that acknowledgement arrives (a small
// seek could otherwise clear the spinner for a frame and immediately re-show it).
watch(
  () => player.status.seeking,
  (value) => {
    if (value) seekAck.value = true;
  },
);

watch(
  () => player.error,
  (err) => {
    if (err) clearPendingSeek();
  },
);

// A primitive key so mpv's frequent position snapshots do not restart the
// auto-hide timer (they would fire a watcher on a freshly allocated array).
const visibilityKey = computed(
  () =>
    `${player.status.paused}|${player.status.loaded}|${player.showQueue}|${audioMenuOpen.value}|${subtitleMenuOpen.value}|${speedMenuOpen.value}|${sleepMenuOpen.value}`,
);

watch(visibilityKey, () => {
  if (shouldStayVisible()) {
    controlsVisible.value = true;
    clearHideTimer();
  } else {
    scheduleHide();
  }
});

function clearHideTimer() {
  if (hideTimer != null) {
    window.clearTimeout(hideTimer);
    hideTimer = null;
  }
}

function clearPendingSeek() {
  if (pendingSeekTimer != null) {
    window.clearTimeout(pendingSeekTimer);
    pendingSeekTimer = null;
  }
  if (seekAckTimer != null) {
    window.clearTimeout(seekAckTimer);
    seekAckTimer = null;
  }
  seekAck.value = false;
  pendingSeek.value = null;
}

function beginPendingSeek(seconds: number) {
  pendingSeek.value = seconds;
  seekAck.value = false;
  if (pendingSeekTimer != null) window.clearTimeout(pendingSeekTimer);
  if (seekAckTimer != null) window.clearTimeout(seekAckTimer);
  // Fallback for backends that do not report `seeking` (external mpv process).
  seekAckTimer = window.setTimeout(() => {
    seekAckTimer = null;
    if (pendingSeek.value === seconds) seekAck.value = true;
  }, 300);
  pendingSeekTimer = window.setTimeout(() => {
    pendingSeekTimer = null;
    pendingSeek.value = null;
  }, 10000);
}

function seekToSeconds(seconds: number) {
  const duration = durationSeconds.value;
  const clamped = Math.max(0, duration > 0 ? Math.min(duration, seconds) : seconds);
  beginPendingSeek(clamped);
  void player.seek(clamped * TICKS_PER_SECOND);
  wake();
}

// Hold-to-seek acceleration for the video surface (ArrowLeft/ArrowRight with
// keyboard, remote or gamepad synthetic repeats): the step starts at 10 s and
// grows while the key is held, so short taps stay precise and long holds fly.
let seekHoldDir: -1 | 0 | 1 = 0;
let seekHoldStartedAt = 0;
let seekHoldLastAt = 0;

function resetSeekHold(): void {
  seekHoldDir = 0;
}

function seekByDirection(dir: -1 | 1): void {
  const now = performance.now();
  if (seekHoldDir !== dir || now - seekHoldLastAt > 450) {
    seekHoldDir = dir;
    seekHoldStartedAt = now;
  }
  seekHoldLastAt = now;
  const held = now - seekHoldStartedAt;
  const step =
    held < 450 ? 10 : held < 900 ? 20 : held < 1500 ? 30 : held < 2300 ? 45 : held < 3500 ? 60 : 90;
  const duration = durationSeconds.value;
  const target = Math.max(
    0,
    duration > 0
      ? Math.min(duration, displaySeconds.value + dir * step)
      : displaySeconds.value + dir * step,
  );
  seekToSeconds(target);
}

function onKeyup(event: KeyboardEvent): void {
  if (event.key === 'ArrowLeft' || event.key === 'ArrowRight') resetSeekHold();
}

function hasPlayerControlFocus(): boolean {
  const active = document.activeElement;
  if (!(active instanceof HTMLElement)) return false;
  const root = rootRef.value;
  return !!root && active !== root && root.contains(active);
}

function shouldStayVisible() {
  return (
    player.status.paused ||
    !player.status.loaded ||
    player.showQueue ||
    audioMenuOpen.value ||
    subtitleMenuOpen.value ||
    speedMenuOpen.value ||
    sleepMenuOpen.value ||
    hasPlayerControlFocus()
  );
}

function scheduleHide() {
  clearHideTimer();
  if (shouldStayVisible()) {
    controlsVisible.value = true;
    return;
  }
  hideTimer = window.setTimeout(() => {
    if (!shouldStayVisible()) controlsVisible.value = false;
  }, 2800);
}

function wake() {
  controlsVisible.value = true;
  scheduleHide();
}

function onSeekInput(event: Event) {
  seeking.value = Number((event.target as HTMLInputElement).value);
  wake();
}

function onSeekCommit(event: Event) {
  const seconds = Number((event.target as HTMLInputElement).value);
  seeking.value = null;
  seekToSeconds(seconds);
}

function onVolumeInput(event: Event) {
  volumeDragging.value = Number((event.target as HTMLInputElement).value);
  wake();
}

function onVolumeCommit(event: Event) {
  const value = Number((event.target as HTMLInputElement).value);
  volumeDragging.value = null;
  void player.setVolume(value);
}

// Mouse movement wakes the controls on desktop, while touch taps must not:
// on a touchscreen the first tap with hidden UI only reveals the controls and
// keeps playback running, and the next tap toggles pause/play.
let lastTouchAt = 0;
let suppressSurfaceClickUntil = 0;
let pinchActive = false;
let pinchApplied = false;
let pinchStartDistance = 0;
let safariGestureApplied = false;

function showZoomHint(mode: VideoScalingMode) {
  zoomHint.value = mode === 'fill' ? 'Заполнить экран' : 'Оригинальный размер';
  if (zoomHintTimer != null) window.clearTimeout(zoomHintTimer);
  zoomHintTimer = window.setTimeout(() => {
    zoomHint.value = null;
    zoomHintTimer = null;
  }, 1100);
}

function applyZoomMode(mode: VideoScalingMode) {
  if (player.videoScaling !== mode) {
    void player.setVideoScaling(mode);
  }
  showZoomHint(mode);
}

function touchDistance(touches: TouchList): number {
  if (touches.length < 2) return 0;
  const dx = touches[0].clientX - touches[1].clientX;
  const dy = touches[0].clientY - touches[1].clientY;
  return Math.hypot(dx, dy);
}

function onSurfaceTouchStart(event: TouchEvent) {
  lastTouchAt = Date.now();
  if (event.touches.length < 2 || event.target !== rootRef.value) return;
  pinchActive = true;
  pinchApplied = false;
  pinchStartDistance = touchDistance(event.touches);
  suppressSurfaceClickUntil = Date.now() + 500;
  event.preventDefault();
  event.stopPropagation();
}

function onSurfaceTouchMove(event: TouchEvent) {
  if (!pinchActive || event.touches.length < 2) return;
  event.preventDefault();
  event.stopPropagation();
  if (pinchApplied || pinchStartDistance <= 0) return;
  const ratio = touchDistance(event.touches) / pinchStartDistance;
  if (ratio >= 1.22) {
    pinchApplied = true;
    suppressSurfaceClickUntil = Date.now() + 500;
    applyZoomMode('fill');
  } else if (ratio <= 0.82) {
    pinchApplied = true;
    suppressSurfaceClickUntil = Date.now() + 500;
    applyZoomMode('fit');
  }
}

function onSurfaceTouchEnd(event: TouchEvent) {
  if (event.touches.length < 2) {
    pinchActive = false;
    pinchApplied = false;
  }
}

function onSurfaceWheel(event: WheelEvent) {
  // Desktop / trackpad pinch gesture (Ctrl+wheel): spread -> fill, pinch -> fit.
  if (!event.ctrlKey || event.target !== rootRef.value) return;
  event.preventDefault();
  if (event.deltaY <= -12) {
    applyZoomMode('fill');
  } else if (event.deltaY >= 12) {
    applyZoomMode('fit');
  }
}

function onSurfaceGestureStart() {
  safariGestureApplied = false;
}

function onSurfaceGestureChange(event: Event) {
  // Safari/WKWebView trackpad pinch events.
  const scale = (event as Event & { scale?: number }).scale;
  if (!scale || safariGestureApplied) return;
  if (scale >= 1.15) {
    safariGestureApplied = true;
    applyZoomMode('fill');
  } else if (scale <= 0.87) {
    safariGestureApplied = true;
    applyZoomMode('fit');
  }
}

function onSurfacePointerDown(event: PointerEvent) {
  if (event.pointerType !== 'mouse') lastTouchAt = Date.now();
}

function onSurfacePointerMove(event: PointerEvent) {
  if (event.pointerType !== 'mouse') return;
  wake();
}

function onSurfaceClick(event: MouseEvent) {
  if (event.target !== rootRef.value) return;
  if (Date.now() < suppressSurfaceClickUntil) return;
  if (!controlsVisible.value) {
    wake();
    return;
  }
  void player.toggle();
  wake();
}

function onSurfaceDoubleClick(event: MouseEvent) {
  if (event.target !== rootRef.value) return;
  if (Date.now() - lastTouchAt < 700) return;
  void toggleFullscreen();
}

async function syncFullscreen() {
  try {
    isFullscreen.value = await getCurrentWindow().isFullscreen();
  } catch {
    /* ignore outside Tauri */
  }
}

async function toggleFullscreen() {
  const next = !isFullscreen.value;
  isFullscreen.value = next;
  await player.setFullscreen(next);
  void syncFullscreen();
  scheduleScalingRefresh();
}

async function exitFullscreen() {
  isFullscreen.value = false;
  await player.setFullscreen(false);
}

async function onBack() {
  // Back/Escape stops playback completely: releases the decoder/audio and
  // sends Playback Stopped, leaving no background sound or hidden player.
  if (
    audioMenuOpen.value ||
    subtitleMenuOpen.value ||
    speedMenuOpen.value ||
    sleepMenuOpen.value
  ) {
    onMenuScrimClick();
    return;
  }
  const wasFullscreen = isFullscreen.value;
  await player.stop();
  player.closeCinema();
  if (wasFullscreen) await exitFullscreen();
}

const PLAYER_CONTROL_SELECTOR =
  'button, a, input, select, textarea, [role="button"], [role="option"], .vp-audio-popover, .vp-subtitle-popover, .vp-speed-popover, .vp-sleep-popover';

function onKeydown(event: KeyboardEvent) {
  // A higher overlay (e.g. the hand-off wheel) already consumed this key.
  if (event.defaultPrevented) return;
  if (event.metaKey || event.ctrlKey || event.altKey) return;
  const target = event.target instanceof HTMLElement ? event.target : null;
  const inField = !!target && /^(INPUT|TEXTAREA|SELECT)$/.test(target.tagName);
  if (inField && event.key !== 'Escape') return;
  if (
    (audioMenuOpen.value || subtitleMenuOpen.value || speedMenuOpen.value || sleepMenuOpen.value) &&
    event.key === 'Escape'
  ) {
    event.preventDefault();
    onMenuScrimClick();
    return;
  }
  const onControl = !!target && !!target.closest(PLAYER_CONTROL_SELECTOR);
  if (onControl && (event.key === ' ' || event.key === 'Enter')) {
    return;
  }
  if (event.key === 'Enter') {
    // TV-remote OK / gamepad A on the player itself toggles playback; focused
    // buttons and menus keep their native activation.
    if (onControl) return;
    event.preventDefault();
    void player.toggle();
    wake();
    return;
  }
  if (isTvUi() && !onControl) {
    // TV remote on the video surface: Up/Down enter the controls, Left/Right
    // seek, OK (Enter) toggles playback. Once a control is focused the arrow
    // keys are handled by the spatial navigation module.
    switch (event.key) {
      case 'ArrowUp':
        event.preventDefault();
        wake();
        focusTvFirst(['.vp-pill-close', '.vp-top button']);
        return;
      case 'ArrowDown':
        event.preventDefault();
        wake();
        focusTvFirst(['.vp-bottom .vp-play', '.vp-bottom button', '.vp-pill-close']);
        return;
      case 'ArrowLeft':
        event.preventDefault();
        seekByDirection(-1);
        return;
      case 'ArrowRight':
        event.preventDefault();
        seekByDirection(1);
        return;
    }
  }
  if (
    isTvUi() &&
    onControl &&
    (event.key === 'ArrowUp' ||
      event.key === 'ArrowDown' ||
      event.key === 'ArrowLeft' ||
      event.key === 'ArrowRight')
  ) {
    // TV remote: spatial navigation between controls (see tvNav.ts).
    return;
  }
  switch (event.key) {
    case ' ':
    case 'k':
    case 'K':
      event.preventDefault();
      void player.toggle();
      wake();
      break;
    case 'ArrowLeft':
      event.preventDefault();
      seekByDirection(-1);
      break;
    case 'ArrowRight':
      event.preventDefault();
      seekByDirection(1);
      break;
    case 'ArrowUp':
      event.preventDefault();
      void player.setVolume(Math.min(100, player.status.volume + 5));
      wake();
      break;
    case 'ArrowDown':
      event.preventDefault();
      void player.setVolume(Math.max(0, player.status.volume - 5));
      wake();
      break;
    case 'f':
    case 'F':
      event.preventDefault();
      void toggleFullscreen();
      break;
    case 'z':
    case 'Z':
      event.preventDefault();
      applyZoomMode(player.videoScaling === 'fill' ? 'fit' : 'fill');
      break;
    case 'm':
    case 'M':
      event.preventDefault();
      void player.setMuted(!player.status.muted);
      break;
    case 'Escape':
      event.preventDefault();
      void onBack();
      break;
  }
}

function onPlaybackFocusIn(event: FocusEvent) {
  const target = event.target;
  if (!(target instanceof HTMLElement)) return;
  const root = rootRef.value;
  if (!root || !root.contains(target)) return;
  if (target !== root) {
    controlsVisible.value = true;
    clearHideTimer();
  } else if (!shouldStayVisible()) {
    scheduleHide();
  }
}

onMounted(async () => {
  document.documentElement.classList.add('vesper-cinema');
  void api.playerSetVideoSurfaceVisible(true).catch(() => {});
  void api.androidSetImmersive(true).catch(() => {});
  setVideoBlur(playbackStarted.value ? 0 : 1, 0);
  window.addEventListener('keydown', onKeydown);
  window.addEventListener('keyup', onKeyup);
  window.addEventListener('focusin', onPlaybackFocusIn, true);
  window.addEventListener('resize', scheduleScalingRefresh);
  await syncFullscreen();
  void player.refreshScaling();
  try {
    unlistenResize = await getCurrentWindow().onResized(() => {
      void syncFullscreen();
      scheduleScalingRefresh();
    });
  } catch {
    /* ignore outside Tauri */
  }
  wake();
  rootRef.value?.focus({ preventScroll: true });
});

onBeforeUnmount(() => {
  clearHideTimer();
  clearPendingSeek();
  if (scalingTimer != null) {
    window.clearTimeout(scalingTimer);
    scalingTimer = null;
  }
  if (zoomHintTimer != null) {
    window.clearTimeout(zoomHintTimer);
    zoomHintTimer = null;
  }
  clearAutoNextTimer();
  document.documentElement.classList.remove('vesper-video-live');
  document.documentElement.classList.remove('vesper-cinema');
  setVideoBlur(0, 0);
  void api.playerSetVideoSurfaceVisible(false).catch(() => {});
  void api.androidSetImmersive(false).catch(() => {});
  window.removeEventListener('keydown', onKeydown);
  window.removeEventListener('keyup', onKeyup);
  window.removeEventListener('focusin', onPlaybackFocusIn, true);
  window.removeEventListener('resize', scheduleScalingRefresh);
  unlistenResize?.();
  unlistenResize = null;
  if (isFullscreen.value) {
    isFullscreen.value = false;
    void player.setFullscreen(false);
  }
  // Returning from the player on TV: put focus back on the page primary action.
  window.setTimeout(focusInitialSpatial, 80);
  window.setTimeout(focusInitialSpatial, 460);
});
</script>

<template>
  <Teleport to="body">
    <div
      ref="rootRef"
      class="vp"
      :class="{
        'controls-hidden': !controlsVisible,
        'is-fullscreen': isFullscreen,
        'audio-open': audioMenuOpen,
        'menu-open': audioMenuOpen || subtitleMenuOpen || speedMenuOpen || sleepMenuOpen,
      }"
      tabindex="-1"
      role="region"
      aria-label="Плеер"
      @pointerdown="onSurfacePointerDown"
      @pointermove="onSurfacePointerMove"
      @touchstart="onSurfaceTouchStart"
      @touchmove="onSurfaceTouchMove"
      @touchend="onSurfaceTouchEnd"
      @touchcancel="onSurfaceTouchEnd"
      @wheel="onSurfaceWheel"
      @gesturestart.prevent="onSurfaceGestureStart"
      @gesturechange.prevent="onSurfaceGestureChange"
      @click="onSurfaceClick"
      @dblclick="onSurfaceDoubleClick"
    >
      <Transition name="vp-blur">
        <div v-if="!playbackStarted" class="vp-blur" aria-hidden="true">
          <img
            v-if="artUrl"
            class="vp-blur-img"
            :src="artUrl"
            alt=""
            decoding="async"
          />
          <div class="vp-blur-tint"></div>
        </div>
      </Transition>

      <Transition name="curtain">
        <div v-if="loading" class="vp-curtain">
          <div class="vp-curtain-spinner" aria-hidden="true">
            <div class="spinner big"></div>
          </div>
          <div class="vp-curtain-title">{{ title }}</div>
          <div class="vp-curtain-sub">
            {{ player.error || (spinning ? 'Буферизация…' : player.status.loaded ? 'Запуск воспроизведения…' : 'Загрузка…') }}
          </div>
        </div>
      </Transition>

      <Transition name="zoom-hint">
        <div v-if="zoomHint" class="vp-zoom-hint" role="status">{{ zoomHint }}</div>
      </Transition>

      <Transition name="sleep-count">
        <div
          v-if="sleep.active && sleep.countdown == null"
          class="vp-sleep-hud"
          role="status"
          :aria-label="`Таймер сна: пауза через ${sleep.label}`"
        >
          <span class="vp-sleep-hud-time">{{ sleep.label }}</span>
        </div>
      </Transition>

      <Transition name="sleep-count">
        <div
          v-if="sleep.countdown != null"
          class="vp-sleep-countdown"
          role="status"
          aria-live="assertive"
          :aria-label="`Таймер сна: пауза через ${sleep.countdown} с`"
        >
          <b :key="sleep.countdown" class="vp-sleep-count-num">{{ sleep.countdown }}</b>
        </div>
      </Transition>

      <Transition name="audio-menu">
        <div
          v-if="audioMenuOpen || subtitleMenuOpen || speedMenuOpen || sleepMenuOpen"
          class="vp-audio-scrim"
          aria-hidden="true"
          @click.stop="onMenuScrimClick"
        />
      </Transition>

      <div class="vp-chrome vp-top" data-tauri-drag-region @click.stop @dblclick.stop>
        <div
          class="vp-pill"
          data-tauri-drag-region
          :title="subtitle ? `${title} · ${subtitle}` : title"
        >
          <button
            class="vp-pill-close"
            type="button"
            title="Назад"
            aria-label="Назад"
            @click="onBack"
          >
            <Icon name="left" :size="20" />
          </button>
          <span class="vp-pill-title">{{ title }}</span>
        </div>
      </div>

      <div class="vp-drag-strip" data-tauri-drag-region aria-hidden="true" />

      <template v-if="!loading">
        <div class="vp-center" @click.stop @dblclick.stop>
          <div v-if="spinning" class="spinner big"></div>
          <button
            v-else-if="player.status.paused"
            class="vp-bigplay"
            type="button"
            title="Играть"
            aria-label="Играть"
            @click="player.play()"
          >
            <Icon name="play" :size="34" />
          </button>
        </div>

        <div class="vp-chrome vp-bottom" @click.stop @dblclick.stop>
          <div v-if="player.error" class="vp-error">{{ player.error }}</div>
          <div class="vp-timeline">
            <div class="vp-times">
              <span>{{ formatTicks(displaySeconds * TICKS_PER_SECOND) }}</span>
              <span>{{ formatTicks(durationSeconds * TICKS_PER_SECOND) }}</span>
            </div>
            <div class="vp-seek-wrap">
              <div class="vp-seek-layer" aria-hidden="true">
                <span class="vp-seek-track">
                  <i class="vp-seek-fill" :style="{ width: `${progressPercent}%` }" />
                </span>
                <span
                  v-for="(marker, index) in timelineMarkers"
                  :key="`${marker.kind}-${marker.startTicks}-${index}`"
                  class="vp-seek-marker"
                  :class="marker.kind"
                  :style="markerStyle(marker)"
                  :title="markerTitle(marker)"
                />
              </div>
              <input
                class="vp-range vp-seek"
                :class="{ pending: seekingNow }"
                type="range"
                data-seek-accelerate
                min="0"
                :max="Math.max(1, Math.round(durationSeconds))"
                step="1"
                :value="displaySeconds"
                :style="{ '--p': progressPercent + '%' }"
                aria-label="Позиция воспроизведения"
                @input="onSeekInput"
                @change="onSeekCommit"
              />
            </div>
          </div>

          <div class="vp-controls">
            <div class="vp-group vp-left">
              <button
                class="vp-btn vp-play"
                type="button"
                :title="player.isPlaying ? 'Пауза' : 'Играть'"
                :aria-label="player.isPlaying ? 'Пауза' : 'Играть'"
                @click="player.toggle()"
              >
                <Icon :name="player.isPlaying ? 'pause' : 'play'" :size="24" />
              </button>
              <button
                class="vp-btn vp-jump"
                type="button"
                title="Назад на 10 секунд"
                aria-label="Назад на 10 секунд"
                @click="skipRelative(-10)"
              >
                <svg class="vp-jump-icon" viewBox="0 0 24 24" width="24" height="24" aria-hidden="true">
                  <path
                    d="M3 12a9 9 0 1 0 9-9 9.75 9.75 0 0 0-6.74 2.74L3 8"
                    fill="none"
                    stroke="currentColor"
                    stroke-width="1.7"
                    stroke-linecap="round"
                    stroke-linejoin="round"
                  />
                  <path
                    d="M3 3v5h5"
                    fill="none"
                    stroke="currentColor"
                    stroke-width="1.7"
                    stroke-linecap="round"
                    stroke-linejoin="round"
                  />
                  <text x="12" y="15" text-anchor="middle" font-size="7.2" font-weight="700" fill="currentColor" stroke="none">10</text>
                </svg>
              </button>
              <button
                class="vp-btn vp-jump"
                type="button"
                title="Вперёд на 10 секунд"
                aria-label="Вперёд на 10 секунд"
                @click="skipRelative(10)"
              >
                <svg class="vp-jump-icon" viewBox="0 0 24 24" width="24" height="24" aria-hidden="true">
                  <path
                    d="M21 12a9 9 0 1 1-9-9 9.75 9.75 0 0 1 6.74 2.74L21 8"
                    fill="none"
                    stroke="currentColor"
                    stroke-width="1.7"
                    stroke-linecap="round"
                    stroke-linejoin="round"
                  />
                  <path
                    d="M21 3v5h-5"
                    fill="none"
                    stroke="currentColor"
                    stroke-width="1.7"
                    stroke-linecap="round"
                    stroke-linejoin="round"
                  />
                  <text x="12" y="15" text-anchor="middle" font-size="7.2" font-weight="700" fill="currentColor" stroke="none">10</text>
                </svg>
              </button>
              <div class="vp-volume-wrap">
                <button
                  class="vp-btn"
                  type="button"
                  :title="player.status.muted ? 'Включить звук' : 'Выключить звук'"
                  :aria-label="player.status.muted ? 'Включить звук' : 'Выключить звук'"
                  @click="player.setMuted(!player.status.muted)"
                >
                  <Icon :name="player.status.muted ? 'mute' : 'volume'" :size="21" />
                </button>
                <input
                  class="vp-range vp-volume"
                  type="range"
                  :data-focus-skip="tvUi ? '' : undefined"
                  min="0"
                  max="100"
                  step="1"
                  :value="volumeValue"
                  :style="{ '--p': volumeValue + '%' }"
                  aria-label="Громкость"
                  @input="onVolumeInput"
                  @change="onVolumeCommit"
                />
              </div>
            </div>

            <div class="vp-group vp-right">
              <button
                v-if="hasAudioChoices"
                class="vp-btn vp-audio"
                :class="{ active: audioMenuOpen }"
                type="button"
                :title="audioButtonTitle"
                :aria-label="audioButtonTitle"
                aria-haspopup="dialog"
                :aria-expanded="audioMenuOpen"
                :disabled="switchingAudio != null"
                @click.stop="toggleAudioMenu"
              >
                <Icon name="mic" :size="17" />
                <span class="vp-audio-label">{{ audioButtonLabel }}</span>
              </button>
              <button
                v-if="hasSubtitleChoices"
                class="vp-btn vp-subtitle"
                :class="{ active: subtitleMenuOpen || !!activeSubtitle }"
                type="button"
                :title="subtitleButtonTitle"
                :aria-label="subtitleButtonTitle"
                aria-haspopup="dialog"
                :aria-expanded="subtitleMenuOpen"
                :disabled="switchingSubtitle"
                @click.stop="toggleSubtitleMenu"
              >
                <Icon name="subtitles" :size="19" />
                <span v-if="activeSubtitle" class="vp-audio-label">{{ subtitleTrackTitle(activeSubtitle) }}</span>
              </button>
              <button
                class="vp-btn vp-leveling-btn"
                :class="{ active: player.audioLeveling !== 'off' }"
                type="button"
                :title="audioLevelingTitle"
                :aria-label="audioLevelingTitle"
                :aria-pressed="player.audioLeveling !== 'off'"
                @click.stop="cycleAudioLeveling"
              >
                <Icon name="volume" :size="20" />
                <span v-if="audioLevelingShortLabel" class="vp-audio-label">{{ audioLevelingShortLabel }}</span>
              </button>
              <button
                class="vp-btn vp-text-btn vp-scaling-btn"
                type="button"
                :title="scalingTitle"
                :aria-label="`Масштаб видео: ${scalingLabel}`"
                @click="cycleScaling"
              >
                {{ scalingLabel }}
              </button>
              <button
                class="vp-btn vp-text-btn vp-speed-btn"
                :class="{ active: speedMenuOpen }"
                type="button"
                :title="`Скорость: ${speedLabel}`"
                aria-label="Скорость воспроизведения"
                aria-haspopup="dialog"
                :aria-expanded="speedMenuOpen"
                @click.stop="toggleSpeedMenu"
              >
                <span>{{ speedLabel }}</span>
                <Icon name="chevron-down" :size="14" />
              </button>
              <button
                class="vp-btn vp-sleep"
                :class="{ active: sleep.active || sleepMenuOpen, 'is-active': sleep.active }"
                type="button"
                :title="sleepButtonTitle"
                :aria-label="sleepButtonTitle"
                aria-haspopup="dialog"
                :aria-expanded="sleepMenuOpen"
                @click.stop="toggleSleepMenu"
              >
                <Icon name="clock" :size="20" />
                <span v-if="sleep.active" class="vp-sleep-label">{{ sleep.label }}</span>
              </button>
              <button
                class="vp-btn"
                :class="{ active: handoff.busy }"
                type="button"
                title="Передать на другое устройство (удерживайте T)"
                aria-label="Передать на другое устройство"
                @click.stop="handoff.openWheel({ mode: 'click' })"
              >
                <Icon name="cast" :size="20" />
              </button>
              <button
                class="vp-btn"
                :class="{ active: player.showQueue }"
                type="button"
                title="Очередь"
                aria-label="Очередь"
                @click="player.showQueue = !player.showQueue"
              >
                <Icon name="queue" :size="20" />
                <span v-if="player.queue.length" class="vp-count">{{ player.queue.length }}</span>
              </button>
              <button
                class="vp-btn"
                type="button"
                :title="isFullscreen ? 'Выйти из полноэкранного режима' : 'Полный экран'"
                :aria-label="isFullscreen ? 'Выйти из полноэкранного режима' : 'Полный экран'"
                @click="toggleFullscreen"
              >
                <Icon :name="isFullscreen ? 'fullscreen-exit' : 'fullscreen'" :size="20" />
              </button>
            </div>
          </div>

          <Transition name="audio-menu">
            <div
              v-if="audioMenuOpen"
              class="vp-audio-popover"
              role="dialog"
              aria-label="Выбор озвучки"
              @click.stop
              @dblclick.stop
            >
              <div class="vp-audio-head">
                <span class="vp-audio-heading">Озвучка</span>
                <span class="vp-audio-count">{{ audioTracks.length }}</span>
              </div>
              <div class="vp-audio-list" role="listbox" aria-label="Аудиодорожки">
                <button
                  v-for="track in audioTracks"
                  :key="track.aid"
                  class="vp-audio-track"
                  :class="{ active: isActiveAudio(track) }"
                  type="button"
                  role="option"
                  :aria-selected="isActiveAudio(track)"
                  :disabled="switchingAudio != null"
                  @click.stop="selectAudioTrack(track)"
                >
                  <span class="track-radio" aria-hidden="true">
                    <Icon v-if="isActiveAudio(track)" name="check" :size="12" />
                  </span>
                  <span class="track-copy">
                    <span class="track-title">{{ audioTrackTitle(track) }}</span>
                    <span v-if="audioTrackMeta(track)" class="track-meta">{{ audioTrackMeta(track) }}</span>
                  </span>
                </button>
              </div>
            </div>
          </Transition>

          <Transition name="audio-menu">
            <div
              v-if="subtitleMenuOpen"
              class="vp-audio-popover vp-subtitle-popover"
              role="dialog"
              aria-label="Выбор субтитров"
              @click.stop
              @dblclick.stop
            >
              <div class="vp-audio-head">
                <span class="vp-audio-heading">Субтитры</span>
                <span class="vp-audio-count">{{ subtitleTracks.length }}</span>
              </div>
              <div class="vp-audio-list" role="listbox" aria-label="Дорожки субтитров">
                <button
                  class="vp-audio-track"
                  :class="{ active: !activeSubtitle }"
                  type="button"
                  role="option"
                  :aria-selected="!activeSubtitle"
                  :disabled="switchingSubtitle"
                  @click.stop="selectSubtitle(null)"
                >
                  <span class="track-radio" aria-hidden="true">
                    <Icon v-if="!activeSubtitle" name="check" :size="12" />
                  </span>
                  <span class="track-copy">
                    <span class="track-title">Выключены</span>
                  </span>
                </button>
                <button
                  v-for="track in subtitleTracks"
                  :key="track.streamIndex"
                  class="vp-audio-track"
                  :class="{ active: activeSubtitle?.streamIndex === track.streamIndex }"
                  type="button"
                  role="option"
                  :aria-selected="activeSubtitle?.streamIndex === track.streamIndex"
                  :disabled="switchingSubtitle"
                  @click.stop="selectSubtitle(track)"
                >
                  <span class="track-radio" aria-hidden="true">
                    <Icon v-if="activeSubtitle?.streamIndex === track.streamIndex" name="check" :size="12" />
                  </span>
                  <span class="track-copy">
                    <span class="track-title">{{ subtitleTrackTitle(track) }}</span>
                    <span v-if="subtitleTrackMeta(track)" class="track-meta">{{ subtitleTrackMeta(track) }}</span>
                  </span>
                </button>
              </div>
            </div>
          </Transition>

          <Transition name="audio-menu">
            <div
              v-if="speedMenuOpen"
              class="vp-speed-popover"
              role="dialog"
              aria-label="Скорость воспроизведения"
              @click.stop
              @dblclick.stop
            >
              <div class="vp-audio-head">
                <span class="vp-audio-heading">Скорость</span>
              </div>
              <div class="vp-speed-list" role="listbox" aria-label="Варианты скорости">
                <button
                  v-for="speed in speeds"
                  :key="speed"
                  class="vp-speed-option"
                  :class="{ active: isActiveSpeed(speed) }"
                  type="button"
                  role="option"
                  :aria-selected="isActiveSpeed(speed)"
                  @click.stop="selectSpeed(speed)"
                >
                  <span>{{ Number(speed.toFixed(2)) }}×</span>
                  <Icon v-if="isActiveSpeed(speed)" name="check" :size="14" />
                </button>
              </div>
            </div>
          </Transition>

          <Transition name="audio-menu">
            <div
              v-if="sleepMenuOpen"
              class="vp-sleep-popover"
              role="dialog"
              aria-label="Таймер сна"
              @click.stop
              @dblclick.stop
            >
              <div class="vp-audio-head vp-sleep-head">
                <span class="vp-audio-heading">Таймер сна</span>
                <span v-if="sleep.active" class="vp-sleep-remaining">{{ sleep.label }}</span>
              </div>
              <div class="vp-sleep-list" role="listbox" aria-label="Пауза через">
                <button
                  v-for="preset in SLEEP_TIMER_PRESETS"
                  :key="preset.minutes"
                  class="vp-sleep-option"
                  :class="{
                    active: sleep.active && sleep.presetMinutes === preset.minutes,
                  }"
                  type="button"
                  role="option"
                  :aria-selected="sleep.active && sleep.presetMinutes === preset.minutes"
                  @click.stop="selectSleepPreset(preset.minutes)"
                >
                  <span>{{ preset.label }}</span>
                  <Icon
                    v-if="sleep.active && sleep.presetMinutes === preset.minutes"
                    name="check"
                    :size="14"
                  />
                </button>
                <button
                  v-if="sleep.active"
                  class="vp-sleep-option vp-sleep-cancel"
                  type="button"
                  @click.stop="cancelSleepTimer"
                >
                  <span>Отменить таймер</span>
                  <Icon name="close" :size="14" />
                </button>
              </div>
            </div>
          </Transition>
        </div>

        <Transition name="skip-fade">
          <button
            v-if="autoNextVisible && !audioMenuOpen && !subtitleMenuOpen && !speedMenuOpen && !sleepMenuOpen"
            class="vp-skip vp-auto-next"
            type="button"
            :title="`Следующая серия: ${nextQueueItem?.title ?? ''} — через ${autoNextCountdown} с`"
            :aria-label="`Следующая серия через ${autoNextCountdown} секунд`"
            @click.stop="goToNextEpisode"
          >
            <span class="vp-next-count" aria-hidden="true">
              <svg viewBox="0 0 36 36">
                <circle class="vp-next-ring-bg" cx="18" cy="18" :r="AUTO_NEXT_RING_RADIUS" />
                <circle
                  class="vp-next-ring-fill"
                  cx="18"
                  cy="18"
                  :r="AUTO_NEXT_RING_RADIUS"
                  :stroke-dasharray="AUTO_NEXT_RING_CIRCUMFERENCE"
                  :stroke-dashoffset="autoNextRingOffset"
                />
              </svg>
              <b>{{ autoNextCountdown }}</b>
            </span>
            <span class="vp-next-copy">
              <span class="vp-next-title">Следующая серия</span>
              <span class="vp-next-sub">через {{ autoNextCountdown }} с</span>
            </span>
            <Icon name="next" :size="18" />
          </button>
          <button
            v-else-if="activeMarker && !audioMenuOpen && !subtitleMenuOpen && !speedMenuOpen && !sleepMenuOpen"
            class="vp-skip"
            type="button"
            :title="markerTitle(activeMarker)"
            :aria-label="skipLabel(activeMarker.kind)"
            @click.stop="skipActiveMarker"
          >
            <Icon name="skip" :size="18" />
            <span>{{ skipLabel(activeMarker.kind) }}</span>
          </button>
        </Transition>
      </template>
    </div>
  </Teleport>
</template>

<style scoped lang="scss">
.vp {
  position: fixed;
  inset: 0;
  z-index: 120;
  overflow: hidden;
  outline: none;
  color: #fff;
  background: transparent;
  user-select: none;
  -webkit-user-select: none;
}
.vp::after {
  content: '';
  position: absolute;
  inset: 0;
  z-index: 1;
  pointer-events: none;
  background: radial-gradient(ellipse at center, transparent 56%, rgba(0, 0, 0, 0.34) 100%);
  opacity: 0.85;
  transition: opacity 0.45s ease;
}
.vp.controls-hidden::after {
  opacity: 0.55;
}
.vp.controls-hidden {
  cursor: none;
}
.vp-blur {
  position: absolute;
  top: 0;
  right: 0;
  bottom: 0;
  left: 0;
  z-index: 1;
  overflow: hidden;
  background: #05070c;
  pointer-events: none;
  transform-origin: center;
}
.vp-blur-img {
  position: absolute;
  top: -6%;
  left: -6%;
  width: 112%;
  height: 112%;
  max-width: none;
  object-fit: cover;
  filter: blur(26px) saturate(1.12) brightness(0.58);
  transform: scale(1.08) translate3d(0, 0, 0);
  animation: vp-blur-drift 14s ease-in-out infinite alternate;
  will-change: transform;
}
.vp-blur-tint {
  position: absolute;
  top: 0;
  right: 0;
  bottom: 0;
  left: 0;
  background: rgba(4, 6, 11, 0.3);
}
@keyframes vp-blur-drift {
  0% {
    transform: scale(1.08) translate3d(0, 0, 0);
  }
  100% {
    transform: scale(1.16) translate3d(-1.2%, 1.2%, 0);
  }
}
.vp-blur-enter-active {
  transition: opacity 0.35s ease;
}
.vp-blur-leave-active {
  transition:
    opacity 0.72s cubic-bezier(0.22, 0.61, 0.36, 1),
    transform 0.85s cubic-bezier(0.22, 0.61, 0.36, 1);
  pointer-events: none;
}
.vp-blur-enter-from,
.vp-blur-leave-to {
  opacity: 0;
}
.vp-blur-leave-to {
  transform: scale(1.045);
}
.vp-curtain {
  position: absolute;
  top: 0;
  right: 0;
  bottom: 0;
  left: 0;
  z-index: 2;
  display: flex;
  flex-direction: column;
  align-items: center;
  justify-content: center;
  gap: 10px;
  padding: 24px;
  background: transparent;
  text-align: center;
  pointer-events: none;
  isolation: isolate;
}
.vp-curtain-spinner {
  position: relative;
  width: 74px;
  height: 74px;
  display: grid;
  place-items: center;
  margin-bottom: 4px;
}
.vp-curtain-spinner::before,
.vp-curtain-spinner::after {
  content: '';
  position: absolute;
  top: 0;
  left: 0;
  right: 0;
  bottom: 0;
  border-radius: 50%;
  border: 1.5px solid rgba(245, 197, 24, 0.42);
  animation: curtain-ring 2.4s ease-out infinite;
  pointer-events: none;
}
.vp-curtain-spinner::after {
  animation-delay: 1.2s;
}
@keyframes curtain-ring {
  0% {
    transform: scale(0.62);
    opacity: 0.75;
  }
  100% {
    transform: scale(1.18);
    opacity: 0;
  }
}
.vp-curtain-title {
  margin-top: 4px;
  font-size: 19px;
  font-weight: 700;
  letter-spacing: -0.01em;
  max-width: 80%;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  animation: curtain-rise 0.55s var(--ease-out) backwards 0.04s;
}
.vp-curtain-sub {
  font-size: 13px;
  color: rgba(255, 255, 255, 0.78);
  max-width: 76%;
  overflow-wrap: anywhere;
  animation: curtain-rise 0.55s var(--ease-out) backwards 0.12s;
}
@keyframes curtain-rise {
  from {
    opacity: 0;
    transform: translateY(8px);
  }
  to {
    opacity: 1;
    transform: none;
  }
}
.spinner.big {
  width: 46px;
  height: 46px;
  border-width: 3px;
  border-color: rgba(255, 255, 255, 0.14);
  border-top-color: var(--accent-strong);
  animation: spin 0.85s linear infinite;
}
.curtain-enter-active {
  transition: opacity 0.3s ease;
}
.curtain-leave-active {
  transition:
    opacity 0.32s ease,
    transform 0.4s var(--ease-out);
  pointer-events: none;
}
.curtain-leave-to {
  opacity: 0;
  transform: translateY(-8px) scale(0.98);
}
@media (prefers-reduced-motion: reduce) {
  .vp-blur-img {
    animation: none;
  }
  .vp-curtain-spinner::before,
  .vp-curtain-spinner::after {
    animation: none;
    opacity: 0.25;
  }
}
.vp-zoom-hint {
  position: absolute;
  top: 50%;
  left: 50%;
  z-index: 5;
  transform: translate(-50%, -50%);
  padding: 8px 14px;
  border-radius: 999px;
  border: 1px solid rgba(255, 255, 255, 0.14);
  background: rgba(8, 10, 15, 0.86);
  color: #fff;
  font-size: 12.5px;
  font-weight: 600;
  line-height: 1.2;
  white-space: nowrap;
  pointer-events: none;
  user-select: none;
}
.zoom-hint-enter-active,
.zoom-hint-leave-active {
  transition:
    opacity 0.22s ease,
    transform 0.24s var(--ease-out);
}
.zoom-hint-enter-from,
.zoom-hint-leave-to {
  opacity: 0;
  transform: translate(-50%, -50%) scale(0.94);
}
.vp-chrome {
  position: absolute;
  left: 0;
  right: 0;
  z-index: 3;
  transition:
    opacity 0.35s ease,
    transform 0.4s var(--ease-out);
}
.controls-hidden .vp-chrome {
  opacity: 0;
  pointer-events: none;
}
.vp-top {
  top: 0;
  display: flex;
  align-items: center;
  gap: 14px;
  padding: 16px 22px 54px;
  background: linear-gradient(
    to bottom,
    rgba(4, 5, 10, 0.82),
    rgba(4, 5, 10, 0.42) 55%,
    transparent
  );
}
.controls-hidden .vp-top {
  transform: translateY(-8px);
}
.vp-titles {
  flex: 1;
  min-width: 0;
}
.vp-title {
  font-size: 17px;
  font-weight: 650;
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
  text-shadow: 0 1px 8px rgba(0, 0, 0, 0.6);
}
.vp-subtitle {
  font-size: 12.5px;
  color: rgba(255, 255, 255, 0.68);
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}
.vp-top-actions {
  display: flex;
  align-items: center;
  gap: 6px;
}
.vp-btn {
  position: relative;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  width: 42px;
  height: 42px;
  padding: 0;
  border: none;
  border-radius: 50%;
  background: transparent;
  color: #fff;
  transition:
    background 0.2s ease,
    transform 0.2s var(--ease-spring),
    color 0.2s ease;
}
.vp-btn:hover {
  background: rgba(255, 255, 255, 0.15);
  transform: scale(1.06);
}
.vp-btn:active {
  transform: scale(0.92);
}
.vp-btn:focus-visible {
  outline: 2px solid #fff;
  outline-offset: 2px;
}
.vp-btn.active {
  background: rgba(124, 140, 255, 0.35);
}
.vp-btn.speed,
.vp-btn.scaling {
  width: auto;
  min-width: 46px;
  padding: 0 11px;
  border-radius: 999px;
  font-size: 13px;
  font-weight: 700;
  font-variant-numeric: tabular-nums;
  background: rgba(255, 255, 255, 0.1);
}
.vp-btn.scaling {
  min-width: 58px;
  font-size: 12.5px;
}
.vp-btn.speed:hover,
.vp-btn.scaling:hover {
  background: rgba(255, 255, 255, 0.2);
}
.vp-count {
  position: absolute;
  top: 3px;
  right: 1px;
  min-width: 15px;
  padding: 0 3px;
  border-radius: 8px;
  background: var(--accent);
  color: #0b0c18;
  font-size: 9.5px;
  font-weight: 800;
  line-height: 1.45;
  text-align: center;
}
.vp-center {
  position: absolute;
  inset: 0;
  z-index: 2;
  display: grid;
  place-items: center;
  pointer-events: none;
  transition:
    opacity 0.35s ease,
    transform 0.4s var(--ease-out);
}
.controls-hidden .vp-center {
  opacity: 0;
}
.vp-bigplay {
  position: relative;
  pointer-events: auto;
  display: grid;
  place-items: center;
  width: 86px;
  height: 86px;
  padding: 0 0 0 5px;
  border-radius: 50%;
  border: 1px solid rgba(255, 255, 255, 0.3);
  background: linear-gradient(145deg, rgba(124, 140, 255, 0.38), rgba(10, 12, 24, 0.72) 65%);
  color: #fff;
  box-shadow: 0 14px 40px rgba(0, 0, 0, 0.4);
  transition:
    transform 0.25s var(--ease-spring),
    background 0.2s ease;
}
.vp-bigplay::before {
  content: '';
  position: absolute;
  inset: -7px;
  border-radius: 50%;
  border: 1px solid rgba(255, 255, 255, 0.24);
  animation: bigplay-ring 2.4s ease-out infinite;
  pointer-events: none;
}
@keyframes bigplay-ring {
  0% {
    transform: scale(0.9);
    opacity: 0.65;
  }
  100% {
    transform: scale(1.28);
    opacity: 0;
  }
}
.vp-bigplay:hover {
  background: linear-gradient(145deg, rgba(145, 160, 255, 0.52), rgba(22, 26, 48, 0.72) 65%);
  transform: scale(1.08);
  box-shadow: 0 18px 46px rgba(0, 0, 0, 0.45);
}
.vp-bigplay:active {
  transform: scale(0.96);
}
.vp-bottom {
  bottom: 0;
  padding: 64px 26px 18px;
  background: linear-gradient(
    to top,
    rgba(4, 5, 10, 0.92),
    rgba(4, 5, 10, 0.5) 55%,
    transparent
  );
}
.controls-hidden .vp-bottom {
  transform: translateY(8px);
}
.vp-error {
  margin-bottom: 8px;
  font-size: 12.5px;
  color: #ff8ea2;
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}
.vp-progress-row {
  display: flex;
  align-items: center;
  gap: 12px;
}
.vp-time {
  flex: none;
  min-width: 44px;
  font-size: 12px;
  font-variant-numeric: tabular-nums;
  color: rgba(255, 255, 255, 0.78);
}
.vp-progress-row .vp-time:first-child {
  text-align: right;
}
.vp-progress-row .vp-time:last-child {
  text-align: left;
}
.vp-seek {
  flex: 1;
  min-width: 0;
}
.vp-seek.pending::-webkit-slider-thumb {
  animation: seek-pulse 0.7s ease-in-out infinite alternate;
}
@keyframes seek-pulse {
  from {
    box-shadow: 0 0 0 2px rgba(124, 140, 255, 0.3);
  }
  to {
    box-shadow: 0 0 0 6px rgba(124, 140, 255, 0.65);
  }
}
.vp-range {
  -webkit-appearance: none;
  appearance: none;
  height: 20px;
  margin: 0;
  padding: 0;
  background: transparent;
  cursor: pointer;
}
.vp-range::-webkit-slider-runnable-track {
  height: 4px;
  border-radius: 999px;
  background: linear-gradient(
    to right,
    var(--accent-strong) 0 var(--p, 0%),
    rgba(255, 255, 255, 0.24) var(--p, 0%) 100%
  );
}
.vp-range::-webkit-slider-thumb {
  -webkit-appearance: none;
  appearance: none;
  width: 13px;
  height: 13px;
  box-sizing: border-box;
  margin-top: -4.5px;
  border-radius: 50%;
  background: #fff;
  border: 2px solid var(--accent-strong);
  box-shadow: 0 1px 4px rgba(0, 0, 0, 0.4);
  transition: transform 0.12s ease;
}
.vp-range:hover::-webkit-slider-thumb {
  transform: scale(1.18);
}
.vp-range:focus-visible {
  outline: none;
}
.vp-range:focus-visible::-webkit-slider-thumb {
  border-color: #fff;
  box-shadow: 0 0 0 2px var(--accent-strong);
}
.vp-controls {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 16px;
  margin-top: 6px;
}
.vp-group {
  display: flex;
  align-items: center;
  gap: 4px;
}
.vp-play {
  width: 50px;
  height: 50px;
  margin: 0 4px;
  background: linear-gradient(145deg, rgba(145, 160, 255, 0.92), rgba(112, 126, 255, 0.88));
  color: #0a0b16;
  box-shadow: inset 0 1px 0 rgba(255, 255, 255, 0.4);
}
.vp-play:hover {
  background: linear-gradient(145deg, rgba(166, 178, 255, 0.98), rgba(132, 145, 255, 0.94));
  color: #070810;
  box-shadow: inset 0 1px 0 rgba(255, 255, 255, 0.45);
}
.vp-right {
  gap: 6px;
}
.vp-volume {
  width: 96px;
}
@media (max-width: 880px) {
  .vp-volume {
    display: none;
  }
  .vp-bottom {
    padding-left: 16px;
    padding-right: 16px;
  }
  .vp-top {
    padding-left: 14px;
    padding-right: 14px;
  }
}

/* GLASS_OVERRIDES */
/* Glass chrome + yellow accent for the in-window video player. */
.vp {
  --vp-yellow: #f5c518;
}
.vp-top {
  top: 14px;
  left: 16px;
  right: 152px;
  border-radius: 18px;
  padding: 8px 12px;
  gap: 12px;
  border: 1px solid rgba(255, 255, 255, 0.09);
  background: linear-gradient(180deg, rgba(18, 20, 30, 0.58), rgba(9, 11, 17, 0.48));
  backdrop-filter: blur(22px) saturate(1.3);
  -webkit-backdrop-filter: blur(22px) saturate(1.3);
  box-shadow:
    0 16px 44px rgba(0, 0, 0, 0.34),
    inset 0 1px 0 rgba(255, 255, 255, 0.1);
}
.vp-title {
  font-size: 16px;
  font-weight: 650;
}
.vp-subtitle {
  color: rgba(255, 255, 255, 0.6);
}
.vp-btn {
  color: rgba(255, 255, 255, 0.86);
}
.vp-btn:hover {
  background: rgba(255, 255, 255, 0.12);
  color: #fff;
}
.vp-btn.active {
  background: rgba(245, 197, 24, 0.16);
  color: var(--vp-yellow);
}
.vp-btn.speed,
.vp-btn.scaling {
  height: 34px;
  min-width: 46px;
  padding: 0 12px;
  border: 1px solid rgba(255, 255, 255, 0.1);
  background: rgba(255, 255, 255, 0.075);
  color: rgba(255, 255, 255, 0.9);
  font-size: 12.5px;
  font-weight: 650;
}
.vp-btn.speed:hover,
.vp-btn.scaling:hover {
  background: rgba(255, 255, 255, 0.15);
  border-color: rgba(255, 255, 255, 0.16);
}
.vp-btn:focus-visible {
  outline-color: rgba(245, 197, 24, 0.85);
}
.vp-count {
  background: var(--vp-yellow);
  color: #0a0b0f;
}
.vp-bigplay {
  width: 84px;
  height: 84px;
  padding: 0 0 0 4px;
  border: none;
  background: linear-gradient(145deg, #ffd84a, #f5c518);
  color: #0a0b0f;
  box-shadow:
    0 18px 48px rgba(0, 0, 0, 0.45),
    inset 0 1px 0 rgba(255, 255, 255, 0.45);
}
.vp-bigplay::before {
  display: none;
}
.vp-bigplay:hover {
  background: #ffd84a;
  color: #0a0b0f;
  box-shadow:
    0 22px 54px rgba(0, 0, 0, 0.5),
    inset 0 1px 0 rgba(255, 255, 255, 0.5);
}
.vp-bottom {
  left: 16px;
  right: 16px;
  bottom: 14px;
  padding: 14px 18px 12px;
  border-radius: 20px;
  border: 1px solid rgba(255, 255, 255, 0.11);
  background: linear-gradient(180deg, rgba(22, 24, 35, 0.62), rgba(9, 11, 17, 0.74));
  backdrop-filter: blur(26px) saturate(1.35);
  -webkit-backdrop-filter: blur(26px) saturate(1.35);
  box-shadow:
    0 22px 60px rgba(0, 0, 0, 0.5),
    inset 0 1px 0 rgba(255, 255, 255, 0.1),
    inset 0 0 0 1px rgba(255, 255, 255, 0.02);
}
.controls-hidden .vp-bottom {
  transform: translateY(14px);
}
.vp-time {
  color: rgba(255, 255, 255, 0.56);
  font-size: 11.5px;
}
.vp-range::-webkit-slider-runnable-track {
  height: 4px;
  background: linear-gradient(
    to right,
    var(--vp-yellow) 0 var(--p, 0%),
    rgba(255, 255, 255, 0.2) var(--p, 0%) 100%
  );
}
.vp-range::-webkit-slider-thumb {
  border: 2px solid var(--vp-yellow);
  background: #fff;
}
.vp-range:focus-visible::-webkit-slider-thumb {
  border-color: var(--vp-yellow);
  box-shadow: 0 0 0 2px rgba(255, 255, 255, 0.75);
}
.vp-seek.pending::-webkit-slider-thumb {
  animation: seek-pulse 0.7s ease-in-out infinite alternate;
}
@keyframes seek-pulse {
  from {
    background: #fff;
    transform: scale(1);
  }
  to {
    background: var(--vp-yellow);
    transform: scale(1.28);
  }
}
.vp-play {
  width: 46px;
  height: 46px;
  margin: 0 4px;
  background: linear-gradient(145deg, #ffd84a, #f5c518);
  color: #0a0b0f;
  box-shadow:
    0 8px 20px rgba(0, 0, 0, 0.42),
    inset 0 1px 0 rgba(255, 255, 255, 0.45);
}
.vp-play:hover {
  background: #ffd84a;
  color: #0a0b0f;
  box-shadow:
    0 10px 24px rgba(0, 0, 0, 0.48),
    inset 0 1px 0 rgba(255, 255, 255, 0.5);
}
.vp-controls {
  margin-top: 2px;
}
.vp-group .vp-btn {
  width: 40px;
  height: 40px;
}
.vp-right .vp-btn {
  color: rgba(255, 255, 255, 0.8);
}
.spinner.big {
  border-top-color: var(--vp-yellow);
}
.vp-curtain {
  background: transparent;
}
.vp.is-fullscreen .vp-top {
  right: 16px;
}
/* The title header hides together with the player controls after idle.
   An invisible drag strip under the header keeps the window draggable in
   windowed mode even while the header is hidden. */
.vp-drag-strip {
  position: absolute;
  top: 0;
  left: 0;
  right: 140px;
  height: 46px;
  z-index: 1;
  pointer-events: auto;
}
.vp.is-fullscreen .vp-drag-strip {
  display: none;
}
.vp.is-fullscreen .vp-top {
  right: 16px;
}

/* Audio track ("озвучка") picker */
.vp.audio-open .vp-bottom {
  z-index: 6;
}
.vp-audio-scrim {
  position: fixed;
  inset: 0;
  z-index: 5;
  background: transparent;
}
.vp-group .vp-btn.vp-audio {
  width: auto;
  height: 40px;
  max-width: 200px;
  padding: 0 12px;
  gap: 7px;
  border-radius: 999px;
  border: 1px solid rgba(255, 255, 255, 0.1);
  background: rgba(255, 255, 255, 0.075);
  color: rgba(255, 255, 255, 0.9);
  font-size: 12px;
  font-weight: 650;
}
.vp-group .vp-btn.vp-audio:hover:not(:disabled) {
  background: rgba(255, 255, 255, 0.14);
  border-color: rgba(255, 255, 255, 0.16);
  color: #fff;
}
.vp-group .vp-btn.vp-audio.active {
  background: rgba(245, 197, 24, 0.16);
  border-color: rgba(245, 197, 24, 0.35);
  color: var(--vp-yellow);
}
.vp-group .vp-btn.vp-audio:disabled {
  opacity: 0.55;
}
.vp-audio-label {
  max-width: 132px;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}
.vp-audio-popover {
  position: absolute;
  right: 0;
  bottom: calc(100% + 10px);
  width: min(392px, calc(100vw - 48px));
  max-height: min(430px, 56vh);
  display: flex;
  flex-direction: column;
  border-radius: 18px;
  border: 1px solid rgba(255, 255, 255, 0.12);
  background: linear-gradient(180deg, rgba(20, 22, 32, 0.97), rgba(10, 12, 18, 0.985));
  box-shadow:
    0 20px 60px rgba(0, 0, 0, 0.55),
    inset 0 1px 0 rgba(255, 255, 255, 0.08);
  color: #fff;
  cursor: default;
  overflow: hidden;
  transform-origin: bottom right;
}
.vp-audio-head {
  display: flex;
  align-items: center;
  gap: 8px;
  flex: none;
  padding: 13px 15px 10px;
  border-bottom: 1px solid rgba(255, 255, 255, 0.07);
}
.vp-audio-heading {
  font-size: 10.5px;
  font-weight: 700;
  letter-spacing: 0.1em;
  text-transform: uppercase;
  color: rgba(255, 255, 255, 0.55);
}
.vp-audio-count {
  margin-left: auto;
  font-size: 11px;
  color: rgba(255, 255, 255, 0.4);
  font-variant-numeric: tabular-nums;
}
.vp-audio-list {
  min-height: 0;
  overflow-y: auto;
  overscroll-behavior: contain;
  padding: 6px;
  display: flex;
  flex-direction: column;
  gap: 2px;
  scrollbar-width: none;
}
.vp-audio-list::-webkit-scrollbar {
  display: none;
}
.vp-audio-track {
  display: flex;
  align-items: center;
  gap: 10px;
  flex: none;
  width: 100%;
  padding: 8px 9px;
  border: 1px solid transparent;
  border-radius: 11px;
  background: transparent;
  color: rgba(255, 255, 255, 0.78);
  text-align: left;
  cursor: pointer;
  transition:
    background 0.15s ease,
    border-color 0.15s ease,
    color 0.15s ease;
}
.vp-audio-track:hover:not(:disabled) {
  background: rgba(255, 255, 255, 0.065);
  color: #fff;
}
.vp-audio-track.active {
  background: rgba(245, 197, 24, 0.11);
  border-color: rgba(245, 197, 24, 0.28);
  color: #fff;
}
.vp-audio-track:disabled {
  opacity: 0.6;
  cursor: default;
}
.vp-audio-track:focus-visible {
  outline: 2px solid var(--vp-yellow);
  outline-offset: 1px;
}
.track-radio {
  display: grid;
  place-items: center;
  width: 20px;
  height: 20px;
  flex: none;
  border-radius: 50%;
  border: 1px solid rgba(255, 255, 255, 0.16);
  color: transparent;
  transition:
    background 0.15s ease,
    border-color 0.15s ease;
}
.vp-audio-track.active .track-radio {
  background: var(--vp-yellow);
  border-color: transparent;
  color: #0a0b0f;
}
.track-copy {
  flex: 1;
  min-width: 0;
  display: flex;
  flex-direction: column;
  gap: 1px;
}
.track-title {
  font-size: 13px;
  font-weight: 650;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}
.track-meta {
  font-size: 11px;
  color: rgba(255, 255, 255, 0.48);
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}
.vp-audio-track.active .track-meta {
  color: rgba(255, 255, 255, 0.62);
}
.audio-menu-enter-active {
  transition:
    opacity 0.18s ease,
    transform 0.22s var(--ease-out);
}
.audio-menu-leave-active {
  transition:
    opacity 0.12s ease,
    transform 0.12s ease;
}
.audio-menu-enter-from,
.audio-menu-leave-to {
  opacity: 0;
  transform: translateY(8px) scale(0.985);
}
/* Timeline markers + skip button */
.vp-seek-wrap {
  position: relative;
  flex: 1;
  min-width: 0;
  height: 20px;
  display: flex;
  align-items: center;
}
.vp-seek-layer {
  position: absolute;
  left: 0;
  right: 0;
  top: 50%;
  height: 4px;
  transform: translateY(-50%);
  pointer-events: none;
  z-index: 0;
}
.vp-seek-track {
  position: absolute;
  inset: 0;
  border-radius: 999px;
  background: rgba(255, 255, 255, 0.2);
  overflow: hidden;
}
.vp-seek-fill {
  position: absolute;
  left: 0;
  top: 0;
  bottom: 0;
  border-radius: inherit;
  background: var(--vp-yellow);
}
.vp-seek-marker {
  position: absolute;
  top: 0;
  bottom: 0;
  min-width: 3px;
  border-radius: 2px;
  opacity: 0.95;
}
.vp-seek-marker.intro {
  background: #f5c518;
}
.vp-seek-marker.outro {
  background: #ff9a6b;
}
.vp-seek-marker.recap {
  background: #7aa2ff;
}
.vp-seek-marker.preview {
  background: #b58cff;
}
.vp-seek-marker.commercial {
  background: #7fd8c0;
}
.vp-seek-wrap .vp-range.vp-seek {
  position: relative;
  z-index: 1;
  width: 100%;
  height: 20px;
  margin: 0;
  flex: none;
  background: transparent;
}
.vp-seek-wrap .vp-range::-webkit-slider-runnable-track {
  background: transparent;
}
.vp-skip {
  position: absolute;
  right: 30px;
  bottom: 122px;
  z-index: 4;
  display: inline-flex;
  align-items: center;
  gap: 8px;
  height: 42px;
  padding: 0 17px 0 13px;
  border-radius: 999px;
  border: 1px solid rgba(245, 197, 24, 0.38);
  background: linear-gradient(180deg, rgba(30, 27, 16, 0.88), rgba(17, 15, 9, 0.94));
  color: #fff;
  font-size: 13px;
  font-weight: 650;
  letter-spacing: -0.01em;
  cursor: pointer;
  box-shadow:
    0 14px 38px rgba(0, 0, 0, 0.42),
    inset 0 1px 0 rgba(255, 255, 255, 0.08);
  transition:
    background 0.18s ease,
    border-color 0.18s ease,
    transform 0.18s var(--ease-out);
}
.vp-skip :deep(svg) {
  color: var(--vp-yellow);
}
.vp-skip:hover {
  background: linear-gradient(180deg, rgba(55, 48, 23, 0.92), rgba(30, 26, 14, 0.95));
  border-color: rgba(245, 197, 24, 0.62);
  transform: translateY(-1px);
}
.vp-skip:active {
  transform: scale(0.97);
}
.vp-skip:focus-visible {
  outline: 2px solid var(--vp-yellow);
  outline-offset: 2px;
}
.vp-skip.vp-auto-next {
  height: 46px;
  padding: 0 15px 0 7px;
  gap: 10px;
  border-color: rgba(245, 197, 24, 0.55);
  background: #17140a;
}
.vp-skip.vp-auto-next:hover {
  background: #221d0b;
  border-color: rgba(245, 197, 24, 0.72);
  transform: none;
}
.vp-next-count {
  position: relative;
  width: 32px;
  height: 32px;
  flex: none;
  display: grid;
  place-items: center;
  color: var(--vp-yellow);
  font-size: 12px;
  font-weight: 750;
  font-variant-numeric: tabular-nums;
  line-height: 1;
}
.vp-next-count svg {
  position: absolute;
  top: 0;
  left: 0;
  width: 100%;
  height: 100%;
  transform: rotate(-90deg);
}
.vp-next-ring-bg,
.vp-next-ring-fill {
  fill: none;
  stroke-width: 2.5;
}
.vp-next-ring-bg {
  stroke: rgba(255, 255, 255, 0.18);
}
.vp-next-ring-fill {
  stroke: var(--vp-yellow);
  stroke-linecap: round;
  transition: stroke-dashoffset 0.12s linear;
}
.vp-next-copy {
  display: flex;
  flex-direction: column;
  align-items: flex-start;
  gap: 1px;
  text-align: left;
  line-height: 1.2;
}
.vp-next-title {
  font-size: 13px;
  font-weight: 650;
  color: #fff;
  white-space: nowrap;
}
.vp-next-sub {
  font-size: 11px;
  font-weight: 500;
  color: rgba(255, 255, 255, 0.55);
  white-space: nowrap;
}
.vp-skip.vp-auto-next :deep(svg) {
  color: var(--vp-yellow);
}
.skip-fade-enter-active {
  transition:
    opacity 0.2s ease,
    transform 0.24s var(--ease-out);
}
.skip-fade-leave-active {
  transition:
    opacity 0.14s ease,
    transform 0.14s ease;
}
.skip-fade-enter-from,
.skip-fade-leave-to {
  opacity: 0;
  transform: translateY(8px) scale(0.97);
}
@media (max-width: 880px) {
  .vp-top {
    top: 8px;
    left: 8px;
    right: 148px;
  }
  .vp.is-fullscreen .vp-top {
    right: 8px;
  }
  .vp-bottom {
    left: 8px;
    right: 8px;
    bottom: 8px;
    padding: 12px 12px 10px;
  }
  .vp-audio-popover {
    width: min(360px, calc(100vw - 34px));
  }
  .vp-skip {
    right: 16px;
    bottom: 106px;
    height: 38px;
    padding: 0 14px 0 11px;
    font-size: 12px;
  }
  .vp-skip.vp-auto-next {
    height: 42px;
    padding: 0 12px 0 5px;
    gap: 8px;
  }
  .vp-next-count {
    width: 30px;
    height: 30px;
    font-size: 11.5px;
  }
}
@media (max-width: 560px) {
  .vp-audio-label {
    display: none;
  }
  .vp-group .vp-btn.vp-audio {
    width: 40px;
    max-width: 40px;
    padding: 0;
  }
  .vp-audio-popover {
    right: -4px;
    width: calc(100vw - 28px);
  }
}

/* ==========================================================================
   Minimal photo-style player shell
   ========================================================================== */

/* Top-left floating title line (назад · Просмотр · название) */
.vp .vp-top {
  top: 16px;
  left: calc(18px + var(--wc-left-inset, 0px));
  right: auto;
  display: block;
  padding: 0;
  border: none;
  border-radius: 0;
  background: none;
  backdrop-filter: none;
  -webkit-backdrop-filter: none;
  box-shadow: none;
}
.vp.is-fullscreen .vp-top {
  right: auto;
}
.vp-pill {
  display: inline-flex;
  align-items: center;
  gap: 10px;
  max-width: min(540px, calc(100vw - 176px - var(--wc-right-inset, 0px)));
  height: 46px;
  padding: 0;
  border-radius: 0;
  border: none;
  background: transparent;
  backdrop-filter: none;
  -webkit-backdrop-filter: none;
  box-shadow: none;
  color: #fff;
  cursor: default;
  user-select: none;
}
.vp-pill-close {
  display: grid;
  place-items: center;
  width: 34px;
  height: 34px;
  flex: none;
  padding: 0;
  border: none;
  border-radius: 10px;
  background: transparent;
  color: rgba(255, 255, 255, 0.86);
  filter: drop-shadow(0 1px 3px rgba(0, 0, 0, 0.75));
  transition:
    background 0.18s ease,
    color 0.18s ease;
}
.vp-pill-close:hover {
  background: rgba(255, 255, 255, 0.1);
  color: #fff;
}
.vp-pill-title {
  min-width: 0;
  overflow: hidden;
  white-space: nowrap;
  text-overflow: ellipsis;
  font-size: 15px;
  font-weight: 650;
  letter-spacing: -0.01em;
  color: #fff;
  text-shadow:
    0 1px 4px rgba(0, 0, 0, 0.78),
    0 0 12px rgba(0, 0, 0, 0.45);
}

/* Bottom chrome: no card, just a soft gradient over the picture */
.vp .vp-bottom {
  left: 0;
  right: 0;
  bottom: 0;
  padding: 16px 28px 18px;
  border: none;
  border-radius: 0;
  background: none;
  backdrop-filter: none;
  -webkit-backdrop-filter: none;
  box-shadow: none;
}
.vp .vp-bottom::before {
  content: '';
  position: absolute;
  left: 0;
  right: 0;
  top: -116px;
  bottom: 0;
  z-index: -1;
  pointer-events: none;
  background: linear-gradient(
    to top,
    rgba(2, 3, 6, 0.88) 0%,
    rgba(2, 3, 6, 0.6) 40%,
    rgba(2, 3, 6, 0.22) 74%,
    transparent 100%
  );
}
.controls-hidden .vp-bottom {
  transform: translateY(10px);
}
.vp-bottom .vp-error {
  margin-bottom: 6px;
}
.vp-timeline {
  display: flex;
  flex-direction: column;
  gap: 8px;
}
.vp-times {
  display: flex;
  align-items: center;
  justify-content: space-between;
  font-size: 13px;
  font-weight: 600;
  color: rgba(255, 255, 255, 0.92);
  font-variant-numeric: tabular-nums;
  text-shadow: 0 1px 6px rgba(0, 0, 0, 0.55);
}
.vp-seek-wrap {
  height: 24px;
}
.vp-seek-layer {
  height: 6px;
}
.vp-seek-track {
  background: rgba(255, 255, 255, 0.25);
}
.vp-seek-fill {
  background: rgba(255, 255, 255, 0.4);
}
.vp-seek-marker,
.vp-seek-marker.intro,
.vp-seek-marker.outro,
.vp-seek-marker.recap,
.vp-seek-marker.preview,
.vp-seek-marker.commercial {
  min-width: 4px;
  border-radius: 3px;
  background: var(--vp-yellow);
  opacity: 1;
}
.vp-seek-wrap .vp-range.vp-seek {
  height: 24px;
}
.vp-seek-wrap .vp-range::-webkit-slider-runnable-track {
  height: 6px;
  background: transparent;
}
.vp-seek-wrap .vp-range::-webkit-slider-thumb {
  width: 16px;
  height: 16px;
  margin-top: -5px;
  border: 4px solid var(--vp-yellow);
  background: #12131a;
  box-shadow: 0 1px 4px rgba(0, 0, 0, 0.45);
}
.vp-seek-wrap .vp-range:focus-visible::-webkit-slider-thumb {
  border-color: var(--vp-yellow);
  box-shadow: 0 0 0 2px rgba(255, 255, 255, 0.7);
}

/* Controls row */
.vp .vp-controls {
  margin-top: 8px;
  gap: 16px;
}
.vp-left {
  gap: 4px;
}
.vp-right {
  gap: 2px;
}
.vp-group .vp-btn {
  width: 40px;
  height: 40px;
  border-radius: 10px;
  color: rgba(255, 255, 255, 0.92);
}
.vp-group .vp-btn:hover {
  background: rgba(255, 255, 255, 0.12);
  color: #fff;
}
.vp-group .vp-btn.vp-play {
  width: 40px;
  height: 40px;
  margin: 0 2px 0 0;
  background: transparent;
  color: #fff;
  box-shadow: none;
}
.vp-group .vp-btn.vp-play:hover {
  background: rgba(255, 255, 255, 0.12);
  color: #fff;
  box-shadow: none;
}
.vp-jump-icon {
  display: block;
}
.vp-jump-icon text {
  font-family: var(--font);
}
.vp-volume-wrap {
  display: flex;
  align-items: center;
}
.vp-volume-wrap .vp-volume {
  width: 0;
  margin-left: 0;
  opacity: 0;
  pointer-events: none;
  transition:
    width 0.24s var(--ease-out),
    margin-left 0.24s var(--ease-out),
    opacity 0.16s ease;
}
.vp-volume-wrap:hover .vp-volume,
.vp-volume-wrap:focus-within .vp-volume {
  width: 84px;
  margin-left: 4px;
  opacity: 1;
  pointer-events: auto;
}
/* Big Picture (remote / gamepad / keyboard): volume is a mute toggle only.
   The inline slider stays out of spatial focus and does not pop open when the
   mute button gets focus; mouse hover can still reveal it on desktop. */
:global(html.platform-bigpicture .vp-volume-wrap:focus-within:not(:hover) .vp-volume) {
  width: 0;
  margin-left: 0;
  opacity: 0;
  pointer-events: none;
}
.vp-group .vp-btn.vp-text-btn {
  width: auto;
  min-width: 0;
  padding: 0 9px;
  gap: 4px;
  border: 1px solid transparent;
  border-radius: 10px;
  background: transparent;
  color: rgba(255, 255, 255, 0.92);
  font-size: 14px;
  font-weight: 600;
  font-variant-numeric: tabular-nums;
}
.vp-group .vp-btn.vp-text-btn:hover {
  background: rgba(255, 255, 255, 0.12);
  color: #fff;
}
.vp-group .vp-btn.vp-text-btn.active {
  background: rgba(245, 197, 24, 0.13);
  color: var(--vp-yellow);
}
.vp-group .vp-btn.vp-scaling-btn {
  padding: 0 8px;
  font-size: 12.5px;
  font-weight: 600;
  color: rgba(255, 255, 255, 0.72);
}
.vp-group .vp-btn.vp-scaling-btn:hover {
  color: #fff;
}
.vp-group .vp-btn.vp-audio {
  width: auto;
  height: 40px;
  max-width: 190px;
  padding: 0 8px;
  gap: 6px;
  border: 1px solid transparent;
  border-radius: 10px;
  background: transparent;
  color: rgba(255, 255, 255, 0.9);
  font-size: 12.5px;
  font-weight: 600;
}
.vp-group .vp-btn.vp-audio:hover:not(:disabled) {
  background: rgba(255, 255, 255, 0.12);
  border-color: transparent;
  color: #fff;
}
.vp-group .vp-btn.vp-audio.active {
  background: rgba(245, 197, 24, 0.14);
  border-color: transparent;
  color: var(--vp-yellow);
}
.vp-audio-label {
  max-width: 122px;
}
.vp-count {
  top: 1px;
  right: 0;
}

/* Speed menu */
.vp-speed-popover {
  position: absolute;
  right: 0;
  bottom: calc(100% + 10px);
  width: 176px;
  display: flex;
  flex-direction: column;
  border-radius: 16px;
  border: 1px solid rgba(255, 255, 255, 0.12);
  background: linear-gradient(180deg, rgba(20, 22, 32, 0.97), rgba(10, 12, 18, 0.985));
  box-shadow:
    0 20px 60px rgba(0, 0, 0, 0.55),
    inset 0 1px 0 rgba(255, 255, 255, 0.08);
  color: #fff;
  cursor: default;
  overflow: hidden;
  transform-origin: bottom right;
}
.vp-speed-list {
  display: flex;
  flex-direction: column;
  gap: 2px;
  padding: 6px;
}
.vp-speed-option {
  display: flex;
  align-items: center;
  justify-content: space-between;
  width: 100%;
  padding: 7px 9px;
  border: none;
  border-radius: 9px;
  background: transparent;
  color: rgba(255, 255, 255, 0.78);
  font-size: 13px;
  font-weight: 600;
  font-variant-numeric: tabular-nums;
  text-align: left;
  cursor: pointer;
  transition:
    background 0.15s ease,
    color 0.15s ease;
}
.vp-speed-option:hover {
  background: rgba(255, 255, 255, 0.065);
  color: #fff;
}
.vp-speed-option.active {
  background: rgba(245, 197, 24, 0.11);
  color: #fff;
}
.vp-speed-option.active :deep(svg) {
  color: var(--vp-yellow);
}
.vp-speed-option:focus-visible {
  outline: 2px solid var(--vp-yellow);
  outline-offset: 1px;
}

.vp.menu-open .vp-bottom {
  z-index: 6;
}

/* Center play button: quiet glass instead of the accent disc */
.vp-bigplay {
  background: rgba(16, 17, 23, 0.58);
  border: 1px solid rgba(255, 255, 255, 0.16);
  color: #fff;
  box-shadow: 0 16px 44px rgba(0, 0, 0, 0.38);
  backdrop-filter: blur(16px);
  -webkit-backdrop-filter: blur(16px);
}
.vp-bigplay:hover {
  background: rgba(28, 30, 40, 0.72);
  color: #fff;
  box-shadow: 0 18px 48px rgba(0, 0, 0, 0.45);
}
.vp-skip {
  right: 30px;
  bottom: 146px;
}

@media (max-width: 880px) {
  .vp .vp-top {
    top: 12px;
    left: 12px;
  }
  .vp .vp-bottom {
    padding: 12px 16px 14px;
  }
  .vp .vp-bottom::before {
    top: -96px;
  }
  .vp-audio-popover {
    width: min(360px, calc(100vw - 34px));
  }
  .vp-skip {
    right: 18px;
    bottom: 128px;
  }
}
@media (max-width: 640px) {
  .vp-scaling-btn {
    display: none;
  }
  .vp-pill {
    max-width: calc(100vw - 140px);
  }
}

/* ==========================================================================
   Flat design normalization: solid surfaces, no gradients/glow/blur
   ========================================================================== */
.vp::after,
.vp-curtain::before,
.vp-bigplay::before,
.vp .vp-bottom::before {
  display: none !important;
}
.vp-curtain {
  background: transparent;
}
.vp-curtain-title,
.vp-title,
.vp-times {
  text-shadow: none;
}
.vp .vp-pill {
  background: transparent;
  border: none;
  border-radius: 0;
  backdrop-filter: none;
  -webkit-backdrop-filter: none;
  box-shadow: none;
}
.vp-pill-close {
  border-radius: 8px;
}
.vp .vp-bottom {
  background: rgba(8, 10, 15, 0.86);
  border-top: 1px solid rgba(255, 255, 255, 0.12);
  padding: 12px 24px 14px;
  backdrop-filter: none;
  -webkit-backdrop-filter: none;
  box-shadow: none;
}
.vp-btn,
.vp-group .vp-btn,
.vp-group .vp-btn.vp-play,
.vp-group .vp-btn.vp-text-btn,
.vp-group .vp-btn.vp-audio,
.vp-group .vp-btn.vp-subtitle {
  border-radius: 10px;
  box-shadow: none;
  transform: none !important;
}
.vp-group .vp-btn:hover,
.vp-group .vp-btn.vp-play:hover,
.vp-group .vp-btn.vp-text-btn:hover,
.vp-group .vp-btn.vp-audio:hover:not(:disabled),
.vp-group .vp-btn.vp-subtitle:hover:not(:disabled) {
  background: rgba(255, 255, 255, 0.12);
  transform: none !important;
}
.vp-btn:focus-visible,
.vp-group .vp-btn:focus-visible,
.vp-pill-close:focus-visible,
.vp-audio-track:focus-visible,
.vp-skip:focus-visible {
  outline: 2px solid var(--vp-yellow);
  outline-offset: 2px;
}
.vp-bigplay {
  background: var(--vp-yellow);
  color: #151105;
  border: none;
  box-shadow: none;
  transform: none;
}
.vp-bigplay:hover {
  background: #ffd84a;
  color: #151105;
  box-shadow: none;
  transform: none;
}
.vp-range::-webkit-slider-runnable-track {
  background: transparent;
}
.vp-volume::-webkit-slider-runnable-track {
  background: rgba(255, 255, 255, 0.24);
}
.vp-range::-webkit-slider-thumb,
.vp-seek-wrap .vp-range::-webkit-slider-thumb {
  background: var(--vp-yellow);
  border: 2px solid var(--vp-yellow);
  box-shadow: none;
}
.vp-range:focus-visible::-webkit-slider-thumb,
.vp-seek-wrap .vp-range:focus-visible::-webkit-slider-thumb {
  outline: 2px solid #fff;
  outline-offset: 2px;
  box-shadow: none;
}
.vp-seek.pending::-webkit-slider-thumb {
  animation: none;
}
.vp-audio-scrim {
  background: rgba(0, 0, 0, 0.3);
}
.vp-audio-popover {
  border-radius: 12px;
  border: 1px solid rgba(255, 255, 255, 0.16);
  background: #10131c;
  box-shadow: none;
  backdrop-filter: none;
  -webkit-backdrop-filter: none;
}
.vp-audio-track {
  border-radius: 8px;
}
.vp-group .vp-btn.vp-subtitle {
  width: auto;
  height: 40px;
  max-width: 190px;
  padding: 0 8px;
  gap: 6px;
  border: 1px solid transparent;
  background: transparent;
  color: rgba(255, 255, 255, 0.9);
  font-size: 12.5px;
  font-weight: 600;
}
.vp-group .vp-btn.vp-subtitle.active {
  background: rgba(245, 197, 24, 0.13);
  color: var(--vp-yellow);
}
/* Keep the active track chips compact instead of a full-height control block */
.vp-group .vp-btn.vp-subtitle,
.vp-group .vp-btn.vp-audio {
  height: 32px;
}
.vp-skip {
  background: #17140a;
  border: 1px solid rgba(245, 197, 24, 0.5);
  box-shadow: none;
  transform: none;
}
.vp-skip:hover {
  background: #221d0b;
  transform: none;
}
.audio-menu-enter-from,
.audio-menu-leave-to {
  transform: translateY(6px);
}

/* Sleep timer */
.vp-group .vp-btn.vp-sleep {
  width: 40px;
  gap: 6px;
}
.vp-group .vp-btn.vp-sleep.active {
  background: rgba(245, 197, 24, 0.13);
  color: var(--vp-yellow);
}
.vp-group .vp-btn.vp-sleep.is-active {
  width: auto;
  padding: 0 9px;
}
.vp-sleep-label {
  font-size: 12.5px;
  font-weight: 650;
  font-variant-numeric: tabular-nums;
  line-height: 1;
  white-space: nowrap;
}
.vp-sleep-popover {
  position: absolute;
  right: 0;
  bottom: calc(100% + 10px);
  z-index: 10;
  width: 224px;
  display: flex;
  flex-direction: column;
  border-radius: 12px;
  border: 1px solid rgba(255, 255, 255, 0.16);
  background: #10131c;
  color: #fff;
  cursor: default;
  overflow: hidden;
  transform-origin: bottom right;
}
.vp-sleep-head {
  justify-content: space-between;
}
.vp-sleep-remaining {
  margin-left: auto;
  font-size: 12px;
  font-weight: 700;
  color: var(--vp-yellow);
  font-variant-numeric: tabular-nums;
}
.vp-sleep-list {
  display: flex;
  flex-direction: column;
  gap: 2px;
  padding: 6px;
}
.vp-sleep-option {
  display: flex;
  align-items: center;
  justify-content: space-between;
  width: 100%;
  padding: 8px 10px;
  border: none;
  border-radius: 8px;
  background: transparent;
  color: rgba(255, 255, 255, 0.82);
  font-size: 13px;
  font-weight: 600;
  font-variant-numeric: tabular-nums;
  text-align: left;
  cursor: pointer;
  transition:
    background 0.15s ease,
    color 0.15s ease;
}
.vp-sleep-option:hover {
  background: rgba(255, 255, 255, 0.065);
  color: #fff;
}
.vp-sleep-option.active {
  background: rgba(245, 197, 24, 0.11);
  color: #fff;
}
.vp-sleep-option.active :deep(svg) {
  color: var(--vp-yellow);
}
.vp-sleep-option:focus-visible {
  outline: 2px solid var(--vp-yellow);
  outline-offset: 1px;
}
.vp-sleep-cancel {
  margin-top: 1px;
  color: rgba(255, 255, 255, 0.62);
}
.vp-sleep-cancel:hover {
  background: rgba(255, 92, 122, 0.12);
  color: #ff9fb1;
}
.vp-sleep-hud {
  position: absolute;
  top: calc(88px + env(safe-area-inset-top, 0px));
  left: calc(24px + env(safe-area-inset-left, 0px));
  z-index: 8;
  pointer-events: none;
}
.vp-sleep-hud-time {
  display: block;
  font-size: 52px;
  font-weight: 700;
  line-height: 1.05;
  letter-spacing: -0.02em;
  font-variant-numeric: tabular-nums;
  color: rgba(255, 255, 255, 0.22);
  text-shadow: 0 1px 3px rgba(0, 0, 0, 0.22);
}
.vp-sleep-countdown {
  position: absolute;
  top: calc(88px + env(safe-area-inset-top, 0px));
  left: calc(24px + env(safe-area-inset-left, 0px));
  z-index: 8;
  pointer-events: none;
}
.vp-sleep-count-num {
  display: block;
  min-width: 0.62em;
  font-size: 184px;
  font-weight: 750;
  line-height: 0.9;
  font-variant-numeric: tabular-nums;
  letter-spacing: -0.04em;
  color: rgba(255, 255, 255, 0.18);
  text-shadow: 0 1px 3px rgba(0, 0, 0, 0.22);
  animation: vp-sleep-pop 0.32s ease-out;
}
@keyframes vp-sleep-pop {
  from {
    opacity: 0.2;
    transform: scale(1.14);
  }
  to {
    opacity: 1;
    transform: scale(1);
  }
}
.sleep-count-enter-active {
  transition: opacity 0.3s ease;
}
.sleep-count-leave-active {
  transition: opacity 0.5s ease;
}
.sleep-count-enter-from,
.sleep-count-leave-to {
  opacity: 0;
}
@media (prefers-reduced-motion: reduce) {
  .vp-sleep-count-num {
    animation: none;
  }
}
@media (max-width: 640px) {
  .vp-sleep-hud,
  .vp-sleep-countdown {
    top: calc(76px + env(safe-area-inset-top, 0px));
    left: calc(14px + env(safe-area-inset-left, 0px));
  }
  .vp-sleep-hud-time {
    font-size: 44px;
  }
  .vp-sleep-count-num {
    font-size: 136px;
  }
}
@media (max-width: 560px) {
  .vp-group .vp-btn.vp-sleep.is-active {
    padding: 0 8px;
  }
  .vp-group .vp-btn.vp-sleep.is-active :deep(.icon) {
    display: none;
  }
  .vp-sleep-popover {
    width: 204px;
  }
}
</style>
