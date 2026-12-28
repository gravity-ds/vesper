<script setup lang="ts">
import { computed, defineAsyncComponent, onMounted, onUnmounted, ref, watch } from 'vue';
import { RouterLink, RouterView, useRoute, useRouter } from 'vue-router';
import { listen } from '@tauri-apps/api/event';
import AppSidebar from '@/components/AppSidebar.vue';
import { usePlayerStore } from '@/stores/player';
import { useRemoteStore } from '@/stores/remote';
import { useRutrackerStore } from '@/stores/rutracker';
import { useSessionStore } from '@/stores/session';
import { useSyncPlayStore } from '@/stores/syncplay';

// Player chrome is not shown on the home screen; load its chunks only when a
// non-home route or active playback needs them.
const PlayerBar = defineAsyncComponent(() => import('@/components/PlayerBar.vue'));
const MobileAudioPlayer = defineAsyncComponent(() => import('@/components/MobileAudioPlayer.vue'));
const QueuePanel = defineAsyncComponent(() => import('@/components/QueuePanel.vue'));
const VideoPlayerOverlay = defineAsyncComponent(() => import('@/components/VideoPlayerOverlay.vue'));

const session = useSessionStore();
const player = usePlayerStore();
const remote = useRemoteStore();
const rutracker = useRutrackerStore();
const syncplay = useSyncPlayStore();
const route = useRoute();
const router = useRouter();

// The shell layout (sidebar/topbar/home-mode) follows the visible route layer.
// During an out-in page transition it switches at the dark midpoint via the
// transition hooks, so old/new layouts never jump while fading.
const layoutRouteName = ref(String(route.name ?? ''));
const isHome = computed(() => layoutRouteName.value === 'home');
const isItem = computed(() => layoutRouteName.value === 'item');
const isBigPictureShell = document.documentElement.classList.contains('platform-bigpicture');

function syncLayoutRoute() {
  const name = String(route.name ?? '');
  if (layoutRouteName.value !== name) layoutRouteName.value = name;
}
// The mini player exists only while there is a current item. Stopping
// playback clears the queue and hides it on every route (no lingering bar).
const playerBarVisible = computed(() => Boolean(player.current));
const activeServer = computed(() => session.activeServer);

// CSS :has(.content.has-player) is unavailable in Chromium 66 (Android 9 TV).
// Mirror the compact "player bar owns the bottom edge" state as a root class
// so the hint bar yields to the mini player there as well.
function syncHasPlayerClass(visible: boolean, home: boolean): void {
  if (typeof document === 'undefined') return;
  document.documentElement.classList.toggle('bp-has-player', isBigPictureShell && visible && !home);
}
watch(
  [playerBarVisible, isHome],
  ([visible, home]) => syncHasPlayerClass(visible, home),
  { immediate: true },
);

let socketsDisposer: Array<() => void> = [];

onMounted(async () => {
  // TV header pins library shortcuts on every page; load them when a page is
  // opened directly (Home loads the full catalogue itself).
  if (!isHome.value && !session.libraries.length) {
    void session.loadHome().catch(() => {});
  }
  try {
    const socketStatus = listen<{ connected: boolean }>('jellyfin://socket-status', () => {
      /* silent: websocket reconnects automatically */
    }).catch(() => null);
    await Promise.allSettled([player.init(), remote.init(), syncplay.init()]);
    // Non-critical network bookkeeping: let the first screen paint first.
    window.setTimeout(() => {
      void rutracker.init();
    }, 900);
    const dispose = await socketStatus;
    if (dispose) socketsDisposer.push(dispose);
  } catch {
    /* ignore outside Tauri */
  }
});

onUnmounted(() => {
  socketsDisposer.forEach((dispose) => dispose());
  socketsDisposer = [];
  document.documentElement.classList.remove('bp-has-player');
});

function changeServer() {
  router.push({ name: 'setup', query: { change: '1' } });
}
</script>

