<script setup lang="ts">
import { computed, nextTick, onMounted, onUnmounted, ref, watch } from 'vue';
import Icon from '@/components/Icon.vue';
import { api } from '@/lib/api';
import { formatTicks, imageUrl, itemSubtitle, itemTypeLabel, TICKS_PER_SECOND } from '@/lib/format';
import { isAudioItemType, resolveVideoSyncMode, type VideoSyncMode } from '@/lib/remoteSync';
import type { RemoteCommand, SessionView } from '@/lib/types';
import { useHandoffStore } from '@/stores/handoff';
import { usePlayerStore } from '@/stores/player';
import { useRemoteStore } from '@/stores/remote';
import { useUiStore } from '@/stores/ui';
import { useSyncPlayStore } from '@/stores/syncplay';

const remote = useRemoteStore();
const syncplay = useSyncPlayStore();
const player = usePlayerStore();
const ui = useUiStore();
const handoff = useHandoffStore();

const relayUrl = ref('');
const groupName = ref('');
let timer: number | undefined;
const refreshing = ref(false);
const syncBusyId = ref<string | null>(null);
const selectedSessionId = ref<string | null>(null);
const seekDraft = ref<number | null>(null);
const volumeDraft = ref<number | null>(null);
let seekDraftTimer: number | undefined;
let volumeDraftTimer: number | undefined;
const panelRef = ref<HTMLElement | null>(null);

const flight = ref<{ key: number; title: string; artUrl: string; audioOnly: boolean } | null>(null);
const flightEl = ref<HTMLElement | null>(null);
let flightKey = 0;
let flightAnim: Animation | null = null;

const relayExpanded = ref(false);
type TvRemoteTab = 'control' | 'syncplay' | 'relay';
const tvRemoteTab = ref<TvRemoteTab>('control');
watch(tvRemoteTab, (tab) => {
  if (tab === 'relay') relayExpanded.value = true;
});

watch(
  () => remote.relay.relayUrl,
  (value) => {
    if (value && !relayUrl.value) relayUrl.value = value;
  },
  { immediate: true },
);

const relayState = computed(() => remote.relay);
const peers = computed(() => relayState.value.peers);
const group = computed(() => syncplay.snapshot.group);
const groups = computed(() => syncplay.snapshot.groups);
const hasCurrent = computed(() => !!player.current);
const busy = computed(() => handoff.busy);

const orderedSessions = computed(() =>
  remote.sessions
    .map((session, index) => ({ session, index }))
    .sort((a, b) => {
      if (a.session.isSelf !== b.session.isSelf) return a.session.isSelf ? 1 : -1;
      return a.index - b.index;
    })
    .map((entry) => entry.session),
);

function defaultSessionId(list: SessionView[]): string | null {
  const others = list.filter((session) => !session.isSelf);
  const playing = others.find((session) => !!session.nowPlaying);
  return (playing ?? others[0] ?? list[0])?.id ?? null;
}

watch(
  orderedSessions,
  (list) => {
    if (!list.length) {
      selectedSessionId.value = null;
      return;
    }
    if (!selectedSessionId.value || !list.some((session) => session.id === selectedSessionId.value)) {
      selectedSessionId.value = defaultSessionId(list);
    }
  },
  { immediate: true },
);

const selectedSession = computed<SessionView | null>(
  () => orderedSessions.value.find((session) => session.id === selectedSessionId.value) ?? null,
);
const nowPlaying = computed(() => selectedSession.value?.nowPlaying ?? null);
const selectedIsAudio = computed(() => isAudioItemType(nowPlaying.value?.Type));

watch(selectedSessionId, () => {
  seekDraft.value = null;
  volumeDraft.value = null;
});

watch(
  () => relayState.value.connected || peers.value.length > 0 || !!relayState.value.error,
  (open) => {
    if (open) relayExpanded.value = true;
  },
  { immediate: true },
);

function onRelayToggle(event: Event) {
  relayExpanded.value = (event.target as HTMLDetailsElement).open;
}

function selectSession(id: string) {
  selectedSessionId.value = id;
}

function sessionDotClass(session: SessionView) {
  return {
    on: !!session.nowPlaying && !session.isPaused,
    paused: !!session.nowPlaying && session.isPaused,
  };
}

function sessionStateText(session: SessionView): string {
  if (session.isSelf) return 'Это устройство';
  if (session.nowPlaying) return session.isPaused ? 'Пауза' : 'Играет';
  return 'Свободно';
}

function sessionArt(session: SessionView | null): string {
  const item = session?.nowPlaying;
  if (!item) return '';
  const tag = item.ImageTags?.Primary;
  if (tag) return imageUrl(item.Id, 'Primary', { tag, max: 160 });
  const backdrop = item.BackdropImageTags?.[0];
  if (backdrop) return imageUrl(item.Id, 'Backdrop', { tag: backdrop, max: 320 });
  return '';
}

const selectedArt = computed(() => sessionArt(selectedSession.value));
const selectedSubtitle = computed(() => {
  const item = nowPlaying.value;
  if (!item) return '';
  return itemSubtitle(item) || itemTypeLabel(item);
});
const selectedPaused = computed(() => !nowPlaying.value || !!selectedSession.value?.isPaused);

const durationSeconds = computed(() => {
  const runtime = nowPlaying.value?.RunTimeTicks ?? 0;
  return runtime > 0 ? Math.max(1, Math.round(runtime / TICKS_PER_SECOND)) : 1;
});

const displayPositionTicks = computed(() => {
  const session = selectedSession.value;
  if (!session?.nowPlaying) return 0;
  return Math.max(0, seekDraft.value ?? session.positionTicks);
});

const positionSeconds = computed(() =>
  Math.min(durationSeconds.value, Math.max(0, Math.round(displayPositionTicks.value / TICKS_PER_SECOND))),
);

const volumeValue = computed(() => {
  if (volumeDraft.value != null) return Math.max(0, Math.min(100, Math.round(volumeDraft.value)));
  const level = selectedSession.value?.volumeLevel;
  return level != null ? Math.max(0, Math.min(100, Math.round(level))) : 0;
});

const hasVolume = computed(() => selectedSession.value?.volumeLevel != null);

const localVideo = computed(() => {
  const current = player.current;
  return current && !current.isAudio ? current : null;
});
const selectedRemoteVideo = computed(() => {
  const item = nowPlaying.value;
  return item && !isAudioItemType(item.Type) ? item : null;
});
const syncMode = computed<VideoSyncMode>(() =>
  resolveVideoSyncMode({
    localVideo: localVideo.value,
    remoteVideo: selectedRemoteVideo.value,
    isSelf: !!selectedSession.value?.isSelf,
  }),
);
const syncAvailable = computed(() => syncMode.value !== 'unavailable');
const syncBusy = computed(
  () => !!selectedSession.value && syncBusyId.value === selectedSession.value.id,
);
const syncCaption = computed(() => {
  const session = selectedSession.value;
  if (!session) return '';
  switch (syncMode.value) {
    case 'seek-remote':
      return `Выровнять позицию на «${session.deviceName}» по этому устройству`;
    case 'play-remote':
      return `Запустить текущее видео на «${session.deviceName}» с этой же позиции`;
    case 'play-local':
      return `Запустить это видео у себя с позиции «${session.deviceName}»`;
    default:
      return 'Нет активного видео ни здесь, ни на устройстве';
  }
});

async function refreshAll() {
  refreshing.value = true;
  try {
    await remote.refreshSessions();
    await syncplay.refreshStatus();
  } catch {
    /* errors are reflected in stores */
  } finally {
    refreshing.value = false;
  }
}

onMounted(async () => {
  await handoff.init();
  await remote.init();
  await syncplay.init();
  await player.init();
  await refreshAll();
  timer = window.setInterval(() => {
    void remote.refreshSessions();
  }, 2500);
});

onUnmounted(() => {
  if (timer) window.clearInterval(timer);
  if (seekDraftTimer) window.clearTimeout(seekDraftTimer);
  if (volumeDraftTimer) window.clearTimeout(volumeDraftTimer);
  cancelFlight();
});

async function connectRelay() {
  const url = relayUrl.value.trim();
  if (!url) {
    ui.toast('Укажите URL relay, например ws://127.0.0.1:8787/ws', 'info');
    return;
  }
  const ok = await remote.connect(url);
  if (ok) ui.toast('Relay подключён', 'success');
}

