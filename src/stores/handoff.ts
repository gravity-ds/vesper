import { defineStore } from 'pinia';
import { computed, ref } from 'vue';
import { listen } from '@tauri-apps/api/event';
import { api } from '@/lib/api';
import type { HandoffStatusEvent, SessionView } from '@/lib/types';
import { usePlayerStore } from './player';
import { useUiStore } from './ui';

export type WheelOpenOptions = {
  mode?: 'hold' | 'click';
  x?: number;
  y?: number;
};

/**
 * Global source-side state for the Jellyfin-native hand-off: the status HUD,
 * target discovery, the radial device picker (hotkey T / player buttons) and
 * the start call. Target-side visuals live in `HandoffReceiver.vue`.
 */
export const useHandoffStore = defineStore('handoff', () => {
  const status = ref<HandoffStatusEvent | null>(null);
  const starting = ref(false);
  const busy = computed(() => starting.value || !!status.value);
  const sentToId = ref<string | null>(null);

  const sessions = ref<SessionView[]>([]);
  const sessionsLoading = ref(false);
  const sessionsError = ref<string | null>(null);

  const wheelOpen = ref(false);
  const wheelMode = ref<'hold' | 'click'>('click');
  const wheelPos = ref({ x: 0, y: 0 });

  let sentTimer: number | null = null;
  let wheelRefreshTimer: number | null = null;
  let initPromise: Promise<void> | null = null;

  function clearSent() {
    if (sentTimer != null) {
      window.clearTimeout(sentTimer);
      sentTimer = null;
    }
    sentToId.value = null;
  }

  function onStatus(event: HandoffStatusEvent) {
    if (event.phase === 'done') {
      status.value = null;
      if (sentTimer != null) window.clearTimeout(sentTimer);
      sentToId.value = event.targetSessionId;
      sentTimer = window.setTimeout(() => {
        sentTimer = null;
        sentToId.value = null;
      }, 1100);
      // The progress HUD itself shows the completed state; no duplicate toast.
    } else if (event.phase === 'failed') {
      status.value = null;
      clearSent();
      useUiStore().toast(
        event.error || event.stage || 'Не удалось передать воспроизведение',
        'error',
        6500,
      );
    } else {
      clearSent();
      status.value = event;
    }
  }

  function init(): Promise<void> {
    if (!initPromise) {
      initPromise = (async () => {
        try {
          await listen<HandoffStatusEvent>('handoff://status', (event) => {
            onStatus(event.payload);
          });
        } catch {
          /* ignore outside Tauri */
        }
      })();
    }
    return initPromise;
  }

  async function refreshSessions() {
    sessionsLoading.value = true;
    try {
      const overview = await api.remoteSessions();
      sessions.value = overview.sessions.filter(
        (session) => !session.isSelf && session.supportsRemoteControl,
      );
      sessionsError.value = null;
    } catch (e) {
      sessionsError.value = e instanceof Error ? e.message : String(e);
    } finally {
      sessionsLoading.value = false;
    }
  }

  function clampWheelPos(x: number, y: number) {
    const padX = Math.min(216, window.innerWidth / 2);
    const padY = Math.min(216, window.innerHeight / 2);
    return {
      x: Math.min(Math.max(x, padX), Math.max(padX, window.innerWidth - padX)),
      y: Math.min(Math.max(y, padY), Math.max(padY, window.innerHeight - padY)),
    };
  }

  function openWheel(options: WheelOpenOptions = {}): boolean {
    if (busy.value) return false;
    const player = usePlayerStore();
    if (!player.current) return false;
    wheelMode.value = options.mode ?? 'click';
    const x = options.x ?? window.innerWidth / 2;
    const y = options.y ?? window.innerHeight / 2;
    wheelPos.value = clampWheelPos(x, y);
    wheelOpen.value = true;
    void refreshSessions();
    if (wheelRefreshTimer != null) window.clearInterval(wheelRefreshTimer);
    wheelRefreshTimer = window.setInterval(() => {
      if (wheelOpen.value) void refreshSessions();
    }, 1600);
    return true;
  }

  function closeWheel() {
    wheelOpen.value = false;
    if (wheelRefreshTimer != null) {
      window.clearInterval(wheelRefreshTimer);
      wheelRefreshTimer = null;
    }
  }

  async function transferTo(session: SessionView): Promise<boolean> {
    if (busy.value) return false;
    const player = usePlayerStore();
    if (!player.current) {
      useUiStore().toast('Сейчас ничего не воспроизводится', 'info');
      return false;
    }
    starting.value = true;
    clearSent();
    status.value = {
      id: '',
      phase: 'preparing',
      targetSessionId: session.id,
      targetDevice: session.deviceName,
      title: player.current.title,
      stage: 'Готовим приёмник…',
      progress: 14,
      positionTicks: player.status.positionTicks,
      durationTicks: player.status.durationTicks || player.current.durationTicks || 0,
      error: null,
    };
    try {
      await api.handoffStart(session.id);
      return true;
    } catch (e) {
      status.value = null;
      useUiStore().toast(e instanceof Error ? e.message : String(e), 'error', 6500);
      return false;
    } finally {
      starting.value = false;
    }
  }

  return {
    status,
    busy,
    sentToId,
    sessions,
    sessionsLoading,
    sessionsError,
    wheelOpen,
    wheelMode,
    wheelPos,
    init,
    refreshSessions,
    openWheel,
    closeWheel,
    transferTo,
  };
});
