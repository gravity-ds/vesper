<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, onMounted, ref, watch } from 'vue';
import { RouterLink, useRoute, useRouter } from 'vue-router';
import Icon from '@/components/Icon.vue';
import { bp, toggleQuickAccess } from '@/lib/bigpicture';
import { userImageUrl } from '@/lib/format';
import { useSessionStore } from '@/stores/session';
import { useRemoteStore } from '@/stores/remote';
import { useSyncPlayStore } from '@/stores/syncplay';
import { usePlayerStore } from '@/stores/player';
import logoUrl from '@/assets/vesper-icon.png';

const route = useRoute();
const router = useRouter();
const session = useSessionStore();
const remote = useRemoteStore();
const syncplay = useSyncPlayStore();
const player = usePlayerStore();

// --- Android TV one-row header (mirrors the Home screen top navigation) ---
const tvMenuOpen = ref(false);
const tvAvatarFailed = ref(false);
const tvUser = computed(() => session.activeServer?.userName?.trim() || 'Пользователь');
const tvUserInitial = computed(() => tvUser.value.slice(0, 1).toUpperCase());
const tvServerName = computed(() => session.activeServer?.name ?? 'Jellyfin');
const tvAvatarUrl = computed(() => {
  const srv = session.activeServer;
  if (!srv?.userId) return '';
  return userImageUrl(srv.userId, { tag: srv.userImageTag, max: 160 });
});
const tvLibraries = computed(() => {
  return session.libraries.map((lib) => ({
    id: lib.Id,
    name: lib.Name ?? 'Медиатека',
  }));
});

interface TvTab {
  key: string;
  label: string;
  to: { name: 'home' } | { name: 'library'; params: { id: string } } | { name: 'search' };
  active: boolean;
}

const tvTabs = computed<TvTab[]>(() => [
  { key: 'home', label: 'Главная', to: { name: 'home' }, active: route.name === 'home' },
  ...tvLibraries.value.map<TvTab>((lib) => ({
    key: `lib-${lib.id}`,
    label: lib.name,
    to: { name: 'library', params: { id: lib.id } },
    active: route.name === 'library' && route.params.id === lib.id,
  })),
  { key: 'search', label: 'Поиск', to: { name: 'search' }, active: route.name === 'search' },
]);
const tvBarRef = ref<HTMLElement | null>(null);

function focusActiveTab(): void {
  void nextTick(() => {
    const el = tvBarRef.value?.querySelector<HTMLElement>('.tv-link.active');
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
    try {
      el.scrollIntoView({ block: 'nearest', inline: 'center', behavior: 'smooth' });
    } catch {
      /* ignore */
    }
  });
}

function onSwitchTab(event: Event): void {
  const dir = Number((event as CustomEvent<number>).detail) || 0;
  if (!dir) return;
  const tabs = tvTabs.value;
  if (!tabs.length) return;
  const currentIndex = tabs.findIndex((tab) => tab.active);
  let nextIndex: number;
  if (currentIndex === -1) nextIndex = dir > 0 ? 0 : tabs.length - 1;
  else nextIndex = (currentIndex + dir + tabs.length) % tabs.length;
  const target = tabs[nextIndex];
  closeTvMenu();
  if (target.active) {
    focusActiveTab();
    return;
  }
  void router.push(target.to).then(() => {
    window.setTimeout(focusActiveTab, 70);
  });
}

function openNowPlaying(): void {
  if (!player.current) return;
  if (player.isVideo) player.openCinema();
  else toggleQuickAccess(true);
}
function focusAvatar(): void {
  void nextTick(() => {
    const el = tvBarRef.value?.querySelector<HTMLElement>('.tv-avatar');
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
  });
}
function toggleTvMenu(): void {
  tvMenuOpen.value = !tvMenuOpen.value;
  if (!tvMenuOpen.value) return;
  const showRing = bp.inputMode !== 'mouse';
  void nextTick(() => {
    const el = tvBarRef.value?.querySelector<HTMLElement>('.tv-menu-item');
    if (!el) return;
    if (showRing) {
      document.querySelectorAll<HTMLElement>('[data-spatial-focus]').forEach((node) => {
        if (node !== el) node.removeAttribute('data-spatial-focus');
      });
    }
    try {
      el.focus({ preventScroll: true });
    } catch {
      el.focus();
    }
    if (showRing) el.setAttribute('data-spatial-focus', '');
  });
}
function closeTvMenu(returnFocus = false) {
  tvMenuOpen.value = false;
  if (returnFocus) focusAvatar();
}
function openQuickMenu() {
  closeTvMenu();
  toggleQuickAccess(true);
}
function changeTvServer() {
  closeTvMenu();
  void router.push({ name: 'setup', query: { change: '1' } });
}
function onTvDocClick(event: MouseEvent) {
  const target = event.target as Element | null;
  if (!target?.closest('.tv-account')) closeTvMenu();
}
function onTvKeydown(event: KeyboardEvent) {
  if (event.defaultPrevented) return;
  if (event.key === 'Escape' && tvMenuOpen.value) {
    event.preventDefault();
    closeTvMenu(true);
  }
}
watch(() => route.fullPath, () => closeTvMenu());
watch(tvAvatarUrl, () => {
  tvAvatarFailed.value = false;
});
onMounted(() => {
  document.addEventListener('click', onTvDocClick);
  window.addEventListener('keydown', onTvKeydown);
  window.addEventListener('vesper:switch-tab', onSwitchTab);
});
onBeforeUnmount(() => {
  document.removeEventListener('click', onTvDocClick);
  window.removeEventListener('keydown', onTvKeydown);
  window.removeEventListener('vesper:switch-tab', onSwitchTab);
});

