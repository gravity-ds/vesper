import { defineStore } from 'pinia';
import { computed, ref } from 'vue';
import { api } from '@/lib/api';
import { setImagePlatform } from '@/lib/format';
import { homeCache } from '@/lib/pageCache';
import type { AppInfo, BaseItem, HomeData, ServerView } from '@/lib/types';

let homePrefetch: Promise<HomeData> | null = null;

export const useSessionStore = defineStore('session', () => {
  const ready = ref(false);
  const appInfo = ref<AppInfo | null>(null);
  const servers = ref<ServerView[]>([]);
  const libraries = ref<BaseItem[]>([]);
  const bootError = ref<string | null>(null);

  const hasActiveServer = computed(() => servers.value.some((s) => s.active));
  const activeServer = computed(() => servers.value.find((s) => s.active) ?? null);

  function resetHome() {
    homePrefetch = null;
    homeCache.data = null;
    libraries.value = [];
  }

  async function bootstrap() {
    // Start the network home refresh immediately, in parallel with the app
    // metadata IPC calls, so it overlaps route guard/bootstrap work.
    const prefetch = api.homeData();
    prefetch.catch(() => {
      /* consumed by loadHome() or discarded when there is no active server */
    });
    try {
      const [info, list, cached] = await Promise.all([
        api.appInfo(),
        api.listServers(),
        api.cachedHomeData().catch(() => null),
      ]);
      setImagePlatform(info.platform);
      appInfo.value = info;
      servers.value = list;
      if (list.some((s) => s.active)) {
        homePrefetch = prefetch;
        if (cached && Array.isArray(cached.catalog)) {
          homeCache.data = cached;
          libraries.value = cached.libraries ?? [];
        }
      }
      bootError.value = null;
    } catch (e) {
      bootError.value = e instanceof Error ? e.message : String(e);
    } finally {
      ready.value = true;
    }
  }

  async function refreshAppInfo() {
    appInfo.value = await api.appInfo();
  }

  async function refreshServers() {
    servers.value = await api.listServers();
  }

  async function login(url: string, username: string, password: string) {
    const view = await api.loginServer(url, username, password);
    resetHome();
    await refreshServers();
    return view;
  }

  async function selectServer(id: string) {
    await api.selectServer(id);
    resetHome();
    await refreshServers();
  }

  async function removeServer(id: string) {
    servers.value = await api.removeServer(id);
    if (!hasActiveServer.value) resetHome();
  }

  async function loadHome(): Promise<HomeData> {
    const pending = homePrefetch;
    homePrefetch = null;
    const data = pending ? await pending : await api.homeData();
    libraries.value = data.libraries;
    homeCache.data = data;
    return data;
  }

  async function setDeviceName(name: string) {
    appInfo.value = await api.setDeviceName(name);
  }

  return {
    ready,
    appInfo,
    servers,
    libraries,
    bootError,
    hasActiveServer,
    activeServer,
    bootstrap,
    refreshAppInfo,
    refreshServers,
    login,
    selectServer,
    removeServer,
    loadHome,
    setDeviceName,
  };
});
