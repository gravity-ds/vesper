import { defineStore } from 'pinia';
import { ref } from 'vue';
import { listen } from '@tauri-apps/api/event';
import { api } from '@/lib/api';
import type { RelayStatus, RemoteAck, RemoteCommand, SessionView } from '@/lib/types';
import { useUiStore } from './ui';

export const useRemoteStore = defineStore('remote', () => {
  const relay = ref<RelayStatus>({
    configured: false,
    connected: false,
    peers: [],
  });
  const sessions = ref<SessionView[]>([]);
  const sessionsError = ref<string | null>(null);
  const acks = ref<RemoteAck[]>([]);
  const initialized = ref(false);

  async function init() {
    if (initialized.value) return;
    initialized.value = true;
    try {
      relay.value = await api.remoteStatus();
    } catch {
      /* ignore outside Tauri */
    }
    try {
      await listen<RelayStatus>('remote://status', (event) => {
        relay.value = event.payload;
      });
      await listen<RemoteAck>('remote://ack', (event) => {
        acks.value = [event.payload, ...acks.value].slice(0, 8);
        if (!event.payload.ok) {
          useUiStore().toast(`Пульт: ${event.payload.error ?? 'команда не выполнена'}`, 'error');
        }
      });
      await listen<{ from: string; label: string; ok: boolean; error?: string | null }>(
        'remote://command',
        (event) => {
          const p = event.payload;
          if (p.ok) {
            useUiStore().toast(`Команда «${p.label}» выполнена`, 'success');
          } else {
            useUiStore().toast(`Команда «${p.label}»: ${p.error ?? 'ошибка'}`, 'error', 6000);
          }
        },
      );
    } catch {
      /* ignore outside Tauri */
    }
  }

  async function refreshSessions() {
    try {
      const overview = await api.remoteSessions();
      sessions.value = overview.sessions;
      relay.value = overview.relay;
      sessionsError.value = null;
    } catch (e) {
      sessionsError.value = e instanceof Error ? e.message : String(e);
      try {
        relay.value = await api.remoteStatus();
      } catch {
        /* ignore */
      }
    }
  }

  async function connect(url?: string | null) {
    try {
      relay.value = await api.remoteConnect(url ?? null);
      return true;
    } catch (e) {
      useUiStore().toast(e instanceof Error ? e.message : String(e), 'error', 6000);
      return false;
    }
  }

  async function disconnect() {
    try {
      relay.value = await api.remoteDisconnect();
    } catch (e) {
      useUiStore().toast(String(e), 'error');
    }
  }

  async function sendCommand(peerId: string, command: RemoteCommand) {
    try {
      const id = await api.remoteSendCommand(peerId, command);
      return id;
    } catch (e) {
      useUiStore().toast(e instanceof Error ? e.message : String(e), 'error', 5000);
      return null;
    }
  }

  async function generalCommand(
    sessionId: string,
    command: string,
    args: Record<string, string> = {},
  ) {
    try {
      await api.remoteCommandOnSession(sessionId, command, args);
      return true;
    } catch (e) {
      useUiStore().toast(e instanceof Error ? e.message : String(e), 'error', 5000);
      return false;
    }
  }

  async function playstate(
    sessionId: string,
    command: string,
    seekPositionTicks: number | null = null,
  ): Promise<boolean> {
    try {
      await api.remotePlaystateOnSession(sessionId, command, seekPositionTicks);
      return true;
    } catch (e) {
      useUiStore().toast(e instanceof Error ? e.message : String(e), 'error', 5000);
      return false;
    }
  }

  async function playOnSession(
    sessionId: string,
    itemIds: string[],
    playCommand = 'PlayNow',
    startPositionTicks: number | null = null,
    startIndex: number | null = null,
  ) {
    try {
      await api.remotePlayOnSession(
        sessionId,
        itemIds,
        startPositionTicks,
        playCommand,
        null,
        startIndex,
      );
      return true;
    } catch {
      // Callers handle the failure (the transfer overlay rolls local playback
      // back), so keep this store method silent.
      return false;
    }
  }

  return {
    relay,
    sessions,
    sessionsError,
    acks,
    init,
    refreshSessions,
    connect,
    disconnect,
    sendCommand,
    generalCommand,
    playstate,
    playOnSession,
  };
});
