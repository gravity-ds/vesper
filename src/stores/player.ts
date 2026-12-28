import { defineStore } from 'pinia';
import { computed, ref } from 'vue';
import { listen } from '@tauri-apps/api/event';
import { api } from '@/lib/api';
import type {
  AudioLevelingMode,
  AudioTrackInfo,
  PlayerMetrics,
  PlayerSnapshot,
  PlayerStatus,
  QueueItem,
  RepeatMode,
  SubtitleTrackInfo,
  TimelineMarker,
  VideoScalingMode,
} from '@/lib/types';
import { useUiStore } from './ui';

function emptyStatus(): PlayerStatus {
  return {
    loaded: false,
    idle: true,
    path: null,
    title: null,
    positionTicks: 0,
    durationTicks: 0,
    bufferedTicks: 0,
    paused: false,
    buffering: false,
    seeking: false,
    stalled: false,
    volume: 100,
    muted: false,
    fullscreen: false,
    speed: 1,
    audioTrack: null,
    subtitleTrack: null,
    ended: false,
  };
}

export const usePlayerStore = defineStore('player', () => {
  function emptyMetrics(): PlayerMetrics {
    return {
      active: false,
      failed: false,
    };
  }

  const snapshot = ref<PlayerSnapshot>({
    status: emptyStatus(),
    queue: [],
    index: null,
    repeat: 'off',
    mpvAvailable: false,
    videoScaling: 'auto',
    audioLeveling: 'off',
    audioTracks: [],
    subtitleTracks: [],
    timelineMarkers: [],
    metrics: emptyMetrics(),
  });
  const initialized = ref(false);
  const showQueue = ref(false);
  const cinemaOpen = ref(false);
  const audioPlayerOpen = ref(false);
  const error = ref<string | null>(null);

  const status = computed(() => snapshot.value.status);
  const queue = computed(() => snapshot.value.queue);
  const videoScaling = computed<VideoScalingMode>(() => snapshot.value.videoScaling ?? 'auto');
  const audioLeveling = computed<AudioLevelingMode>(() => snapshot.value.audioLeveling ?? 'off');
  const audioTracks = computed<AudioTrackInfo[]>(() => snapshot.value.audioTracks ?? []);
  const subtitleTracks = computed<SubtitleTrackInfo[]>(() => snapshot.value.subtitleTracks ?? []);
  const metrics = computed<PlayerMetrics>(() => snapshot.value.metrics ?? emptyMetrics());
  const timelineMarkers = computed<TimelineMarker[]>(
    () => snapshot.value.timelineMarkers ?? [],
  );
  const current = computed<QueueItem | null>(() =>
    snapshot.value.index != null ? snapshot.value.queue[snapshot.value.index] ?? null : null,
  );
  const isVideo = computed(() => !!current.value && !current.value.isAudio);
  const isPlaying = computed(() => {
    const s = snapshot.value.status;
    return !s.idle && !s.paused;
  });
  /** Starting / buffering the current item (audio or video) — drives spinners. */
  const busy = computed(() => {
    if (!current.value || error.value) return false;
    const s = snapshot.value.status;
    return s.buffering || s.stalled || !s.loaded;
  });

  function syncOverlays(next: PlayerSnapshot): void {
    const item = next.index != null ? next.queue[next.index] ?? null : null;
    if (!item) {
      cinemaOpen.value = false;
      audioPlayerOpen.value = false;
    } else if (item.isAudio) {
      cinemaOpen.value = false;
    } else {
      audioPlayerOpen.value = false;
    }
    if (!next.queue.length) showQueue.value = false;
  }

  function openCinema() {
    if (isVideo.value) {
      audioPlayerOpen.value = false;
      cinemaOpen.value = true;
    }
  }

  function closeCinema() {
    cinemaOpen.value = false;
  }

  /** Full-screen touch audio player (phones). */
  function openAudioPlayer() {
    if (current.value?.isAudio) {
      cinemaOpen.value = false;
      audioPlayerOpen.value = true;
    }
  }

  function closeAudioPlayer() {
    audioPlayerOpen.value = false;
  }

  function apply(next: PlayerSnapshot) {
    snapshot.value = {
      ...next,
      subtitleTracks: next.subtitleTracks ?? [],
      metrics: next.metrics ?? emptyMetrics(),
    };
    error.value = null;
    // Audio-only playback and an empty queue never use the video overlay.
    syncOverlays(next);
  }

  function fail(e: unknown) {
    const message = e instanceof Error ? e.message : String(e);
    error.value = message;
    useUiStore().toast(message, 'error', 6000);
  }

  async function init() {
    if (initialized.value) return;
    initialized.value = true;
    try {
      snapshot.value = await api.playerSnapshot();
    } catch {
      /* ignore outside Tauri */
    }
    try {
      await listen<PlayerSnapshot>('player://status', (event) => {
        const next = event.payload;
        snapshot.value = {
          ...next,
          subtitleTracks: next.subtitleTracks ?? [],
          metrics: next.metrics ?? emptyMetrics(),
        };
        error.value = null;
        syncOverlays(next);
      });
      await listen<PlayerMetrics>('player://metrics', (event) => {
        snapshot.value = { ...snapshot.value, metrics: event.payload };
      });
      await listen<PlayerSnapshot>('player://show-player', (event) => {
        apply(event.payload);
        if (isVideo.value) cinemaOpen.value = true;
      });
      await listen<string>('player://error', (event) => {
        error.value = event.payload;
        useUiStore().toast(event.payload, 'error', 6500);
        if (!snapshot.value.status.loaded) {
          cinemaOpen.value = false;
        }
      });
    } catch {
      /* ignore outside Tauri */
    }
  }

  async function playItems(
    itemIds: string[],
    startIndex = 0,
    shuffle = false,
    startPositionTicks: number | null = null,
  ) {
    try {
      apply(
        await api.playerPlayItems(itemIds, startIndex, shuffle, startPositionTicks),
      );
      if (isVideo.value) cinemaOpen.value = true;
    } catch (e) {
      fail(e);
    }
  }

  async function run(action: () => Promise<PlayerSnapshot>) {
    try {
      apply(await action());
    } catch (e) {
      fail(e);
    }
  }

  const toggle = () => run(api.playerToggle);
  const play = () => run(api.playerPlay);
  const pause = () => run(api.playerPause);
  const next = () => run(api.playerNext);
  const previous = () => run(api.playerPrevious);
  const stop = () => run(api.playerStop);
  const seek = (ticks: number) => run(() => api.playerSeek(Math.max(0, Math.round(ticks))));
  const setVolume = (volume: number) => run(() => api.playerSetVolume(volume));
  const setMuted = (muted: boolean) => run(() => api.playerSetMuted(muted));
  const setFullscreen = (enabled: boolean) => run(() => api.playerSetFullscreen(enabled));
  const setSpeed = (speed: number) => run(() => api.playerSetSpeed(speed));
  const setAudioTrack = (index: number | null) =>
    run(() => api.playerSetAudioTrack(index));
  const setAudioStreamIndex = (index: number) =>
    run(() => api.playerSetAudioStreamIndex(index));
  const setSubtitleTrack = (index: number | null) =>
    run(() => api.playerSetSubtitleTrack(index));
  const setSubtitleStreamIndex = (index: number) =>
    run(() => api.playerSetSubtitleStreamIndex(index));
  const setVideoScaling = (mode: VideoScalingMode) =>
    run(() => api.playerSetVideoScaling(mode));
  const scalingOrder: VideoScalingMode[] = ['fit', 'fill', 'auto'];
  function cycleVideoScaling() {
    const next = scalingOrder[(scalingOrder.indexOf(videoScaling.value) + 1) % scalingOrder.length];
    return setVideoScaling(next);
  }
  const setAudioLeveling = (mode: AudioLevelingMode) =>
    run(() => api.playerSetAudioLeveling(mode));
  const levelingOrder: AudioLevelingMode[] = ['off', 'comfort', 'night'];
  function cycleAudioLeveling() {
    const next =
      levelingOrder[(levelingOrder.indexOf(audioLeveling.value) + 1) % levelingOrder.length];
    return setAudioLeveling(next);
  }
  async function refreshScaling() {
    try {
      await api.playerRefreshScaling();
    } catch {
      /* ignore outside Tauri */
    }
  }
  async function playIndex(index: number) {
    try {
      apply(await api.playerPlayIndex(index));
      if (isVideo.value) cinemaOpen.value = true;
    } catch (e) {
      fail(e);
    }
  }
  const removeItem = (uid: string) => run(() => api.playerRemoveItem(uid));
  const appendItems = (ids: string[], nextUp: boolean) =>
    run(() => api.playerAppendItems(ids, nextUp));
  const setRepeat = (mode: RepeatMode) => run(() => api.playerSetRepeat(mode));

  function cycleRepeat() {
    const order: RepeatMode[] = ['off', 'all', 'one'];
    const nextMode = order[(order.indexOf(snapshot.value.repeat) + 1) % order.length];
    return setRepeat(nextMode);
  }

  return {
    snapshot,
    status,
    queue,
    videoScaling,
    audioLeveling,
    audioTracks,
    subtitleTracks,
    metrics,
    timelineMarkers,
    current,
    isVideo,
    isPlaying,
    busy,
    showQueue,
    cinemaOpen,
    audioPlayerOpen,
    error,
    initialized,
    init,
    openCinema,
    closeCinema,
    openAudioPlayer,
    closeAudioPlayer,
    playItems,
    toggle,
    play,
    pause,
    next,
    previous,
    stop,
    seek,
    setVolume,
    setMuted,
    setFullscreen,
    setSpeed,
    setAudioTrack,
    setAudioStreamIndex,
    setSubtitleTrack,
    setSubtitleStreamIndex,
    setVideoScaling,
    cycleVideoScaling,
    setAudioLeveling,
    cycleAudioLeveling,
    refreshScaling,
    playIndex,
    removeItem,
    appendItems,
    setRepeat,
    cycleRepeat,
  };
});