function peerState(peerId: string) {
  return peers.value.find((p) => p.peerId === peerId)?.state ?? null;
}

function send(peerId: string, command: RemoteCommand) {
  void remote.sendCommand(peerId, command);
}

function peerProgress(peerId: string): number {
  const st = peerState(peerId);
  if (!st?.nowPlaying || !st.nowPlaying.durationTicks) return 0;
  return Math.min(100, Math.max(0, (st.nowPlaying.positionTicks / st.nowPlaying.durationTicks) * 100));
}

async function commandOnSession(sessionId: string, command: string, args: Record<string, string> = {}) {
  return remote.generalCommand(sessionId, command, args);
}

function seekRelativeSession(sessionId: string, positionTicks: number, deltaSeconds: number) {
  const runtime = selectedSession.value?.nowPlaying?.RunTimeTicks ?? 0;
  let target = Math.max(0, positionTicks + deltaSeconds * TICKS_PER_SECOND);
  if (runtime > 0) target = Math.min(target, Math.max(0, runtime - TICKS_PER_SECOND));
  seekDraft.value = target;
  void remote.playstate(sessionId, 'Seek', target).then(() => remote.refreshSessions());
  if (seekDraftTimer) window.clearTimeout(seekDraftTimer);
  seekDraftTimer = window.setTimeout(() => {
    seekDraft.value = null;
  }, 1200);
}

function seekSelectedRelative(deltaSeconds: number) {
  const session = selectedSession.value;
  if (!session?.nowPlaying) return;
  seekRelativeSession(session.id, displayPositionTicks.value, deltaSeconds);
}

function onSeekInput(event: Event) {
  const value = Number((event.target as HTMLInputElement).value);
  if (!Number.isFinite(value)) return;
  seekDraft.value = value * TICKS_PER_SECOND;
}

async function onSeekCommit(event: Event) {
  const session = selectedSession.value;
  if (!session?.nowPlaying) return;
  const target = Math.max(0, Math.round(Number((event.target as HTMLInputElement).value) * TICKS_PER_SECOND));
  seekDraft.value = target;
  await remote.playstate(session.id, 'Seek', target);
  await remote.refreshSessions();
  if (seekDraftTimer) window.clearTimeout(seekDraftTimer);
  seekDraftTimer = window.setTimeout(() => {
    seekDraft.value = null;
  }, 500);
}

function onVolumeInput(event: Event) {
  const value = Number((event.target as HTMLInputElement).value);
  if (Number.isFinite(value)) volumeDraft.value = value;
}

async function onVolumeCommit(event: Event) {
  const session = selectedSession.value;
  if (!session) return;
  const value = Math.max(0, Math.min(100, Math.round(Number((event.target as HTMLInputElement).value))));
  volumeDraft.value = value;
  await commandOnSession(session.id, 'SetVolume', { Volume: String(value) });
  await remote.refreshSessions();
  if (volumeDraftTimer) window.clearTimeout(volumeDraftTimer);
  volumeDraftTimer = window.setTimeout(() => {
    volumeDraft.value = null;
  }, 500);
}

async function syncVideo() {
  const initial = selectedSession.value;
  if (!initial || initial.isSelf || syncBusyId.value) return;
  syncBusyId.value = initial.id;
  try {
    await remote.refreshSessions();
    const session = remote.sessions.find((item) => item.id === initial.id);
    if (!session || session.isSelf) return;
    const local = player.current && !player.current.isAudio ? player.current : null;
    const remoteItem =
      session.nowPlaying && !isAudioItemType(session.nowPlaying.Type) ? session.nowPlaying : null;
    const mode = resolveVideoSyncMode({
      localVideo: local,
      remoteVideo: remoteItem,
      isSelf: session.isSelf,
    });
    if (mode === 'unavailable') {
      ui.toast('Нет активного видео для синхронизации', 'info');
      return;
    }
    if (mode === 'seek-remote' || mode === 'play-remote') {
      let ticks = Math.max(0, player.status.positionTicks);
      try {
        const live = await api.playerLivePosition();
        if (typeof live === 'number' && live > 0) ticks = live;
      } catch {
        /* fall back to snapshot position */
      }
      ticks = Math.max(0, Math.round(ticks));
      if (mode === 'seek-remote') {
        const okSeek = await remote.playstate(session.id, 'Seek', ticks);
        const okState = await remote.playstate(session.id, player.isPlaying ? 'Unpause' : 'Pause');
        if (okSeek && okState) {
          ui.toast(`Видео синхронизировано · ${formatTicks(ticks)}`, 'success');
        }
      } else if (local) {
        const ok = await remote.playOnSession(session.id, [local.itemId], 'PlayNow', ticks);
        if (ok) {
          if (!player.isPlaying) {
            window.setTimeout(() => {
              void remote.playstate(session.id, 'Pause');
            }, 1100);
          }
          ui.toast(`Видео синхронизировано с ${session.deviceName}`, 'success');
        } else {
          ui.toast('Не удалось синхронизировать видео на устройстве', 'error');
        }
      }
    } else if (remoteItem) {
      await player.playItems([remoteItem.Id], 0, false, Math.max(0, session.positionTicks));
      if (session.isPaused) await player.pause();
      ui.toast(`Видео синхронизировано с ${session.deviceName}`, 'success');
    }
    await remote.refreshSessions();
  } finally {
    syncBusyId.value = null;
  }
}

function launchFlight(source: HTMLElement | null, target: HTMLElement | null) {
  const current = player.current;
  if (!target || !current) return;
  if (window.matchMedia('(prefers-reduced-motion: reduce)').matches) return;
  flightAnim?.cancel();
  flightAnim = null;
  const targetRect = target.getBoundingClientRect();
  if (!targetRect.width) return;
  const sourceNode =
    document.querySelector('.player-bar .now .cover') ?? document.querySelector('.player-bar');
  const sourceRect = sourceNode?.getBoundingClientRect();
  const sr = sourceRect ?? {
    left: window.innerWidth - 140,
    top: window.innerHeight - 74,
    width: 50,
    height: 50,
  };
  const key = ++flightKey;
  const artUrl =
    current.imageItemId && current.imageTag
      ? imageUrl(current.imageItemId, 'Primary', { tag: current.imageTag, max: 160 })
      : '';
  flight.value = {
    key,
    title: current.title,
    artUrl,
    audioOnly: !!current.isAudio,
  };
  void nextTick(() => {
    const el = flightEl.value;
    if (!el || flight.value?.key !== key) return;
    const w = 248;
    const h = 72;
    const sx = sr.left + sr.width / 2 - w / 2;
    const sy = sr.top + sr.height / 2 - h / 2;
    const tx = targetRect.left + targetRect.width / 2 - w / 2;
    const ty = targetRect.top + targetRect.height / 2 - h / 2;
    const dx = tx - sx;
    const dy = ty - sy;
    const anim = el.animate(
      [
        {
          transform: `translate3d(${sx}px, ${sy}px, 0) scale(0.42) rotate(-5deg)`,
          opacity: 0,
          filter: 'blur(8px)',
          offset: 0,
        },
        {
          transform: `translate3d(${sx + dx * 0.16}px, ${sy + dy * 0.16 - 42}px, 0) scale(1) rotate(0deg)`,
          opacity: 1,
          filter: 'blur(0px)',
          offset: 0.18,
        },
        {
          transform: `translate3d(${sx + dx * 0.58}px, ${sy + dy * 0.58 - 64}px, 0) scale(1.05) rotate(-2deg)`,
          opacity: 1,
          filter: 'blur(0px)',
          offset: 0.58,
        },
        {
          transform: `translate3d(${tx}px, ${ty}px, 0) scale(0.5) rotate(2deg)`,
          opacity: 0.92,
          filter: 'blur(0px)',
          offset: 0.88,
        },
        {
          transform: `translate3d(${tx + 10}px, ${ty + 8}px, 0) scale(0.08) rotate(0deg)`,
          opacity: 0,
          filter: 'blur(3px)',
          offset: 1,
        },
      ],
      {
        duration: 1500,
        easing: 'cubic-bezier(0.22, 1, 0.36, 1)',
        fill: 'forwards',
      },
    );
    anim.onfinish = () => {
      if (flight.value?.key === key) {
        flight.value = null;
        flightAnim = null;
      }
    };
    flightAnim = anim;
    source?.blur();
  });
}

