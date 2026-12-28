import { createRouter, createWebHashHistory } from 'vue-router';
import { useSessionStore } from './stores/session';
import MainLayout from './layouts/MainLayout.vue';
import HomeView from './views/HomeView.vue';

// Initial home route stays in the entry chunk; everything else is split so
// cold startup parses only the code needed for the first screen.
const SetupView = () => import('./views/SetupView.vue');
const LibraryView = () => import('./views/LibraryView.vue');
const SearchView = () => import('./views/SearchView.vue');
const ItemView = () => import('./views/ItemView.vue');
const RemoteView = () => import('./views/RemoteView.vue');
const DownloadsView = () => import('./views/DownloadsView.vue');
const SettingsView = () => import('./views/SettingsView.vue');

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
