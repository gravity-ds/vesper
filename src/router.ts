import { createRouter, createWebHashHistory } from 'vue-router';
import { useSessionStore } from './stores/session';
import SetupView from './views/SetupView.vue';
import MainLayout from './layouts/MainLayout.vue';
import HomeView from './views/HomeView.vue';
import LibraryView from './views/LibraryView.vue';
import SearchView from './views/SearchView.vue';
import ItemView from './views/ItemView.vue';
import RemoteView from './views/RemoteView.vue';
import DownloadsView from './views/DownloadsView.vue';
import SettingsView from './views/SettingsView.vue';

export const router = createRouter({
  history: createWebHashHistory(),
  routes: [
    { path: '/setup', name: 'setup', component: SetupView, meta: { public: true } },
    {
      path: '/',
      component: MainLayout,
      children: [
        { path: '', name: 'home', component: HomeView },
        { path: 'library/:id', name: 'library', component: LibraryView, props: true },
        { path: 'search', name: 'search', component: SearchView },
        { path: 'trackers', name: 'trackers', component: () => import('./views/TrackersView.vue') },
        { path: 'item/:id', name: 'item', component: ItemView, props: true },
        { path: 'remote', name: 'remote', component: RemoteView },
        { path: 'downloads', name: 'downloads', component: DownloadsView },
        { path: 'settings', name: 'settings', component: SettingsView },
      ],
    },
    { path: '/:pathMatch(.*)*', redirect: '/' },
  ],
});

router.beforeEach(async (to) => {
  const session = useSessionStore();
  if (!session.ready) {
    await session.bootstrap();
  }
  if (!to.meta.public && !session.hasActiveServer) {
    return { name: 'setup' };
  }
  if (to.name === 'setup' && session.hasActiveServer && !to.query.change) {
    // allow opening setup explicitly to add another server via /setup?change=1
    return { name: 'home' };
  }
  return true;
});