function cancelFlight() {
  flightAnim?.cancel();
  flightAnim = null;
  flight.value = null;
}

async function sendCurrentTo(session: SessionView, event?: MouseEvent) {
  if (handoff.busy) return;
  if (!player.current || !player.snapshot.queue.length) {
    ui.toast('Сейчас ничего не играет', 'info');
    return;
  }
  const source = (event?.currentTarget as HTMLElement | null) ?? null;
  launchFlight(source, panelRef.value ?? source);
  const ok = await handoff.transferTo(session);
  if (!ok) cancelFlight();
}

async function createGroup() {
  const name = groupName.value.trim();
  if (!name) {
    ui.toast('Введите название группы', 'info');
    return;
  }
  await syncplay.createGroup(name);
  if (group.value) groupName.value = '';
}

async function sendQueueToGroup() {
  const snap = player.snapshot;
  if (!snap.queue.length) {
    ui.toast('Очередь пуста — включите что-нибудь перед отправкой', 'info');
    return;
  }
  await syncplay.sendQueueToGroup(
    snap.queue.map((q) => q.itemId),
    snap.index ?? 0,
    snap.status.positionTicks,
  );
}

async function refreshGroups() {
  await syncplay.refreshGroups();
}

async function groupSeekRelative(deltaSeconds: number) {
  const st = player.status;
  const base = st.positionTicks;
  await syncplay.seek(Math.max(0, base + deltaSeconds * TICKS_PER_SECOND));
}
</script>