interface NavItem {
  to: string;
  label: string;
  icon: string;
  match: (path: string) => boolean;
}

const nav = computed<NavItem[]>(() => [
  { to: '/', label: 'Главная', icon: 'home', match: (p) => p === '/' },
  { to: '/search', label: 'Поиск', icon: 'search', match: (p) => p.startsWith('/search') },
  { to: '/trackers', label: 'Трекеры', icon: 'magnet', match: (p) => p.startsWith('/trackers') },
  { to: '/remote', label: 'Пульт', icon: 'remote', match: (p) => p.startsWith('/remote') },
  { to: '/downloads', label: 'Загрузки', icon: 'download', match: (p) => p.startsWith('/downloads') },
  { to: '/settings', label: 'Настройки', icon: 'settings', match: (p) => p.startsWith('/settings') },
]);

const libraries = computed(() =>
  session.libraries.map((lib) => ({
    id: lib.Id,
    name: lib.Name ?? 'Библиотека',
    collectionType: lib.CollectionType ?? '',
  })),
);

function libraryIcon(collectionType: string): string {
  if (collectionType === 'music') return 'music';
  if (collectionType === 'movies' || collectionType === 'tvshows') return 'film';
  return 'library';
}

function isActive(item: NavItem): boolean {
  return item.match(route.path);
}
</script>

