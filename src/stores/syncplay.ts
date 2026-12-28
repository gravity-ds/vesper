import { defineStore } from 'pinia';
import { ref } from 'vue';
import { listen } from '@tauri-apps/api/event';
import { api } from '@/lib/api';
import type { SyncPlaySnapshot } from '@/lib/types';
import { useUiStore } from './ui';

export const useSyncPlayStore = defineStore('syncplay', () => {
  const snapshot = ref<SyncPlaySnapshot>({
    group: null,
    groups: [],
    pingMs: 50,
  });
  const initialized = ref(false);

  async function init() {
    if (initialized.value) return;
    initialized.value = true;
    try {
      snapshot.value = await api.syncplayStatus();
    } catch {
      /* ignore outside Tauri */
    }
    try {
      await listen<SyncPlaySnapshot>('syncplay://status', (event) => {
        snapshot.value = event.payload;
      });
      await listen<{ command: string; positionTicks: number; ok: boolean; error?: string | null }>(
        'syncplay://applied',
        (event) => {
          if (!event.payload.ok) {
            useUiStore().toast(
              `SyncPlay (${event.payload.command}): ${event.payload.error ?? 'ошибка'}`,
              'error',
              5000,
            );
          }
        },
      );
    } catch {
      /* ignore outside Tauri */
    }
  }

  async function guard<T>(p: Promise<T>): Promise<T | null> {
    try {
      return await p;
    } catch (e) {
      useUiStore().toast(e instanceof Error ? e.message : String(e), 'error', 5500);
      return null;
    }
  }

  async function createGroup(name: string) {
    const res = await guard(api.syncplayCreateGroup(name));
    if (res) snapshot.value = res;
  }

  async function joinGroup(groupId: string) {
    const res = await guard(api.syncplayJoinGroup(groupId));
    if (res) snapshot.value = res;
  }

  async function leaveGroup() {
    const res = await guard(api.syncplayLeaveGroup());
    if (res) snapshot.value = res;
  }

  async function refreshGroups() {
    const res = await guard(api.syncplayRefreshGroups());
    if (res) snapshot.value = res;
  }

  async function refreshStatus() {
    try {
      snapshot.value = await api.syncplayStatus();
    } catch {
      /* ignore */
    }
  }

  async function pause() {
    await guard(api.syncplayPause());
  }

  async function unpause() {
    await guard(api.syncplayUnpause());
  }

  async function stop() {
    await guard(api.syncplayStop());
  }

  async function seek(positionTicks: number) {
    await guard(api.syncplaySeek(positionTicks));
  }

  async function sendQueueToGroup(
    itemIds: string[],
    playingItemPosition = 0,
    startPositionTicks = 0,
  ) {
    const res = await guard(api.syncplaySetNewQueue(itemIds, playingItemPosition, startPositionTicks));
    if (res !== null) {
      useUiStore().toast('Очередь отправлена в группу SyncPlay', 'success');
    }
  }

  return {
    snapshot,
    init,
    createGroup,
    joinGroup,
    leaveGroup,
    refreshGroups,
    refreshStatus,
    pause,
    unpause,
    stop,
    seek,
    sendQueueToGroup,
  };
});