<template>
  <div class="page remote-page">
    <header class="page-header remote-header">
      <div>
        <h1>Пульт</h1>
        <p class="hint remote-sub">Управление устройствами Vesper и синхронное воспроизведение.</p>
      </div>
      <div class="tv-remote-tabs" role="tablist" aria-label="Разделы пульта">
        <button
          class="tv-remote-tab"
          :class="{ active: tvRemoteTab === 'control' }"
          type="button"
          role="tab"
          :aria-selected="tvRemoteTab === 'control'"
          @click="tvRemoteTab = 'control'"
        >
          Управление
        </button>
        <button
          class="tv-remote-tab"
          :class="{ active: tvRemoteTab === 'syncplay' }"
          type="button"
          role="tab"
          :aria-selected="tvRemoteTab === 'syncplay'"
          @click="tvRemoteTab = 'syncplay'"
        >
          SyncPlay
        </button>
        <button
          class="tv-remote-tab"
          :class="{ active: tvRemoteTab === 'relay' }"
          type="button"
          role="tab"
          :aria-selected="tvRemoteTab === 'relay'"
          @click="tvRemoteTab = 'relay'"
        >
          Relay
        </button>
      </div>
      <button class="btn refresh-btn" type="button" :disabled="refreshing" @click="refreshAll">
        <span v-if="refreshing" class="spinner" />
        <Icon v-else name="refresh" :size="16" />
        <span>Обновить</span>
      </button>
    </header>

    <div class="remote-layout" :class="{ 'tv-tab-hidden': tvRemoteTab !== 'control' }">
      <aside class="device-pane">
        <div class="pane-head">
          <h2><Icon name="tv" :size="17" /> Устройства</h2>
          <span class="badge">{{ orderedSessions.length }}</span>
        </div>
        <div v-if="remote.sessionsError && !orderedSessions.length" class="error-line">
          {{ remote.sessionsError }}
        </div>
        <div v-if="!orderedSessions.length" class="empty-panel">
          <Icon name="tv" :size="28" />
          <b>Нет активных устройств</b>
          <span>Запустите Vesper на другом устройстве с тем же пользователем Jellyfin.</span>
        </div>
        <div v-else class="device-list" role="tablist" aria-label="Устройства">
          <button
            v-for="session in orderedSessions"
            :key="session.id"
            class="device-tab"
            :class="{ selected: session.id === selectedSessionId }"
            type="button"
            role="tab"
            :aria-selected="session.id === selectedSessionId"
            @click="selectSession(session.id)"
          >
            <span class="device-dot" :class="sessionDotClass(session)" aria-hidden="true" />
            <span class="device-copy">
              <span class="device-name">{{ session.deviceName }}</span>
              <span class="device-state">
                {{ sessionStateText(session) }}
                <template v-if="session.nowPlaying"> · {{ session.nowPlaying.Name }}</template>
                <template v-else-if="!session.isSelf"> · {{ session.client }}</template>
              </span>
            </span>
          </button>
        </div>
      </aside>

      <section v-if="selectedSession" ref="panelRef" class="remote-panel">
        <header class="panel-head">
          <div class="panel-title">
            <span class="device-dot big" :class="sessionDotClass(selectedSession)" aria-hidden="true" />
            <div class="panel-title-copy">
              <div class="panel-device">{{ selectedSession.deviceName }}</div>
              <div class="panel-meta">
                {{ selectedSession.userName }} · {{ selectedSession.client }}
                <template v-if="selectedSession.isSelf"> · это устройство</template>
              </div>
            </div>
          </div>
          <span v-if="selectedSession.isSelf" class="badge ok">это устройство</span>
        </header>

        <div
          class="now-card"
          :class="{ paused: !!nowPlaying && selectedSession.isPaused, empty: !nowPlaying }"
        >
          <template v-if="nowPlaying">
            <div class="now-main">
              <div class="now-art">
                <img v-if="selectedArt" :src="selectedArt" alt="" />
                <Icon v-else :name="selectedIsAudio ? 'music' : 'film'" :size="21" />
              </div>
              <div class="now-copy">
                <div class="now-title">{{ nowPlaying.Name }}</div>
                <div v-if="selectedSubtitle" class="now-sub">{{ selectedSubtitle }}</div>
              </div>
              <span class="now-state">{{ selectedSession.isPaused ? 'Пауза' : 'Играет' }}</span>
            </div>
            <div class="seek-block">
              <input
                class="range seek-range"
                type="range"
                min="0"
                :max="durationSeconds"
                step="1"
                :value="positionSeconds"
                aria-label="Позиция воспроизведения"
                @input="onSeekInput"
                @change="onSeekCommit"
              />
              <div class="times">
                <span>{{ formatTicks(displayPositionTicks) }}</span>
                <span>{{ formatTicks(nowPlaying.RunTimeTicks) }}</span>
              </div>
            </div>
          </template>
          <div v-else class="now-empty">
            <Icon name="film" :size="21" />
            <span>Ничего не воспроизводится</span>
          </div>
        </div>

        <div class="transport">
          <button
            class="ctrl-btn"
            type="button"
            title="Предыдущий"
            aria-label="Предыдущий"
            @click="remote.playstate(selectedSession.id, 'PreviousTrack')"
          >
            <Icon name="prev" :size="20" />
            <span>Пред.</span>
          </button>
          <button
            class="ctrl-btn primary"
            type="button"
            :title="selectedPaused ? 'Продолжить' : 'Пауза'"
            :aria-label="selectedPaused ? 'Продолжить' : 'Пауза'"
            @click="remote.playstate(selectedSession.id, selectedPaused ? 'Unpause' : 'Pause')"
          >
            <Icon :name="selectedPaused ? 'play' : 'pause'" :size="22" />
            <span>{{ selectedPaused ? 'Играть' : 'Пауза' }}</span>
          </button>
          <button
            class="ctrl-btn"
            type="button"
            title="Следующий"
            aria-label="Следующий"
            @click="remote.playstate(selectedSession.id, 'NextTrack')"
          >
            <Icon name="next" :size="20" />
            <span>След.</span>
          </button>
          <button
            class="ctrl-btn"
            type="button"
            title="Стоп"
            aria-label="Стоп"
            @click="remote.playstate(selectedSession.id, 'Stop')"
          >
            <Icon name="stop" :size="17" />
            <span>Стоп</span>
          </button>
        </div>

        <div class="skip-row">
          <button
            class="ctrl-btn wide"
            type="button"
            :disabled="!nowPlaying"
            @click="seekSelectedRelative(-30)"
          >
            −30 секунд
          </button>
          <button
            class="ctrl-btn wide"
            type="button"
            :disabled="!nowPlaying"
            @click="seekSelectedRelative(30)"
          >
            +30 секунд
          </button>
        </div>

        <div v-if="!selectedSession.isSelf" class="panel-section actions-section">
          <button
            class="btn action-sync"
            :class="{ 'is-ready': syncAvailable }"
            type="button"
            :disabled="!syncAvailable || syncBusy"
            :title="syncCaption"
            @click="syncVideo"
          >
            <span v-if="syncBusy" class="spinner" />
            <Icon v-else name="sync" :size="19" />
            <span class="action-copy">
              <b>Синхронизировать видео</b>
              <small>{{ syncCaption }}</small>
            </span>
          </button>
          <button
            v-if="hasCurrent"
            class="btn action-transfer"
            type="button"
            :disabled="busy"
            :title="`Бесшовно передать очередь (${player.queue.length} элем.) на это устройство`"
            @click="sendCurrentTo(selectedSession, $event)"
          >
            <Icon name="cast" :size="17" />
            <span>Передать воспроизведение сюда ({{ player.queue.length }})</span>
          </button>
        </div>

        <div class="panel-section">
          <div class="sound-row">
            <button
              class="ctrl-btn"
              type="button"
              title="Тише"
              aria-label="Тише"
              @click="commandOnSession(selectedSession.id, 'VolumeDown')"
            >
              <Icon name="mute" :size="18" />
              <span>Тише</span>
            </button>
            <div class="volume-wrap">
              <div class="volume-head">
                <span>Громкость</span>
                <b>{{ hasVolume ? `${volumeValue}%` : '—' }}</b>
              </div>
              <input
                class="range volume-range"
                type="range"
                min="0"
                max="100"
                step="1"
                :value="volumeValue"
                :disabled="!hasVolume"
                aria-label="Громкость"
                @input="onVolumeInput"
                @change="onVolumeCommit"
              />
            </div>
            <button
              class="ctrl-btn"
              type="button"
              title="Громче"
              aria-label="Громче"
              @click="commandOnSession(selectedSession.id, 'VolumeUp')"
            >
              <Icon name="volume" :size="18" />
              <span>Громче</span>
            </button>
          </div>
          <div class="extras-row">
            <button
              class="ctrl-btn"
              :class="{ active: selectedSession.isMuted }"
              type="button"
              :title="selectedSession.isMuted ? 'Включить звук' : 'Выключить звук'"
              @click="commandOnSession(selectedSession.id, selectedSession.isMuted ? 'Unmute' : 'Mute')"
            >
              <Icon :name="selectedSession.isMuted ? 'volume' : 'mute'" :size="18" />
              <span>{{ selectedSession.isMuted ? 'Включить звук' : 'Без звука' }}</span>
            </button>
            <button
              class="ctrl-btn"
              type="button"
              title="Переключить полноэкранный режим"
              @click="commandOnSession(selectedSession.id, 'ToggleFullscreen')"
            >
              <Icon name="fullscreen" :size="18" />
              <span>Во весь экран</span>
            </button>
          </div>
        </div>

      </section>
    </div>

    <section class="card section syncplay-card" :class="{ 'tv-tab-hidden': tvRemoteTab !== 'syncplay' }">
      <div class="section-head">
        <h2><Icon name="queue" :size="18" /> SyncPlay</h2>
        <span v-if="group" class="badge ok">в группе</span>
        <span v-else class="badge">не в группе</span>
      </div>
      <p class="hint">
        Синхронное воспроизведение для нескольких устройств: позиция и пауза применяются у всех участников.
      </p>

      <div v-if="group" class="group-current">
        <div class="group-head">
          <div class="group-title">
            <div class="group-name">{{ group.groupName }}</div>
            <div class="group-meta">
              <span>Участники: {{ group.participants.length ? group.participants.join(', ') : '—' }}</span>
              <span>Ping: {{ Math.round(syncplay.snapshot.pingMs) }} мс</span>
            </div>
          </div>
          <span class="badge">{{ group.state ?? 'Idle' }}</span>
        </div>
        <button class="btn primary group-primary" type="button" @click="sendQueueToGroup">
          <Icon name="sync" :size="17" />
          Отправить очередь в группу
        </button>
        <div class="group-transport">
          <button class="ctrl-btn" type="button" @click="syncplay.pause()">
            <Icon name="pause" :size="18" />
            <span>Пауза</span>
          </button>
          <button class="ctrl-btn" type="button" @click="syncplay.unpause()">
            <Icon name="play" :size="18" />
            <span>Играть</span>
          </button>
          <button class="ctrl-btn" type="button" @click="syncplay.stop()">
            <Icon name="stop" :size="16" />
            <span>Стоп</span>
          </button>
          <button class="ctrl-btn" type="button" @click="groupSeekRelative(-30)">−30с</button>
          <button class="ctrl-btn" type="button" @click="groupSeekRelative(30)">+30с</button>
        </div>
        <div v-if="syncplay.snapshot.lastCommand" class="hint">
          Последняя команда: {{ syncplay.snapshot.lastCommand }}
        </div>
        <button class="btn danger leave-btn" type="button" @click="syncplay.leaveGroup()">
          Покинуть группу
        </button>
        <div v-if="syncplay.snapshot.error" class="error-line">{{ syncplay.snapshot.error }}</div>
      </div>

      <template v-else>
        <div class="syncplay-create">
          <input
            v-model="groupName"
            class="input"
            type="text"
            placeholder="Название группы, например «Гостиная»"
            @keydown.enter="createGroup"
          />
          <div class="syncplay-btns">
            <button class="btn primary" type="button" @click="createGroup">
              <Icon name="plus" :size="16" /> Создать группу
            </button>
            <button class="btn" type="button" @click="refreshGroups">
              <Icon name="refresh" :size="15" /> Обновить
            </button>
          </div>
        </div>

        <div v-if="groups.length" class="groups-list">
          <div v-for="g in groups" :key="g.groupId" class="group-row">
            <div class="group-row-copy">
              <div class="peer-name">{{ g.groupName }}</div>
              <div class="peer-platform">{{ g.state ?? 'Idle' }} · участников: {{ g.participants.length }}</div>
            </div>
            <button class="btn small primary" type="button" @click="syncplay.joinGroup(g.groupId)">
              Присоединиться
            </button>
          </div>
        </div>
        <div v-else class="hint">Групп пока нет — создайте первую.</div>
      </template>
    </section>

    <details
      class="card section relay-card"
      :class="{ 'tv-tab-hidden': tvRemoteTab !== 'relay' }"
      :open="relayExpanded || tvRemoteTab === 'relay'"
      @toggle="onRelayToggle"
    >
      <summary class="relay-summary">
        <span class="section-head relay-head">
          <h2><Icon name="link" :size="18" /> Резервный канал Relay</h2>
          <span v-if="relayState.connected" class="badge ok">подключён</span>
          <span v-else class="badge">опционально</span>
        </span>
        <Icon name="chevron-down" :size="16" class="summary-chev" />
      </summary>
      <div class="relay-body">
        <p class="hint">
          Нужен только для команд вне Jellyfin API. Обычный пульт выше работает без Relay.
        </p>
        <div class="relay-row">
          <input
            v-model="relayUrl"
            class="input"
            type="url"
            placeholder="ws://127.0.0.1:8787/ws"
            spellcheck="false"
            @keydown.enter="connectRelay"
          />
          <button v-if="!relayState.connected" class="btn primary" type="button" @click="connectRelay">
            <Icon name="power" :size="16" /> Подключить
          </button>
          <button v-else class="btn" type="button" @click="remote.disconnect()">
            <Icon name="close" :size="16" /> Отключить
          </button>
        </div>
        <div v-if="relayState.error" class="error-line">{{ relayState.error }}</div>
        <div v-if="relayState.room" class="hint room-line">
          Комната: <code>{{ relayState.room }}</code>
        </div>

        <div v-if="peers.length" class="peer-grid">
          <article v-for="peer in peers" :key="peer.peerId" class="peer-card">
            <header class="peer-head">
              <div class="peer-head-copy">
                <div class="peer-name">{{ peer.state?.deviceName ?? peer.deviceName }}</div>
                <div class="peer-platform">
                  {{ peer.state?.platform ?? peer.platform }} · {{ peer.peerId.slice(0, 14) }}
                </div>
              </div>
              <span class="badge" :class="peer.state ? 'ok' : ''">
                {{ peer.state ? 'на связи' : 'нет данных' }}
              </span>
            </header>
            <template v-if="peer.state">
              <div v-if="peer.state.nowPlaying" class="peer-now">
                <div class="np-title">{{ peer.state.nowPlaying.title }}</div>
                <div v-if="peer.state.nowPlaying.subtitle" class="np-sub">
                  {{ peer.state.nowPlaying.subtitle }}
                </div>
                <div class="progress-track np-progress">
                  <div class="progress-fill" :style="{ width: `${peerProgress(peer.peerId)}%` }" />
                </div>
                <div class="np-times">
                  <span>{{ formatTicks(peer.state.nowPlaying.positionTicks) }}</span>
                  <span>{{ formatTicks(peer.state.nowPlaying.durationTicks) }}</span>
                </div>
              </div>
              <div v-else class="np-empty">Ничего не воспроизводится</div>

              <div class="peer-transport">
                <button
                  class="ctrl-btn"
                  type="button"
                  title="Предыдущий"
                  aria-label="Предыдущий"
                  @click="send(peer.peerId, { action: 'previous' })"
                >
                  <Icon name="prev" :size="18" />
                </button>
                <button
                  class="ctrl-btn primary"
                  type="button"
                  :title="peer.state.paused || !peer.state.nowPlaying ? 'Играть' : 'Пауза'"
                  :aria-label="peer.state.paused || !peer.state.nowPlaying ? 'Играть' : 'Пауза'"
                  @click="send(peer.peerId, { action: peer.state.paused || !peer.state.nowPlaying ? 'play' : 'pause' })"
                >
                  <Icon :name="peer.state.paused || !peer.state.nowPlaying ? 'play' : 'pause'" :size="20" />
                </button>
                <button
                  class="ctrl-btn"
                  type="button"
                  title="Следующий"
                  aria-label="Следующий"
                  @click="send(peer.peerId, { action: 'next' })"
                >
                  <Icon name="next" :size="18" />
                </button>
                <button
                  class="ctrl-btn"
                  type="button"
                  title="Стоп"
                  aria-label="Стоп"
                  @click="send(peer.peerId, { action: 'stop' })"
                >
                  <Icon name="stop" :size="16" />
                </button>
              </div>
              <div class="skip-row">
                <button
                  class="ctrl-btn wide"
                  type="button"
                  @click="send(peer.peerId, { action: 'seek_relative', delta_ticks: -30 * TICKS_PER_SECOND })"
                >
                  −30 секунд
                </button>
                <button
                  class="ctrl-btn wide"
                  type="button"
                  @click="send(peer.peerId, { action: 'seek_relative', delta_ticks: 30 * TICKS_PER_SECOND })"
                >
                  +30 секунд
                </button>
              </div>
              <div class="extras-row">
                <button
                  class="ctrl-btn"
                  type="button"
                  @click="send(peer.peerId, { action: 'volume_down' })"
                >
                  <Icon name="mute" :size="16" /> Тише
                </button>
                <span class="vol-label">Громкость: {{ peer.state.volume }}%</span>
                <button
                  class="ctrl-btn"
                  type="button"
                  @click="send(peer.peerId, { action: 'volume_up' })"
                >
                  <Icon name="volume" :size="16" /> Громче
                </button>
                <button
                  class="ctrl-btn"
                  :class="{ active: peer.state.muted }"
                  type="button"
                  @click="send(peer.peerId, { action: 'set_mute', muted: !peer.state.muted })"
                >
                  <Icon :name="peer.state.muted ? 'volume' : 'mute'" :size="16" />
                  {{ peer.state.muted ? 'Включить звук' : 'Без звука' }}
                </button>
                <button
                  class="ctrl-btn"
                  :class="{ active: peer.state.fullscreen }"
                  type="button"
                  @click="send(peer.peerId, { action: 'set_fullscreen', enabled: !peer.state.fullscreen })"
                >
                  <Icon name="fullscreen" :size="16" /> Во весь экран
                </button>
              </div>
              <div class="hint peer-queue">
                Очередь: {{ peer.state.queueLen }}
                <template v-if="peer.state.nowPlaying?.itemType">
                  · {{ peer.state.nowPlaying.itemType }}
                </template>
              </div>
              <button
                v-if="hasCurrent"
                class="btn action-transfer"
                type="button"
                @click="send(peer.peerId, { action: 'open_item', item_id: player.current?.itemId ?? '', play: true })"
              >
                <Icon name="play" :size="13" /> Открыть текущее у него
              </button>
            </template>
            <div v-else class="hint">Состояние появится после первого опроса устройства.</div>
          </article>
        </div>
        <div v-else-if="relayState.connected" class="empty-panel compact">
          <Icon name="tv" :size="24" />
          <span>Других Vesper-устройств в комнате пока нет.</span>
        </div>
      </div>
    </details>
  </div>

  <Teleport to="body">
    <div
      v-if="flight"
      :key="flight.key"
      ref="flightEl"
      class="transfer-token"
      :class="{ audio: flight.audioOnly }"
      aria-hidden="true"
    >
      <span class="token-art">
        <img v-if="flight.artUrl" :src="flight.artUrl" alt="" />
        <Icon v-else :name="flight.audioOnly ? 'music' : 'film'" :size="18" />
      </span>
      <span class="token-copy">
        <span class="token-title">{{ flight.title }}</span>
        <span class="token-sub">переносим воспроизведение</span>
      </span>
    </div>
  </Teleport>