<template>
  <aside class="sidebar" data-tauri-drag-region="deep">
    <div ref="tvBarRef" class="tv-bar" data-tauri-drag-region="deep">
      <nav class="tv-links" aria-label="Разделы">
        <RouterLink
          v-for="tab in tvTabs"
          :key="tab.key"
          :to="tab.to"
          class="tv-link"
          :class="{ active: tab.active }"
          :data-bp-tab="tab.key"
          :data-focus-key="`tab-${tab.key}`"
        >
          {{ tab.label }}
        </RouterLink>
      </nav>
      <div class="tv-actions">
        <button
          v-if="player.current"
          class="tv-now"
          type="button"
          :title="`Сейчас играет: ${player.current.title}`"
          :aria-label="`Сейчас играет: ${player.current.title}`"
          data-focus-key="header-now"
          @click="openNowPlaying"
        >
          <span class="tv-now-eq" :class="{ paused: !player.isPlaying }" aria-hidden="true"><i /><i /><i /></span>
          <span class="tv-now-title">{{ player.current.title }}</span>
        </button>
        <RouterLink
          to="/downloads"
          class="tv-icon"
          :class="{ active: route.name === 'downloads' }"
          title="Загрузки"
          aria-label="Загрузки"
          data-focus-key="header-downloads"
        >
          <Icon name="download" :size="21" />
        </RouterLink>
        <RouterLink
          to="/settings"
          class="tv-icon"
          :class="{ active: route.name === 'settings' }"
          title="Настройки"
          aria-label="Настройки"
          data-focus-key="header-settings"
        >
          <Icon name="settings" :size="21" />
        </RouterLink>
        <div class="tv-account">
          <button
            class="tv-avatar"
            :class="{ active: ['trackers', 'remote', 'downloads', 'settings'].includes(String(route.name)) }"
            type="button"
            :title="tvUser"
            :aria-label="`Профиль: ${tvUser}`"
            :aria-expanded="tvMenuOpen"
            aria-haspopup="menu"
            data-focus-key="header-avatar"
            @click.stop="toggleTvMenu"
          >
            <img
              v-if="tvAvatarUrl && !tvAvatarFailed"
              :src="tvAvatarUrl"
              alt=""
              decoding="async"
              @error="tvAvatarFailed = true"
            />
            <span v-else>{{ tvUserInitial }}</span>
          </button>
          <Transition name="tv-pop">
            <div v-if="tvMenuOpen" class="tv-menu" role="menu" @click.stop>
              <div class="tv-menu-head">
                <b>{{ tvUser }}</b>
                <span>{{ tvServerName }}</span>
              </div>
              <button class="tv-menu-item" type="button" role="menuitem" @click="openQuickMenu">
                <Icon name="flex" :size="17" />
                Быстрое меню
              </button>
              <div class="tv-menu-sep" />
              <RouterLink to="/remote" class="tv-menu-item" role="menuitem" @click="closeTvMenu">
                <Icon name="remote" :size="17" />
                Пульт
              </RouterLink>
              <RouterLink to="/trackers" class="tv-menu-item" role="menuitem" @click="closeTvMenu">
                <Icon name="magnet" :size="17" />
                Трекеры
              </RouterLink>
              <RouterLink to="/downloads" class="tv-menu-item" role="menuitem" @click="closeTvMenu">
                <Icon name="download" :size="17" />
                Загрузки
              </RouterLink>
              <RouterLink to="/settings" class="tv-menu-item" role="menuitem" @click="closeTvMenu">
                <Icon name="settings" :size="17" />
                Настройки
              </RouterLink>
              <div class="tv-menu-sep" />
              <button class="tv-menu-item" type="button" role="menuitem" @click="changeTvServer">
                <Icon name="link" :size="17" />
                Сменить сервер
              </button>
            </div>
          </Transition>
        </div>
      </div>
    </div>

    <RouterLink to="/" class="brand">
      <span class="logo" aria-hidden="true">
        <img :src="logoUrl" width="30" height="30" alt="" draggable="false" />
      </span>
      <span class="brand-name">Vesper</span>
    </RouterLink>

    <nav class="nav" aria-label="Основная навигация">
      <RouterLink
        v-for="item in nav"
        :key="item.to"
        :to="item.to"
        class="nav-item"
        :class="{ active: isActive(item) }"
      >
        <Icon :name="item.icon" :size="19" />
        <span class="label">{{ item.label }}</span>
        <span v-if="item.to === '/remote' && remote.relay.connected" class="online-dot" title="Relay подключён" />
        <span v-if="item.to === '/remote' && syncplay.snapshot.group" class="mini-badge" title="Вы в группе SyncPlay">SP</span>
      </RouterLink>
    </nav>

    <div v-if="libraries.length" class="libs">
      <div class="libs-title">Библиотеки</div>
      <RouterLink
        v-for="lib in libraries"
        :key="lib.id"
        :to="{ name: 'library', params: { id: lib.id } }"
        class="nav-item sub"
        :class="{ active: route.name === 'library' && route.params.id === lib.id }"
      >
        <Icon :name="libraryIcon(lib.collectionType)" :size="17" />
        <span class="label">{{ lib.name }}</span>
      </RouterLink>
    </div>

    <div class="sidebar-footer">
      <div v-if="player.current" class="now-mini" :title="player.current.title">
        <span class="eq" :class="{ playing: player.isPlaying, paused: !player.isPlaying }" aria-hidden="true">
          <i /><i /><i />
        </span>
        <span class="now-title">{{ player.current.title }}</span>
      </div>
      <div class="version">v{{ session.appInfo?.version ?? '0.1.0' }} · GPL-3.0</div>
    </div>
  </aside>
</template>

<style scoped lang="scss">
.tv-bar {
  display: none;
}
.tv-pop-enter-active,
.tv-pop-leave-active {
  transition: opacity 0.16s ease, transform 0.16s ease;
}
.tv-pop-enter-from,
.tv-pop-leave-to {
  opacity: 0;
  transform: translateY(-6px) scale(0.96);
}
.sidebar {
  position: relative;
  z-index: 2;
  width: var(--sidebar-w);
  flex: none;
  height: 100%;
  display: flex;
  flex-direction: column;
  gap: 18px;
  padding: 18px 12px 16px;
  border-right: 1px solid var(--border);
  background: #0b0e16;
  overflow-y: auto;
  animation: sidebar-enter 0.36s var(--ease-out) both;
}
@keyframes sidebar-enter {
  from {
    opacity: 0;
    transform: translateX(-14px);
  }
  to {
    opacity: 1;
    transform: none;
  }
}
:global(html.platform-mobile .sidebar) {
  animation-name: sidebar-mobile-enter;
}
@keyframes sidebar-mobile-enter {
  from {
    opacity: 0;
    transform: translateY(16px);
  }
  to {
    opacity: 1;
    transform: none;
  }
}
/* On short viewports (1080p TV at 2x density = 540 CSS px) flex children must
   keep their intrinsic height and let the sidebar scroll instead of shrinking
   and overlapping each other. */