<template>
  <div class="shell" :class="{ cinema: player.cinemaOpen, 'is-home': isHome, 'is-item': isItem }">
    <AppSidebar v-if="isBigPictureShell || !isHome" />
    <div class="main">
      <header v-if="!isHome && !isItem" class="topbar" data-tauri-drag-region="deep">
        <div class="server-chip" v-if="activeServer" :title="activeServer.url">
          <span class="dot" />
          <span class="name">{{ activeServer.name }}</span>
          <span class="user">{{ activeServer.userName }}</span>
          <button class="link" type="button" @click="changeServer">сменить</button>
        </div>
        <div class="server-chip warn" v-else-if="session.bootError" :title="session.bootError">
          {{ session.bootError }}
        </div>
        <div class="topbar-right">
          <span v-if="session.appInfo && !session.appInfo.mpvAvailable" class="badge warn mpv-missing" title="Установите mpv: brew install mpv">
            mpv не найден
          </span>
        </div>
      </header>
      <main
        class="content"
        :class="{ 'content-home': isHome, 'content-item': isItem, 'has-player': playerBarVisible }"
      >
        <RouterView v-slot="{ Component, route: viewRoute }">
          <Transition
            name="route"
            mode="out-in"
            @before-enter="syncLayoutRoute"
            @after-leave="syncLayoutRoute"
          >
            <div
              :key="viewRoute.path"
              class="route-stage"
              :class="{ 'is-home-stage': viewRoute.name === 'home' }"
            >
              <component :is="Component" />
            </div>
          </Transition>
        </RouterView>
      </main>
    </div>
    <Transition name="playerbar">
      <PlayerBar v-if="!isHome" :flush="isHome" />
    </Transition>
  </div>
  <Transition name="map">
    <MobileAudioPlayer v-if="player.audioPlayerOpen && player.current?.isAudio" />
  </Transition>
  <Transition name="queue">
    <QueuePanel v-if="player.showQueue && !isHome" :class="{ cinema: player.cinemaOpen }" />
  </Transition>
  <VideoPlayerOverlay v-if="player.cinemaOpen" />
</template>

<style scoped lang="scss">
.shell {
  position: relative;
  display: flex;
  height: 100%;
  overflow: hidden;
  background: var(--bg);
}
/* In cinema mode the native libmpv video layer below the transparent WebView
   must be visible everywhere except the HTML overlay controls. */
.shell.cinema {
  visibility: hidden;
}
.shell.is-home {
  background: #05070c;
}
/* Item pages start at the very top edge, without the server topbar. */
.shell.is-item {
  background: #05070c;
}
.content-home {
  background: #05070c;
}
.content-item {
  background: #05070c;
}
.main {
  position: relative;
  z-index: 1;
  flex: 1;
  min-width: 0;
  display: flex;
  flex-direction: column;
  height: 100%;
}
.topbar {
  position: relative;
  z-index: 2;
  height: 46px;
  animation: route-topbar-in 0.34s var(--ease-out) both;
  flex: none;
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 18px;
  padding: 0 max(18px, var(--wc-right-inset, 0px)) 0 18px;
  user-select: none;
}
@keyframes route-topbar-in {
  from {
    opacity: 0;
    transform: translateY(-8px);
  }
  to {
    opacity: 1;
    transform: none;
  }
}
.server-chip {
  display: inline-flex;
  align-items: center;
  gap: 8px;
  padding: 4px 11px;
  border-radius: 999px;
  background: var(--bg-elev);
  border: 1px solid var(--border);
  font-size: 12.5px;
  color: var(--text-dim);
  max-width: 70%;
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
  transition: border-color 0.2s ease;
}
.server-chip:hover {
  border-color: var(--border-strong);
}
.server-chip .dot {
  width: 7px;
  height: 7px;
  border-radius: 50%;
  background: var(--success);
  flex: none;
}
.server-chip .name {
  color: var(--text);
  font-weight: 600;
  overflow: hidden;
  text-overflow: ellipsis;
}
.server-chip .user {
  color: var(--muted);
  overflow: hidden;
  text-overflow: ellipsis;
}
.server-chip .link {
  background: none;
  border: none;
  padding: 0;
  color: var(--accent-strong);
  font-size: 12.5px;
}
.server-chip.warn {
  color: var(--warning);
}
.topbar-right {
  display: flex;
  align-items: center;
  gap: 8px;
}
.content {
  position: relative;
  z-index: 1;
  flex: 1;
  min-height: 0;
  overflow-y: auto;
  overflow-x: hidden;
  scroll-behavior: smooth;
}
/* Home is a single non-scrollable screen: menu + avatar + catalog. */
.content.content-home {
  overflow: hidden;
  scroll-behavior: auto;
  display: flex;
  flex-direction: column;
}
.content.content-home .route-stage {
  flex: 1 1 auto;
  min-height: 0;
  height: 100%;
}
</style>