</template>

<style scoped lang="scss">
.tv-remote-tabs {
  display: none;
}
.remote-page {
  max-width: 1320px;
}
.remote-header {
  align-items: flex-start;
  margin-bottom: 16px;
}
.remote-sub {
  margin: 5px 0 0;
  font-size: 13px;
}
.refresh-btn {
  min-height: 44px;
  flex: none;
}

.remote-layout {
  display: grid;
  grid-template-columns: 292px minmax(0, 1fr);
  gap: 16px;
  align-items: start;
  margin-bottom: 16px;
}

.device-pane,
.remote-panel {
  background: var(--bg-elev);
  border: 1px solid var(--border);
  border-radius: var(--radius-l);
  min-width: 0;
}
.device-pane {
  padding: 14px;
  display: flex;
  flex-direction: column;
  gap: 10px;
}
.pane-head,
.section-head {
  display: flex;
  align-items: center;
  gap: 8px;
  flex-wrap: wrap;
}
.pane-head h2,
.section-head h2 {
  margin: 0;
  font-size: 15.5px;
  display: inline-flex;
  align-items: center;
  gap: 7px;
  letter-spacing: -0.01em;
}
.pane-head h2 :deep(svg),
.section-head h2 :deep(svg) {
  color: var(--accent-strong);
}
.pane-head .badge {
  margin-left: auto;
}

.device-list {
  display: flex;
  flex-direction: column;
  gap: 8px;
}
.device-tab {
  display: flex;
  align-items: center;
  gap: 10px;
  width: 100%;
  min-height: 56px;
  padding: 10px 12px;
  border-radius: 12px;
  border: 1px solid var(--border);
  background: var(--bg-elev-2);
  color: var(--text);
  text-align: left;
  cursor: pointer;
  touch-action: manipulation;
  -webkit-tap-highlight-color: transparent;
  transition:
    background-color 0.15s ease,
    border-color 0.15s ease;
}
.device-tab:hover {
  border-color: var(--border-strong);
  background: #1b2030;
}
.device-tab:active {
  background: #22283a;
}
.device-tab.selected {
  border-color: var(--accent);
  background: var(--accent-soft);
}
.device-dot {
  width: 9px;
  height: 9px;
  flex: none;
  border-radius: 50%;
  background: rgba(255, 255, 255, 0.18);
}
.device-dot.on {
  background: var(--success);
}
.device-dot.paused {
  background: var(--warning);
}
.device-dot.big {
  width: 11px;
  height: 11px;
}
.device-copy {
  display: flex;
  flex-direction: column;
  gap: 2px;
  min-width: 0;
  flex: 1;
}
.device-name {
  font-size: 14px;
  font-weight: 650;
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}
.device-state {
  font-size: 11.5px;
  color: var(--muted);
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}

