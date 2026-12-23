import { defineStore } from 'pinia';
import { computed, ref } from 'vue';
import { api } from '@/lib/api';
import { setImagePlatform } from '@/lib/format';
import type { AppInfo, BaseItem, HomeData, ServerView } from '@/lib/types';

export const useSessionStore = defineStore('session', () => {
  const ready = ref(false);
  const appInfo = ref<AppInfo | null>(null);
  const servers = ref<ServerView[]>([]);
  const libraries = ref<BaseItem[]>([]);
  const bootError = ref<string | null>(null);

  const hasActiveServer = computed(() => servers.value.some((s) => s.active));
  const activeServer = computed(() => servers.value.find((s) => s.active) ?? null);

  async function bootstrap() {
    try {
      const info = await api.appInfo();
      setImagePlatform(info.platform);
      appInfo.value = info;
      servers.value = await api.listServers();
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
    await refreshServers();
    libraries.value = [];
    return view;
  }

  async function selectServer(id: string) {
    await api.selectServer(id);
    await refreshServers();
    libraries.value = [];
  }

  async function removeServer(id: string) {
    servers.value = await api.removeServer(id);
    if (!hasActiveServer.value) libraries.value = [];
  }

  async function loadHome(): Promise<HomeData> {
    const data = await api.homeData();
    libraries.value = data.libraries;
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