.sidebar > * {
  flex-shrink: 0;
}
.brand {
  display: flex;
  align-items: center;
  gap: 10px;
  padding: 4px 8px 2px;
}
.logo {
  display: grid;
  place-items: center;
  width: 30px;
  height: 30px;
  flex: none;
  border-radius: 10px;
  transition: transform 0.45s var(--ease-spring);
}
.logo img {
  display: block;
  width: 100%;
  height: 100%;
}
.brand:hover .logo {
  transform: rotate(-6deg) scale(1.08);
}
.brand-name {
  font-size: 19px;
  font-weight: 750;
  letter-spacing: -0.02em;
  color: var(--text);
}
.nav {
  display: flex;
  flex-direction: column;
  gap: 4px;
}
.nav-item {
  display: flex;
  align-items: center;
  gap: 11px;
  padding: 9px 11px;
  border-radius: 11px;
  color: var(--text-dim);
  font-size: 14px;
  font-weight: 550;
  position: relative;
  isolation: isolate;
  transition:
    color 0.2s ease,
    transform 0.22s var(--ease-out);
}
.nav-item::before {
  content: '';
  position: absolute;
  inset: 0;
  z-index: -1;
  border-radius: inherit;
  background: var(--surface-hover);
  border: 1px solid var(--border-strong);
  opacity: 0;
  transition: opacity 0.16s ease;
}
.nav-item::after {
  content: '';
  position: absolute;
  left: -1px;
  top: 24%;
  bottom: 24%;
  width: 3px;
  border-radius: 99px;
  background: var(--accent);
  opacity: 0;
  transition: opacity 0.16s ease;
}
.nav-item:hover {
  color: var(--text);
}
.nav-item:hover::before {
  opacity: 0.7;
}
.nav-item.active {
  background: transparent;
  color: var(--accent-strong);
}
.nav-item.active::before {
  opacity: 1;
}
.nav-item.active::after {
  opacity: 1;
}
.nav-item:active {
  background: var(--surface);
}
.nav-item svg {
  transition: transform 0.28s var(--ease-spring);
}
.nav-item:hover svg {
  transform: scale(1.08);
}
.nav-item .label {
  overflow: hidden;
  white-space: nowrap;
  text-overflow: ellipsis;
}
.nav-item.sub {
  padding: 8px 11px;
  font-weight: 500;
  font-size: 13.5px;
}
.online-dot {
  margin-left: auto;
  width: 7px;
  height: 7px;
  border-radius: 50%;
  background: var(--success);
}
.mini-badge {
  margin-left: auto;
  font-size: 10px;
  font-weight: 700;
  padding: 1px 5px;
  border-radius: 5px;
  background: rgba(79, 209, 197, 0.16);
  color: var(--accent-2);
}
.libs {
  display: flex;
  flex-direction: column;
  gap: 2px;
  min-height: 0;
}
.libs-title {
  padding: 4px 11px 6px;
  font-size: 11px;
  text-transform: uppercase;
  letter-spacing: 0.08em;
  color: var(--muted);
  font-weight: 650;
}
.sidebar-footer {
  margin-top: auto;
  display: flex;
  flex-direction: column;
  gap: 8px;
  padding: 0 8px;
}
.now-mini {
  display: flex;
  align-items: center;
  gap: 9px;
  font-size: 12.5px;
  color: var(--text-dim);
  min-width: 0;
  padding: 7px 9px;
  border-radius: 10px;
  background: rgba(255, 255, 255, 0.035);
  border: 1px solid var(--border);
}
.now-mini .eq {
  height: 13px;
  color: var(--muted);
}
.now-mini .eq.playing {
  color: var(--accent-2);
}
.now-title {
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}
.version {
  font-size: 11.5px;
  color: var(--muted);
}
@media (max-width: 860px) {
  .sidebar {
    align-items: center;
    padding: 14px 8px;
  }
  .brand-name,
  .nav-item .label,
  .libs-title,
  .sidebar-footer {
    display: none;
  }
  .nav-item {
    justify-content: center;
    padding: 11px;
  }
  .online-dot,
  .mini-badge {
    position: absolute;
    top: 4px;
    right: 6px;
    margin: 0;
  }
}
</style>