.empty-panel {
  display: flex;
  flex-direction: column;
  align-items: center;
  gap: 8px;
  padding: 24px 14px;
  border: 1px dashed var(--border);
  border-radius: 12px;
  color: var(--muted);
  text-align: center;
  font-size: 13px;
}
.empty-panel b {
  color: var(--text);
  font-size: 14px;
}
.empty-panel.compact {
  flex-direction: row;
  justify-content: center;
  padding: 16px 12px;
}

.remote-panel {
  padding: 16px;
  display: flex;
  flex-direction: column;
  gap: 13px;
}
.panel-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 10px;
  min-width: 0;
}
.panel-title {
  display: flex;
  align-items: center;
  gap: 10px;
  min-width: 0;
}
.panel-title-copy {
  min-width: 0;
}
.panel-device {
  font-size: 17px;
  font-weight: 700;
  letter-spacing: -0.01em;
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}
.panel-meta {
  font-size: 12px;
  color: var(--muted);
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}

.now-card {
  display: flex;
  flex-direction: column;
  gap: 10px;
  padding: 12px;
  border-radius: 12px;
  border: 1px solid var(--border);
  background: var(--bg-elev-2);
}
.now-main {
  display: flex;
  align-items: center;
  gap: 11px;
  min-width: 0;
}
.now-art {
  width: 48px;
  height: 48px;
  flex: none;
  border-radius: 10px;
  overflow: hidden;
  display: grid;
  place-items: center;
  background: #0e121b;
  border: 1px solid var(--border);
  color: var(--muted);
}
.now-art img {
  width: 100%;
  height: 100%;
  object-fit: cover;
  display: block;
}
.now-copy {
  flex: 1;
  min-width: 0;
  display: flex;
  flex-direction: column;
  gap: 2px;
}
.now-title {
  font-size: 14.5px;
  font-weight: 650;
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}
.now-sub {
  font-size: 12px;
  color: var(--muted);
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}
.now-state {
  flex: none;
  padding: 3px 9px;
  border-radius: 999px;
  background: var(--surface);
  color: var(--text-dim);
  font-size: 11.5px;
  font-weight: 600;
}
.now-card.paused .now-state {
  color: var(--warning);
}
.now-empty {
  display: flex;
  align-items: center;
  justify-content: center;
  gap: 9px;
  min-height: 60px;
  color: var(--muted);
  font-size: 13.5px;
}
.seek-block {
  display: flex;
  flex-direction: column;
  gap: 4px;
}
.range {
  width: 100%;
  height: 36px;
  margin: 0;
  accent-color: var(--accent);
  background: transparent;
  touch-action: pan-y;
}
.times {
  display: flex;
  justify-content: space-between;
  font-size: 11.5px;
  color: var(--muted);
  font-variant-numeric: tabular-nums;
}

.transport {
  display: grid;
  grid-template-columns: repeat(4, minmax(0, 1fr));
  gap: 8px;
}
.skip-row {
  display: grid;
  grid-template-columns: repeat(2, minmax(0, 1fr));
  gap: 8px;
}
.ctrl-btn {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  gap: 6px;
  min-height: 50px;
  padding: 8px 10px;
  border-radius: 12px;
  border: 1px solid var(--border);
  background: var(--bg-elev-2);
  color: var(--text);
  font-size: 12.5px;
  font-weight: 600;
  line-height: 1.15;
  cursor: pointer;
  touch-action: manipulation;
  -webkit-tap-highlight-color: transparent;
  user-select: none;
  transition:
    background-color 0.15s ease,
    border-color 0.15s ease,
    color 0.15s ease;
}
.ctrl-btn:hover:not(:disabled) {
  background: #202535;
  border-color: var(--border-strong);
}
.ctrl-btn:active:not(:disabled) {
  background: #262c3e;
}
.ctrl-btn:disabled {
  opacity: 0.4;
  cursor: default;
}
.ctrl-btn.primary {
  background: var(--accent);
  border-color: var(--accent);
  color: var(--accent-ink);
  font-weight: 750;
}
.ctrl-btn.primary:hover:not(:disabled) {
  background: var(--accent-strong);
  border-color: var(--accent-strong);
}
.ctrl-btn.active {
  background: var(--accent-soft);
  border-color: var(--accent);
  color: var(--accent-strong);
}
.transport .ctrl-btn {
  flex-direction: column;
  min-height: 66px;
  padding: 8px 4px;
  gap: 4px;
}
.ctrl-btn.wide {
  min-height: 46px;
  font-size: 13.5px;
}

.panel-section {
  display: flex;
  flex-direction: column;
  gap: 10px;
  padding-top: 12px;
  border-top: 1px solid var(--border);
}
.sound-row {
  display: grid;
  grid-template-columns: auto minmax(0, 1fr) auto;
  gap: 8px;
  align-items: center;
}
.sound-row .ctrl-btn {
  flex-direction: column;
  min-width: 62px;
  min-height: 54px;
  padding: 6px 8px;
}
.volume-wrap {
  min-width: 0;
  display: flex;
  flex-direction: column;
  gap: 1px;
}
.volume-head {
  display: flex;
  justify-content: space-between;
  align-items: center;
  font-size: 12px;
  color: var(--muted);
}
.volume-head b {
  color: var(--text);
  font-size: 12.5px;
  font-variant-numeric: tabular-nums;
}
.extras-row {
  display: grid;
  grid-template-columns: repeat(2, minmax(0, 1fr));
  gap: 8px;
}
.extras-row .ctrl-btn {
  min-height: 46px;
}
.actions-section {
  gap: 10px;
}
.action-sync {
  width: 100%;
  min-height: 64px;
  justify-content: flex-start;
  text-align: left;
  padding: 10px 14px;
  border-radius: 12px;
  gap: 11px;
  background: var(--bg-elev-2);
  border-color: var(--border);
  white-space: normal;
}
.action-sync.is-ready {
  border-color: rgba(var(--accent-rgb), 0.55);
  background: var(--accent-soft);
}
.action-sync:hover:not(:disabled) {
  border-color: var(--accent);
}
.action-sync:disabled {
  opacity: 0.55;
}
.action-copy {
  display: flex;
  flex-direction: column;
  align-items: flex-start;
  gap: 2px;
  min-width: 0;
}
.action-copy b {
  font-size: 14px;
  font-weight: 700;
}
.action-copy small {
  font-size: 11.5px;
  color: var(--text-dim);
  font-weight: 500;
  line-height: 1.3;
  white-space: normal;
}
.action-sync:not(.is-ready) .action-copy small {
  color: var(--muted);
}
.action-transfer {
  width: 100%;
  min-height: 48px;
  border-radius: 12px;
  font-size: 13.5px;
  gap: 8px;
  white-space: normal;
}

.section {
  margin-bottom: 16px;
  display: flex;
  flex-direction: column;
  gap: 12px;
}
.section.card {
  padding: 16px;
  box-shadow: none;
}
.hint {
  font-size: 12.5px;
  line-height: 1.45;
}
.section > .hint {
  margin: 0;
}
.error-line {
  padding: 8px 11px;
  border-radius: 10px;
  border: 1px solid rgba(255, 92, 122, 0.35);
  background: rgba(255, 92, 122, 0.09);
  color: #ffb3c1;
  font-size: 13px;
}
code {
  font-family: var(--mono);
  font-size: 12.5px;
  background: rgba(255, 255, 255, 0.07);
  padding: 1px 6px;
  border-radius: 6px;
}

/* SyncPlay */
.group-current {
  display: flex;
  flex-direction: column;
  gap: 10px;
  padding: 13px;
  border-radius: 12px;
  background: var(--bg-elev-2);
  border: 1px solid var(--border);
}
.group-head {
  display: flex;
  align-items: flex-start;
  justify-content: space-between;
  gap: 10px;
}
.group-title {
  min-width: 0;
}
.group-name {
  font-size: 16px;
  font-weight: 700;
}
.group-meta {
  display: flex;
  flex-wrap: wrap;
  gap: 4px 12px;
  margin-top: 3px;
  font-size: 12.5px;
  color: var(--text-dim);
}
.group-primary {
  width: 100%;
  min-height: 48px;
  font-size: 14px;
}
.group-transport {
  display: grid;
  grid-template-columns: repeat(5, minmax(0, 1fr));
  gap: 7px;
}
.group-transport .ctrl-btn {
  flex-direction: column;
  min-height: 54px;
  padding: 6px 4px;
  gap: 3px;
  font-size: 11.5px;
}
.leave-btn {
  align-self: flex-start;
  min-height: 40px;
}
.syncplay-create {
  display: flex;
  flex-direction: column;
  gap: 8px;
}
.syncplay-btns {
  display: flex;
  gap: 8px;
  flex-wrap: wrap;
}
.syncplay-btns .btn,
.group-row .btn,
.relay-row .btn {
  min-height: 44px;
}
.groups-list {
  display: flex;
  flex-direction: column;
  gap: 8px;
}
.group-row {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 10px;
  padding: 10px 12px;
  border-radius: 12px;
  background: var(--bg-elev-2);
  border: 1px solid var(--border);
}
.group-row-copy {
  min-width: 0;
}

