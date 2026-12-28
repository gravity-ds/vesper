import { defineStore } from 'pinia';
import { computed, ref } from 'vue';
import { listen } from '@tauri-apps/api/event';
import { api } from '@/lib/api';
import type {
  QbAddResult,
  RutrackerConfig,
  RutrackerConfigView,
  RutrackerRelease,
  RutrackerStatus,
  RutrackerTrackedSeries,
  RutrackerTrackingAddOptions,
  RutrackerTrackingCheckResult,
} from '@/lib/types';
import { useUiStore } from './ui';

function errText(e: unknown): string {
  return e instanceof Error ? e.message : String(e);
}

export const useRutrackerStore = defineStore('rutracker', () => {
  const ui = useUiStore();

  const configView = ref<RutrackerConfigView | null>(null);
  const status = ref<RutrackerStatus>({
    configured: false,
    hasPassword: false,
    loggedIn: false,
    username: null,
    checking: false,
    error: null,
  });
  const tracking = ref<RutrackerTrackedSeries[]>([]);

  const results = ref<RutrackerRelease[]>([]);
  const searchMeta = ref<{
    query: string;
    category: string;
    mode: string;
    quality: string;
    page: number;
    total: number;
    hasNext: boolean;
  } | null>(null);
  const searching = ref(false);
  const loadingMore = ref(false);
  const searchError = ref<string | null>(null);
  const checkingAll = ref(false);
  const busy = ref<Record<string, boolean>>({});

  let initPromise: Promise<void> | null = null;
  let eventsAttached = false;
  let searchSeq = 0;

  const configured = computed(() => Boolean(configView.value?.config.username && configView.value?.hasPassword));
  const loggedIn = computed(() => status.value.loggedIn);
  const trackingCount = computed(() => tracking.value.length);
  const newEpisodesCount = computed(() =>
    tracking.value.reduce(
      (sum, item) =>
        sum + item.progress.reduce((inner, p) => inner + (p.newEpisodes?.length ?? 0), 0),
      0,
    ),
  );

  function isBusy(key: string): boolean {
    return Boolean(busy.value[key]);
  }

  function setBusy(key: string, value: boolean) {
    const next = { ...busy.value };
    if (value) next[key] = true;
    else delete next[key];
    busy.value = next;
  }

  async function attachEvents() {
    if (eventsAttached) return;
    eventsAttached = true;
    try {
      await listen<RutrackerTrackingCheckResult>('rutracker://tracking', (event) => {
        const payload = event.payload;
        tracking.value = payload.snapshot.items;
        if (payload.newEpisodes > 0) {
          ui.toast(`Новые серии: ${payload.newEpisodes}`, 'success', 7000, {
            title: 'RuTracker',
            source: 'Отслеживание',
          });
        } else if (payload.grabbed > 0) {
          ui.toast(`Автоматически скачано раздач: ${payload.grabbed}`, 'success', 5500, {
            title: 'RuTracker',
            source: 'Отслеживание',
          });
        }
        if (payload.errors.length) {
          ui.toast(payload.errors[0], 'error', 7000, {
            title: 'RuTracker',
            source: 'Отслеживание',
          });
        }
      });
      await listen<{ reason: string }>('rutracker://needs-action', (event) => {
        const reason = event.payload?.reason ?? 'cloudflare';
        const message =
          reason === 'captcha'
            ? 'Введите капчу в открытом окне RuTracker и войдите'
            : reason === 'login'
              ? 'Завершите вход в RuTracker в открытом окне'
              : 'Подтвердите, что вы человек, в открытом окне RuTracker';
        ui.toast(message, 'info', 9000, {
          title: 'RuTracker',
          source: 'Проверка Cloudflare',
        });
      });
    } catch {
      /* ignore outside Tauri */
    }
  }

  async function init(): Promise<void> {
    if (initPromise) return initPromise;
    initPromise = (async () => {
      await attachEvents();
      try {
        const snapshot = await api.rutrackerTrackingList();
        tracking.value = snapshot.items;
      } catch {
        /* ignore outside Tauri */
      }
      try {
        configView.value = await api.rutrackerGetConfig();
      } catch {
        /* ignore outside Tauri */
      }
    })();
    return initPromise;
  }

  async function refreshConfig(): Promise<RutrackerConfigView | null> {
    try {
      configView.value = await api.rutrackerGetConfig();
    } catch (e) {
      ui.toast(errText(e), 'error', 5500);
    }
    return configView.value;
  }

  async function refreshStatus(verify = false): Promise<RutrackerStatus> {
    try {
      status.value = await api.rutrackerStatus(verify);
    } catch (e) {
      status.value = { ...status.value, error: errText(e) };
    }
    return status.value;
  }

  async function saveConfig(
    config: RutrackerConfig,
    password: string | null = null,
    clearSecret = false,
  ): Promise<RutrackerConfigView | null> {
    try {
      configView.value = await api.rutrackerSaveConfig(config, password, clearSecret);
      return configView.value;
    } catch (e) {
      ui.toast(errText(e), 'error', 6000);
      return null;
    }
  }

  async function connect(username?: string | null, password?: string | null): Promise<boolean> {
    try {
      status.value = await api.rutrackerLogin(username ?? null, password ?? null);
      await refreshConfig();
      if (status.value.loggedIn) {
        ui.toast('Вход в RuTracker выполнен', 'success');
        return true;
      }
      return false;
    } catch (e) {
      const msg = errText(e);
      status.value = { ...status.value, loggedIn: false, error: msg };
      ui.toast(msg, 'error', 7000);
      return false;
    }
  }

  async function logout(): Promise<void> {
    try {
      status.value = await api.rutrackerLogout();
      ui.toast('Выход из RuTracker выполнен', 'info');
    } catch (e) {
      ui.toast(errText(e), 'error', 6000);
    }
  }

  async function searchReleases(
    query: string,
    category = 'all',
    page = 1,
    mode = 'default',
    quality = 'any',
    append = false,
  ): Promise<boolean> {
    const mySeq = ++searchSeq;
    if (append) loadingMore.value = true;
    else searching.value = true;
    searchError.value = null;
    try {
      const res = await api.rutrackerSearch(query, category, page, mode, quality);
      if (mySeq !== searchSeq) return false;
      if (
        append &&
        searchMeta.value &&
        searchMeta.value.query === res.query &&
        searchMeta.value.category === res.category &&
        searchMeta.value.mode === mode &&
        searchMeta.value.quality === quality &&
        page > 1
      ) {
        const seen = new Set(results.value.map((r) => r.topicId));
        results.value = [
          ...results.value,
          ...res.items.filter((item) => !seen.has(item.topicId)),
        ];
      } else {
        results.value = res.items;
      }
      searchMeta.value = {
        query: res.query,
        category: res.category,
        mode,
        quality,
        page: res.page,
        total: res.total,
        hasNext: res.hasNext,
      };
      if (!append) {
        // A non-verified status can refresh runtime errors silently.
        void refreshStatus(false);
      }
      return true;
    } catch (e) {
      if (mySeq !== searchSeq) return false;
      const msg = errText(e);
      searchError.value = msg;
      if (!append) {
        results.value = [];
        searchMeta.value = null;
      }
      void refreshStatus(false);
      return false;
    } finally {
      if (mySeq === searchSeq) {
        searching.value = false;
        loadingMore.value = false;
      }
    }
  }

  async function loadMoreResults(): Promise<void> {
    const meta = searchMeta.value;
    if (!meta || !meta.hasNext || loadingMore.value || searching.value) return;
    await searchReleases(
      meta.query,
      meta.category,
      meta.page + 1,
      meta.mode,
      meta.quality,
      true,
    );
  }

  function reportAdded(label: string, added: QbAddResult) {
    if (added.status === 'added') {
      ui.toast(`Добавлено в qBittorrent: ${label}`, 'success');
    } else {
      ui.toast(added.message ?? 'qBittorrent не добавил раздачу', 'error', 6500);
    }
  }

  async function downloadRelease(release: RutrackerRelease): Promise<QbAddResult | null> {
    const key = `dl:${release.topicId}`;
    if (busy.value[key]) return null;
    setBusy(key, true);
    try {
      const res = await api.rutrackerDownload(release.topicId, release.title);
      reportAdded(release.parsed.primaryName || release.title, res.added);
      return res.added;
    } catch (e) {
      ui.toast(errText(e), 'error', 7000);
      return null;
    } finally {
      setBusy(key, false);
    }
  }

  async function downloadTracked(
    trackingId: string,
    topicId: string,
    title: string,
  ): Promise<QbAddResult | null> {
    const key = `tgrab:${topicId}`;
    if (busy.value[key]) return null;
    setBusy(key, true);
    try {
      const res = await api.rutrackerTrackingGrab(trackingId, topicId);
      tracking.value = res.snapshot.items;
      reportAdded(title, res.added);
      return res.added;
    } catch (e) {
      ui.toast(errText(e), 'error', 7000);
      return null;
    } finally {
      setBusy(key, false);
    }
  }

  async function trackRelease(
    release: RutrackerRelease,
    options?: RutrackerTrackingAddOptions | null,
  ): Promise<boolean> {
    const key = `track:${release.topicId}`;
    if (busy.value[key]) return false;
    setBusy(key, true);
    try {
      const res = await api.rutrackerTrackingAdd(release, options ?? null);
      tracking.value = res.snapshot.items;
      if (res.errors.length) {
        ui.toast(res.errors[0], 'error', 6500);
      } else {
        ui.toast(`Отслеживается: ${release.parsed.primaryName || release.title}`, 'success');
      }
      return true;
    } catch (e) {
      ui.toast(errText(e), 'error', 6500);
      return false;
    } finally {
      setBusy(key, false);
    }
  }

  async function updateTracking(
    id: string,
    patch: {
      query?: string | null;
      seasons?: number[] | null;
      quality?: string | null;
      translation?: string | null;
      autoDownload?: boolean | null;
    },
    silent = false,
  ): Promise<boolean> {
    try {
      const snap = await api.rutrackerTrackingUpdate(id, patch);
      tracking.value = snap.items;
      if (!silent) ui.toast('Настройки отслеживания сохранены', 'success');
      return true;
    } catch (e) {
      ui.toast(errText(e), 'error', 6000);
      return false;
    }
  }

  async function removeTracking(id: string): Promise<boolean> {
    try {
      const snap = await api.rutrackerTrackingRemove(id);
      tracking.value = snap.items;
      ui.toast('Удалено из отслеживания', 'info');
      return true;
    } catch (e) {
      ui.toast(errText(e), 'error', 6000);
      return false;
    }
  }

  async function checkTracking(id?: string | null): Promise<RutrackerTrackingCheckResult | null> {
    if (!id) {
      if (checkingAll.value) return null;
      checkingAll.value = true;
    }
    setBusy(`check:${id ?? 'all'}`, true);
    try {
      const res = await api.rutrackerTrackingCheck(id ?? null);
      tracking.value = res.snapshot.items;
      if (res.errors.length) {
        ui.toast(res.errors[0], 'error', 7000);
      } else if (res.newEpisodes > 0) {
        ui.toast(`Найдены новые серии: ${res.newEpisodes}`, 'success', 6000);
      } else if (id) {
        ui.toast('Проверено: новых серий нет', 'info');
      } else {
        ui.toast(`Проверено сериалов: ${res.checked}`, 'info');
      }
      return res;
    } catch (e) {
      ui.toast(errText(e), 'error', 7000);
      return null;
    } finally {
      setBusy(`check:${id ?? 'all'}`, false);
      if (!id) checkingAll.value = false;
    }
  }

  return {
    configView,
    status,
    tracking,
    results,
    searchMeta,
    searching,
    loadingMore,
    searchError,
    checkingAll,
    busy,
    configured,
    loggedIn,
    trackingCount,
    newEpisodesCount,
    init,
    refreshConfig,
    refreshStatus,
    saveConfig,
    connect,
    logout,
    searchReleases,
    loadMoreResults,
    downloadRelease,
    downloadTracked,
    trackRelease,
    updateTracking,
    removeTracking,
    checkTracking,
    isBusy,
  };
});