/* Relay */
.relay-card {
  padding: 0 !important;
  gap: 0;
}
.relay-summary {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 10px;
  padding: 14px 16px;
  cursor: pointer;
  list-style: none;
  user-select: none;
  touch-action: manipulation;
}
.relay-summary::-webkit-details-marker {
  display: none;
}
.relay-head {
  gap: 8px;
}
.relay-head h2 {
  font-size: 15.5px;
}
.summary-chev {
  color: var(--muted);
  transition: transform 0.18s ease;
  flex: none;
}
.relay-card[open] .summary-chev {
  transform: rotate(180deg);
}
.relay-body {
  display: flex;
  flex-direction: column;
  gap: 12px;
  padding: 0 16px 16px;
  border-top: 1px solid var(--border);
  padding-top: 13px;
}
.relay-row {
  display: flex;
  gap: 8px;
  flex-wrap: wrap;
}
.relay-row .input {
  flex: 1;
  min-width: 0;
  min-height: 44px;
}
.room-line {
  word-break: break-all;
}

.peer-grid {
  display: grid;
  grid-template-columns: repeat(auto-fill, minmax(300px, 1fr));
  gap: 12px;
}
.peer-card {
  display: flex;
  flex-direction: column;
  gap: 10px;
  padding: 13px;
  border-radius: 12px;
  background: var(--bg-elev-2);
  border: 1px solid var(--border);
  min-width: 0;
}
.peer-head {
  display: flex;
  align-items: flex-start;
  justify-content: space-between;
  gap: 8px;
}
.peer-head-copy {
  min-width: 0;
}
.peer-name {
  font-size: 14px;
  font-weight: 650;
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}
.peer-platform {
  margin-top: 2px;
  font-size: 12px;
  color: var(--muted);
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}
.peer-now {
  display: flex;
  flex-direction: column;
  gap: 4px;
  min-width: 0;
}
.peer-transport {
  display: grid;
  grid-template-columns: repeat(4, minmax(0, 1fr));
  gap: 7px;
}
.peer-transport .ctrl-btn {
  min-height: 48px;
}
.peer-queue {
  margin: 0;
}
.vol-label {
  align-self: center;
  text-align: center;
  font-size: 12px;
  color: var(--text-dim);
  white-space: nowrap;
}
.np-title {
  font-size: 14px;
  font-weight: 600;
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}
.np-sub {
  font-size: 12px;
  color: var(--muted);
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}
.np-progress {
  margin-top: 4px;
}
.np-times {
  display: flex;
  justify-content: space-between;
  font-size: 11.5px;
  color: var(--muted);
  font-variant-numeric: tabular-nums;
}
.np-empty {
  padding: 4px 0;
  font-size: 13px;
  color: var(--muted);
}

/* Flying content token: morphs from the player bar into the target panel */
.transfer-token {
  position: fixed;
  left: 0;
  top: 0;
  z-index: 305;
  display: flex;
  align-items: center;
  gap: 10px;
  width: 248px;
  height: 72px;
  padding: 9px 16px 9px 9px;
  border-radius: 12px;
  background: #10131c;
  border: 1px solid rgba(255, 255, 255, 0.16);
  opacity: 0;
  pointer-events: none;
  will-change: transform, opacity, filter;
}
.token-art {
  width: 52px;
  height: 52px;
  flex: none;
  display: grid;
  place-items: center;
  border-radius: 10px;
  overflow: hidden;
  background: var(--bg-elev-2);
  color: var(--text-dim);
}
.transfer-token.audio .token-art,
.transfer-token.audio .token-art img {
  border-radius: 50%;
}
.token-art img {
  width: 100%;
  height: 100%;
  object-fit: cover;
  display: block;
}
.token-copy {
  min-width: 0;
  display: flex;
  flex-direction: column;
  gap: 2px;
}
.token-title {
  font-size: 12.5px;
  font-weight: 680;
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}
.token-sub {
  font-size: 10.5px;
  color: var(--text-dim);
  white-space: nowrap;
}

@media (max-width: 820px) {
  .remote-header {
    flex-wrap: nowrap;
    align-items: center;
    gap: 10px;
    margin-bottom: 12px;
  }
  .remote-header > div {
    min-width: 0;
    flex: 1;
  }
  .remote-sub {
    display: none;
  }
  .refresh-btn {
    padding: 10px 13px;
  }
  .remote-layout {
    grid-template-columns: 1fr;
    gap: 12px;
  }
  .device-pane {
    background: transparent;
    border: 0;
    border-radius: 0;
    padding: 0;
    gap: 8px;
  }
  .device-pane .pane-head {
    padding: 0 2px;
  }
  .device-list {
    flex-direction: row;
    overflow-x: auto;
    gap: 8px;
    padding: 2px 2px 6px;
    scrollbar-width: none;
    -webkit-overflow-scrolling: touch;
  }
  .device-list::-webkit-scrollbar {
    display: none;
  }
  .device-tab {
    flex: 0 0 auto;
    width: auto;
    min-width: 156px;
    max-width: 220px;
    min-height: 60px;
  }
  .remote-panel {
    padding: 14px;
  }
  .group-transport {
    grid-template-columns: repeat(5, minmax(0, 1fr));
  }
}

@media (max-width: 560px) {
  .transport .ctrl-btn {
    min-height: 70px;
  }
  .ctrl-btn {
    min-height: 52px;
  }
  .range {
    height: 44px;
  }
  .group-transport {
    grid-template-columns: repeat(3, minmax(0, 1fr));
  }
  .peer-grid {
    grid-template-columns: 1fr;
  }
  .panel-device {
    font-size: 16px;
  }
  .section.card {
    padding: 14px;
  }
  .relay-summary {
    padding: 13px 14px;
  }
  .relay-body {
    padding: 12px 14px 14px;
  }
}

@media (pointer: coarse) {
  .ctrl-btn,
  .btn,
  .device-tab {
    min-height: 48px;
  }
  .transport .ctrl-btn {
    min-height: 70px;
  }
  .range {
    height: 44px;
  }
}

/* Android TV: flat remote canvas with top tabs (no card boxes, no page scroll) */
:global(html.platform-bigpicture .remote-page) {
  max-width: none;
  overflow: hidden;
  padding: 0 28px 10px;
  gap: 0;
}
:global(html.platform-bigpicture .remote-page .remote-header) {
  align-items: center;
  margin: 0 0 4px;
  flex: none;
}
:global(html.platform-bigpicture .remote-page .remote-header h1) {
  font-size: 28px;
}
:global(html.platform-bigpicture .remote-page .remote-sub) {
  display: none;
}
:global(html.platform-bigpicture .remote-page .refresh-btn) {
  min-height: 38px;
  background: transparent;
  border-color: transparent;
}
:global(html.platform-bigpicture .remote-page .tv-remote-tabs) {
  display: flex;
  align-items: center;
  gap: 22px;
  flex: 1 1 auto;
  height: 42px;
  margin: 0 0 0 18px;
  padding-bottom: 2px;
  border-bottom: none;
}
:global(html.platform-bigpicture .remote-page .tv-remote-tab) {
  height: 38px;
  padding: 0 0 4px;
  border: none;
  border-bottom: 2px solid transparent;
  border-radius: 0;
  background: transparent;
  color: rgba(255, 255, 255, 0.56);
  font-size: 12.5px;
  font-weight: 650;
  letter-spacing: 0.05em;
  text-transform: uppercase;
  white-space: nowrap;
}
:global(html.platform-bigpicture .remote-page .tv-remote-tab.active) {
  color: #fff;
  border-bottom-color: var(--accent);
}
:global(html.platform-bigpicture .remote-page .tv-tab-hidden) {
  display: none !important;
}
:global(html.platform-bigpicture .remote-page .remote-layout) {
  display: flex;
  flex-direction: column;
  align-items: stretch;
  gap: 5px;
  margin: 0;
  flex: 1 1 auto;
  min-height: 0;
  overflow: hidden;
}
:global(html.platform-bigpicture .remote-page .device-pane) {
  flex: none;
  background: transparent;
  border: none;
  border-radius: 0;
  padding: 0;
  gap: 0;
  min-height: 0;
}
:global(html.platform-bigpicture .remote-page .pane-head) {
  display: none;
}
:global(html.platform-bigpicture .remote-page .device-list) {
  display: flex;
  flex-direction: row;
  gap: 6px;
  padding: 2px 2px 4px;
  overflow-x: auto;
  scrollbar-width: none;
}
:global(html.platform-bigpicture .remote-page .device-list::-webkit-scrollbar) {
  display: none;
}
:global(html.platform-bigpicture .remote-page .device-tab) {
  flex: 0 0 auto;
  width: auto;
  min-width: 170px;
  max-width: 250px;
  min-height: 40px;
  padding: 4px 8px;
  border: none;
  border-bottom: 2px solid transparent;
  border-radius: 0;
  background: transparent;
}
:global(html.platform-bigpicture .remote-page .device-tab.selected) {
  background: transparent;
  border-bottom-color: var(--accent);
}
:global(html.platform-bigpicture .remote-page .device-name) {
  font-size: 13.5px;
}
:global(html.platform-bigpicture .remote-page .device-state) {
  font-size: 11px;
}
:global(html.platform-bigpicture .remote-page .remote-panel) {
  flex: 1 1 auto;
  min-height: 0;
  background: transparent;
  border: none;
  border-radius: 0;
  padding: 2px 0 0;
  gap: 5px;
  overflow: hidden;
}
:global(html.platform-bigpicture .remote-page .remote-panel::-webkit-scrollbar) {
  display: none;
}
:global(html.platform-bigpicture .remote-page .panel-head) {
  display: none;
}
:global(html.platform-bigpicture .remote-page .now-card) {
  flex-direction: row;
  align-items: center;
  gap: 14px;
  padding: 0;
  border: none;
  border-radius: 0;
  background: transparent;
}
:global(html.platform-bigpicture .remote-page .now-main) {
  flex: 1 1 55%;
  gap: 10px;
}
:global(html.platform-bigpicture .remote-page .now-art) {
  width: 44px;
  height: 44px;
  border-radius: 8px;
  background: transparent;
}
:global(html.platform-bigpicture .remote-page .now-title) {
  font-size: 15px;
}
:global(html.platform-bigpicture .remote-page .now-state) {
  background: transparent;
  border: 1px solid var(--border);
  padding: 2px 8px;
}
:global(html.platform-bigpicture .remote-page .now-empty) {
  flex: 1;
  justify-content: flex-start;
  min-height: 44px;
}
:global(html.platform-bigpicture .remote-page .seek-block) {
  flex: 1 1 45%;
  gap: 0;
}
:global(html.platform-bigpicture .remote-page .range) {
  height: 26px;
}
:global(html.platform-bigpicture .remote-page .times) {
  font-size: 11px;
}
:global(html.platform-bigpicture .remote-page .transport) {
  gap: 6px;
}
:global(html.platform-bigpicture .remote-page .transport .ctrl-btn) {
  flex-direction: row;
  min-height: 42px;
  padding: 5px 8px;
  gap: 7px;
  background: transparent;
  border-color: var(--border);
  border-radius: 8px;
}
:global(html.platform-bigpicture .remote-page .transport .ctrl-btn.primary) {
  background: var(--accent);
  border-color: var(--accent);
  color: var(--accent-ink);
}
:global(html.platform-bigpicture .remote-page .ctrl-btn.wide) {
  min-height: 32px;
}
:global(html.platform-bigpicture .remote-page .skip-row) {
  gap: 6px;
}
:global(html.platform-bigpicture .remote-page .actions-section) {
  flex-direction: row;
  gap: 6px;
  padding-top: 5px;
}
:global(html.platform-bigpicture .remote-page .action-sync) {
  flex: 1 1 55%;
  width: auto;
  min-height: 40px;
  padding: 4px 10px;
  gap: 8px;
  border-radius: 8px;
  background: transparent;
  border-color: var(--border);
}
:global(html.platform-bigpicture .remote-page .action-sync.is-ready) {
  background: rgba(245, 197, 24, 0.08);
  border-color: rgba(245, 197, 24, 0.45);
}
:global(html.platform-bigpicture .remote-page .action-copy b) {
  font-size: 12.5px;
}
:global(html.platform-bigpicture .remote-page .action-copy small) {
  display: none;
}
:global(html.platform-bigpicture .remote-page .action-transfer) {
  flex: 1 1 45%;
  width: auto;
  min-height: 40px;
  padding: 4px 10px;
  font-size: 12px;
  border-radius: 8px;
  background: transparent;
  border-color: var(--border);
}
:global(html.platform-bigpicture .remote-page .panel-section) {
  padding-top: 5px;
  gap: 5px;
}
:global(html.platform-bigpicture .remote-page .sound-row) {
  gap: 6px;
}
:global(html.platform-bigpicture .remote-page .sound-row .ctrl-btn) {
  flex-direction: row;
  min-width: 0;
  min-height: 36px;
  padding: 3px 10px;
  gap: 6px;
  background: transparent;
  border-color: var(--border);
  border-radius: 8px;
}
:global(html.platform-bigpicture .remote-page .volume-head) {
  font-size: 11.5px;
}
:global(html.platform-bigpicture .remote-page .extras-row) {
  gap: 6px;
}
:global(html.platform-bigpicture .remote-page .extras-row .ctrl-btn) {
  min-height: 34px;
  background: transparent;
  border-color: var(--border);
  border-radius: 8px;
}
:global(html.platform-bigpicture .remote-page .section.card) {
  flex: 1 1 auto;
  min-height: 0;
  margin: 0;
  padding: 0;
  border: none;
  border-radius: 0;
  background: transparent;
  gap: 9px;
  overflow-y: auto;
  scrollbar-width: none;
}
:global(html.platform-bigpicture .remote-page .section.card::-webkit-scrollbar) {
  display: none;
}
:global(html.platform-bigpicture .remote-page .section-head h2) {
  font-size: 16px;
}
:global(html.platform-bigpicture .remote-page .section > .hint) {
  max-width: 780px;
}
:global(html.platform-bigpicture .remote-page .syncplay-create) {
  flex-direction: row;
  align-items: center;
  gap: 8px;
}
:global(html.platform-bigpicture .remote-page .syncplay-create .input) {
  flex: 1;
  min-width: 0;
}
:global(html.platform-bigpicture .remote-page .syncplay-btns) {
  flex: none;
  flex-wrap: nowrap;
}
:global(html.platform-bigpicture .remote-page .syncplay-btns .btn) {
  min-height: 42px;
}
:global(html.platform-bigpicture .remote-page .group-current) {
  background: transparent;
  border: none;
  border-radius: 0;
  padding: 0;
}
:global(html.platform-bigpicture .remote-page .group-transport .ctrl-btn) {
  background: transparent;
  border-color: var(--border);
  border-radius: 8px;
}
:global(html.platform-bigpicture .remote-page .relay-card) {
  padding: 0 !important;
}
:global(html.platform-bigpicture .remote-page .relay-summary) {
  padding: 0 0 8px;
  border-bottom: 1px solid var(--border);
}
:global(html.platform-bigpicture .remote-page .relay-head h2) {
  font-size: 15px;
}
:global(html.platform-bigpicture .remote-page .relay-body) {
  padding: 10px 0 0;
  border-top: none;
}
:global(html.platform-bigpicture .remote-page .relay-row .input) {
  min-height: 42px;
}
:global(html.platform-bigpicture .remote-page .peer-grid) {
  grid-template-columns: repeat(2, minmax(0, 1fr));
}
:global(html.platform-bigpicture .remote-page .peer-card) {
  background: transparent;
  border: none;
  border-bottom: 1px solid var(--border);
  border-radius: 0;
  padding: 8px 2px;
}
</style>
