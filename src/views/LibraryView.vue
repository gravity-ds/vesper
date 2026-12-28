<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, onMounted, ref, watch } from 'vue';
import { useRoute, useRouter } from 'vue-router';
import CatalogRail from '@/components/CatalogRail.vue';
import Icon from '@/components/Icon.vue';
import MediaCard from '@/components/MediaCard.vue';
import { api } from '@/lib/api';
import { catalogPrefs, setCatalogLayout } from '@/lib/catalogView';
import { libraryCache, saveLibraryCache } from '@/lib/pageCache';
import type { BaseItem, LibraryQuery } from '@/lib/types';
import { usePlayerStore } from '@/stores/player';
import { useSessionStore } from '@/stores/session';
import { useUiStore } from '@/stores/ui';

const props = defineProps<{ id: string }>();
const route = useRoute();
const router = useRouter();
const session = useSessionStore();
const player = usePlayerStore();
const ui = useUiStore();

const isBigPicture = document.documentElement.classList.contains('platform-bigpicture');
const PAGE = isBigPicture ? 200 : 60;
const items = ref<BaseItem[]>([]);
const total = ref(0);
const loading = ref(false);
const loadingMore = ref(false);
const error = ref<string | null>(null);
const search = ref('');
const sortBy = ref('SortName');
const sortOrder = ref('Ascending');
const songsMode = ref(false);
const favoritesOnly = ref(false);
let searchTimer: number | undefined;
let requestSeq = 0;
const gridRef = ref<HTMLElement | null>(null);
const railRef = ref<InstanceType<typeof CatalogRail> | null>(null);
const initialActiveId = ref<string | null>(null);
let scrollRaf = 0;

const library = computed(() => session.libraries.find((l) => l.Id === props.id) ?? null);
const collectionType = computed(() => library.value?.CollectionType ?? '');
const title = computed(() => library.value?.Name ?? 'Библиотека');
const subtitleText = computed(() => (total.value ? `${total.value} элем.` : ''));
const isMusic = computed(() => collectionType.value === 'music');
const isRail = computed(() => isBigPicture && catalogPrefs.layout === 'carousel');

const typeMap: Record<string, string[]> = {
  movies: ['Movie'],
  tvshows: ['Series'],
  music: ['MusicAlbum'],
  musicvideos: ['MusicVideo'],
  homevideos: ['Video'],
  boxsets: ['BoxSet'],
  books: ['Book'],
  playlists: ['Playlist'],
};

const includeTypes = computed<string[]>(() => {
  if (isMusic.value && songsMode.value) return ['Audio'];
  return typeMap[collectionType.value] ?? [];
});

const cacheKey = computed(
  () =>
    `${props.id}|${sortBy.value}|${sortOrder.value}|${songsMode.value}|${favoritesOnly.value}|${search.value.trim()}`,
);

function buildQuery(startIndex: number, limit = PAGE): LibraryQuery {
  const sort = isMusic.value && songsMode.value ? (sortBy.value === 'SortName' ? 'SortName' : sortBy.value) : sortBy.value;
  return {
    search: search.value.trim() || null,
    startIndex,
    limit,
    sortBy: sort,
    sortOrder: sortOrder.value,
    includeItemTypes: includeTypes.value,
    genres: [],
    isFavorite: favoritesOnly.value ? true : null,
  };
}

function persistCache(): void {
  saveLibraryCache(cacheKey.value, items.value, total.value);
  const entry = libraryCache.get(cacheKey.value);
  if (!entry) return;
  if (isRail.value) {
    entry.scrollTop = railRef.value?.$el?.scrollLeft ?? entry.scrollTop;
  } else {
    entry.gridScrollTop = gridRef.value?.scrollTop ?? entry.gridScrollTop ?? 0;
  }
}

function onGridScroll(): void {
  if (scrollRaf) return;
  scrollRaf = window.requestAnimationFrame(() => {
    scrollRaf = 0;
    const el = gridRef.value;
    if (!el) return;
    const entry = libraryCache.get(cacheKey.value);
    if (entry) entry.gridScrollTop = el.scrollTop;
    const remaining = el.scrollHeight - el.scrollTop - el.clientHeight;
    if (remaining < Math.max(220, el.clientHeight * 0.6)) loadMore();
  });
}

function onRailActive(id: string): void {
  initialActiveId.value = id;
  const entry = libraryCache.get(cacheKey.value);
  if (entry) entry.activeId = id;
}

function onRailScroll(left: number): void {
  const entry = libraryCache.get(cacheKey.value);
  if (entry) entry.scrollTop = left;
}

function onRailEnd(): void {
  loadMore();
}

function restoreScroll(pos: number): void {
  void nextTick(() => {
    if (isRail.value) railRef.value?.scrollToOffset(pos);
    else if (gridRef.value) gridRef.value.scrollTop = pos;
  });
}

async function load(reset: boolean) {
  const seq = ++requestSeq;
  const key = cacheKey.value;
  const entry = reset ? libraryCache.get(key) : undefined;
  const limit = reset ? Math.max(PAGE, entry?.items.length ?? PAGE) : PAGE;
  if (reset) {
    error.value = null;
    if (entry) {
      // Instant paint from the last visit; the refresh below updates quietly.
      items.value = entry.items;
      total.value = entry.total;
      initialActiveId.value = entry.activeId ?? entry.items[0]?.Id ?? null;
      loading.value = false;
      restoreScroll(isRail.value ? entry.scrollTop : entry.gridScrollTop ?? 0);
    } else {
      initialActiveId.value = null;
      loading.value = true;
      items.value = [];
      total.value = 0;
    }
  } else {
    loadingMore.value = true;
  }
  try {
    const result = await api.libraryItems(
      props.id,
      collectionType.value || null,
      buildQuery(reset ? 0 : items.value.length, limit),
    );
    if (seq !== requestSeq) return;
    if (reset) {
      items.value = result.Items;
      total.value = result.TotalRecordCount;
      saveLibraryCache(key, items.value, total.value);
      if (!entry) {
        void nextTick(() => {
          if (gridRef.value) gridRef.value.scrollTop = 0;
        });
      }
    } else {
      const seen = new Set(items.value.map((i) => i.Id));
      items.value = [...items.value, ...result.Items.filter((i) => !seen.has(i.Id))];
      total.value = result.TotalRecordCount;
      if (cacheKey.value === key) saveLibraryCache(key, items.value, total.value);
    }
  } catch (e) {
    if (seq === requestSeq && !entry) error.value = e instanceof Error ? e.message : String(e);
  } finally {
    if (seq === requestSeq) {
      loading.value = false;
      loadingMore.value = false;
      if (reset && !entry && items.value.length && isBigPicture) {
        void nextTick(() => {
          const active = document.activeElement;
          if (!active || active === document.body || active.classList.contains('btn')) {
            document
              .querySelector<HTMLElement>('.library .grid .media-card, .library .lib-rail .lib-card')
              ?.focus();
          }
        });
      }
    }
  }
}

function loadMore() {
  if (loadingMore.value || loading.value || items.value.length >= total.value) return;
  void load(false);
}

function onSearchInput() {
  window.clearTimeout(searchTimer);
  searchTimer = window.setTimeout(() => void load(true), 350);
}

// ------------------------------------------------------------ shuffle all
const shuffleBusy = ref(false);
const SHUFFLE_BATCH = 200;
const SHUFFLE_MAX = 2000;

async function shuffleAll(): Promise<void> {
  if (shuffleBusy.value || !isMusic.value) return;
  shuffleBusy.value = true;
  try {
    const baseQuery = {
      search: null,
      sortBy: 'SortName',
      sortOrder: 'Ascending' as const,
      includeItemTypes: ['Audio'],
      genres: [],
      isFavorite: null,
    };
    const fetchPage = (start: number, limit: number) =>
      api.libraryItems(props.id, 'music', { ...baseQuery, startIndex: start, limit });
    const ids: string[] = [];
    const seen = new Set<string>();
    const collect = (pages: Array<{ Items: BaseItem[] }>) => {
      for (const page of pages) {
        for (const item of page.Items) {
          if (item.Id && !seen.has(item.Id)) {
            seen.add(item.Id);
            ids.push(item.Id);
          }
        }
      }
    };
    // Pages are independent: request a batch in parallel instead of waiting a
    // full Jellyfin round-trip for each 200-track chunk.
    const BATCH = 5;
    const firstPages = await Promise.all(
      Array.from({ length: BATCH }, (_, i) => fetchPage(i * SHUFFLE_BATCH, SHUFFLE_BATCH)),
    );
    const total = Math.min(firstPages[0]?.TotalRecordCount ?? 0, SHUFFLE_MAX);
    for (const page of firstPages) {
      if (ids.length >= total) break;
      collect([page]);
    }
    ids.splice(total || ids.length);
    for (let start = BATCH * SHUFFLE_BATCH; start < total; start += BATCH * SHUFFLE_BATCH) {
      const pages = await Promise.all(
        Array.from({ length: BATCH }, (_, i) => {
          const offset = start + i * SHUFFLE_BATCH;
          return offset < total ? fetchPage(offset, SHUFFLE_BATCH) : Promise.resolve({ Items: [] as BaseItem[] });
        }),
      );
      collect(pages);
    }
    ids.splice(total || ids.length);
    if (!ids.length) {
      ui.toast('Нет треков для воспроизведения', 'info');
      return;
    }
    await player.playItems(ids, 0, true, null);
    ui.toast(`Перемешано треков: ${ids.length}`, 'success', 2000, { icon: 'shuffle' });
  } catch (e) {
    ui.toast(e instanceof Error ? e.message : String(e), 'error');
  } finally {
    shuffleBusy.value = false;
  }
}

function switchLayout(layout: 'carousel' | 'grid'): void {
  if (catalogPrefs.layout === layout) return;
  persistCache();
  const entry = libraryCache.get(cacheKey.value);
  if (entry) {
    const focusedEl = document.activeElement instanceof HTMLElement ? document.activeElement : null;
    const focusedKey = focusedEl?.getAttribute('data-focus-key') ?? '';
    const focusedId = focusedKey.startsWith('media-') ? focusedKey.slice(6) : null;
    if (layout === 'carousel') {
      // Carry the selected poster over from the grid; a fresh shelf starts
      // with its first item, never the middle one.
      entry.activeId =
        focusedId && items.value.some((i) => i.Id === focusedId)
          ? focusedId
          : entry.activeId && items.value.some((i) => i.Id === entry.activeId)
            ? entry.activeId
            : items.value[0]?.Id ?? null;
      entry.scrollTop = 0;
    } else {
      entry.gridScrollTop = 0;
      if (focusedId) entry.activeId = focusedId;
    }
    initialActiveId.value = entry.activeId ?? null;
  }
  setCatalogLayout(layout);
  void nextTick(() => {
    const current = libraryCache.get(cacheKey.value);
    if (current) restoreScroll(isRail.value ? current.scrollTop : current.gridScrollTop ?? 0);
    const activeKey = current?.activeId ? `media-${current.activeId}` : null;
    const selector = `.library .${isRail.value ? 'lib-card' : 'media-card'}[data-focus-key="${activeKey}"]`;
    const target =
      (activeKey ? document.querySelector<HTMLElement>(selector) : null) ??
      document.querySelector<HTMLElement>('.library .media-card, .library .lib-card');
    target?.focus({ preventScroll: true });
  });
}

watch(
  () => [props.id, sortBy.value, sortOrder.value, songsMode.value, favoritesOnly.value],
  () => {
    void load(true);
  },
);

function onKeydown(event: KeyboardEvent): void {
  if (event.key !== 'Escape' || event.defaultPrevented) return;
  if (document.documentElement.classList.contains('vesper-cinema')) return;
  const target = event.target as HTMLElement | null;
  if (target && /^(INPUT|TEXTAREA|SELECT)$/.test(target.tagName)) return;
  event.preventDefault();
  goBack();
}

onMounted(async () => {
  window.addEventListener('keydown', onKeydown);
  if (!session.libraries.length) {
    try {
      await session.loadHome();
    } catch {
      /* the load below shows the error */
    }
  }
  await load(true);
});
onBeforeUnmount(() => {
  persistCache();
  window.removeEventListener('keydown', onKeydown);
  if (scrollRaf) window.cancelAnimationFrame(scrollRaf);
});

function goBack() {
  if (window.history.length > 1) router.back();
  else void router.push('/');
}
</script>

<template>
  <div class="page library" :class="{ 'lib-rail-mode': isRail }">
    <header class="page-header">
      <div class="title-wrap">
        <button class="btn ghost icon" type="button" title="Назад" aria-label="Назад" @click="goBack">
          <Icon name="left" />
        </button>
        <div>
          <h1>{{ title }}</h1>
          <p class="hint">{{ subtitleText }}</p>
        </div>
      </div>
      <div class="toolbar">
        <input
          v-model="search"
          class="input search"
          type="search"
          placeholder="Поиск в библиотеке…"
          @input="onSearchInput"
        />
        <select v-model="sortBy" class="select sort" aria-label="Сортировка">
          <option value="SortName">По названию</option>
          <option value="ProductionYear">По году</option>
          <option value="CommunityRating">По рейтингу</option>
          <option value="DateCreated">По дате добавления</option>
          <option v-if="isMusic" value="AlbumArtist">По исполнителю</option>
        </select>
        <button
          class="btn icon"
          type="button"
          :title="sortOrder === 'Ascending' ? 'По возрастанию' : 'По убыванию'"
          :aria-label="sortOrder === 'Ascending' ? 'По возрастанию' : 'По убыванию'"
          data-focus-key="library-order"
          @click="sortOrder = sortOrder === 'Ascending' ? 'Descending' : 'Ascending'"
        >
          <Icon :name="sortOrder === 'Ascending' ? 'right' : 'left'" :size="18" />
        </button>
        <button
          v-if="isMusic"
          class="btn small"
          :class="{ active: songsMode }"
          type="button"
          :title="songsMode ? 'Показать альбомы' : 'Показать все треки'"
          data-focus-key="library-songs"
          @click="songsMode = !songsMode"
        >
          {{ songsMode ? 'Треки' : 'Альбомы' }}
        </button>
        <button
          class="btn small fav-toggle"
          :class="{ active: favoritesOnly }"
          type="button"
          :aria-pressed="favoritesOnly"
          title="Показать только избранное"
          aria-label="Показать только избранное"
          data-focus-key="library-favorites"
          @click="favoritesOnly = !favoritesOnly"
        >
          <span class="fav-star" aria-hidden="true">★</span>
          <span class="fav-text">Избранное</span>
        </button>
        <button
          v-if="isBigPicture && isMusic"
          class="btn primary shuffle-all"
          type="button"
          :class="{ 'is-busy': shuffleBusy }"
          :aria-busy="shuffleBusy"
          :aria-disabled="shuffleBusy"
          title="Перемешать все треки библиотеки"
          data-focus-key="library-shuffle"
          @click="shuffleAll"
        >
          <span v-if="shuffleBusy" class="spinner" />
          <Icon v-else name="shuffle" :size="17" />
          <span>{{ shuffleBusy ? 'Собираем…' : 'Перемешать всё' }}</span>
        </button>
        <div v-if="isBigPicture" class="lib-layout" role="group" aria-label="Вид каталога">
          <button
            class="btn small lib-layout-btn"
            :class="{ active: catalogPrefs.layout === 'carousel' }"
            type="button"
            :aria-pressed="catalogPrefs.layout === 'carousel'"
            title="Лента: крупные постеры в один ряд"
            data-focus-key="library-layout-carousel"
            @click="switchLayout('carousel')"
          >
            <Icon name="carousel" :size="16" />
          </button>
          <button
            class="btn small lib-layout-btn"
            :class="{ active: catalogPrefs.layout === 'grid' }"
            type="button"
            :aria-pressed="catalogPrefs.layout === 'grid'"
            title="Сетка постеров"
            data-focus-key="library-layout-grid"
            @click="switchLayout('grid')"
          >
            <Icon name="grid" :size="16" />
          </button>
        </div>
      </div>
    </header>

    <div v-if="error" class="empty-state">
      <Icon name="info" :size="28" />
      <h3>Ошибка загрузки</h3>
      <p>{{ error }}</p>
      <button class="btn primary" type="button" @click="load(true)">Повторить</button>
    </div>

    <div v-else-if="loading" class="grid">
      <div v-for="n in 12" :key="n" class="skeleton" />
    </div>

    <template v-else>
      <template v-if="items.length">
        <CatalogRail
          v-if="isRail"
          ref="railRef"
          :items="items"
          :active-id="initialActiveId"
          @open="(it) => router.push({ name: 'item', params: { id: it.Id } })"
          @end="onRailEnd"
          @scroll-pos="onRailScroll"
          @active="onRailActive"
        />
        <div v-else ref="gridRef" class="grid" @scroll.passive="onGridScroll">
          <MediaCard v-for="item in items" :key="item.Id" :item="item" :width="164" />
        </div>
      </template>
      <div v-else class="empty-state">
        <Icon name="search" :size="28" />
        <h3>Ничего не найдено</h3>
        <p v-if="search">Попробуйте изменить запрос.</p>
        <p v-else>В этой библиотеке пока нет элементов.</p>
      </div>
      <div v-if="items.length < total && !isRail" class="more-wrap">
        <button class="btn" type="button" :disabled="loadingMore" @click="loadMore">
          <span v-if="loadingMore" class="spinner" />
          <template v-else>Показать ещё ({{ items.length }} из {{ total }})</template>
        </button>
      </div>
    </template>
  </div>
</template>

<style scoped lang="scss">
.title-wrap {
  display: flex;
  align-items: center;
  gap: 8px;
  min-width: 0;
}
.toolbar {
  display: flex;
  align-items: center;
  gap: 8px;
  flex-wrap: wrap;
}
.search {
  width: 230px;
}
.sort {
  width: 190px;
}
.grid {
  display: grid;
  grid-template-columns: repeat(auto-fill, minmax(150px, 1fr));
  gap: 18px 14px;
  align-items: start;
}
.grid :deep(.media-card) {
  width: 100% !important;
}
.skeleton {
  aspect-ratio: 2 / 3;
  border-radius: 12px;
  background: var(--surface);
}
.lib-layout {
  display: flex;
  align-items: center;
  gap: 4px;
}
.lib-layout-btn {
  padding: 0 10px;
  min-height: 32px;
}

/* ---------- Big Picture: full-height shelves, horizontal carousel ---------- */
:global(html.platform-bigpicture .library .page-header) {
  margin-bottom: 4px;
}
:global(html.platform-bigpicture .library .toolbar) {
  flex-wrap: nowrap;
}
:global(html.platform-bigpicture .library .search) {
  width: clamp(170px, calc(var(--bp-vw, 100vw) * 0.16), 320px);
}
:global(html.platform-bigpicture .library .sort) {
  width: clamp(140px, calc(var(--bp-vw, 100vw) * 0.12), 240px);
}
:global(html.platform-bigpicture .library .more-wrap) {
  flex: none;
  justify-content: center;
  padding-top: 2px;
}
/* Grid view: flex rows of whole columns sized from --bp-lib-cols (CSS grid
   track sizing misbehaves inside the zoomed shell). The grid is a shrinking
   flex child so the Now Playing bar never covers the last poster row. */
:global(html.platform-bigpicture .library .grid) {
  --lib-cols: var(--bp-lib-cols, 6);
  --lib-gap-x: clamp(12px, calc(var(--bp-vw, 100vw) * 0.012), 24px);
  --lib-card-w: calc((100% - (var(--lib-cols) - 1) * var(--lib-gap-x)) / var(--lib-cols));
  flex: 1 1 auto;
  min-height: 0;
  display: flex;
  flex-wrap: wrap;
  align-content: flex-start;
  align-items: flex-start;
  gap: clamp(14px, calc(var(--bp-vh, 100vh) * 0.026), 24px) var(--lib-gap-x);
  overflow-x: hidden;
  overflow-y: auto;
  padding: 12px 14px 28px;
  margin: 0 -14px;
  scrollbar-width: none;
  scroll-padding: 20px;
  -webkit-overflow-scrolling: touch;
}
:global(html.platform-bigpicture .library .grid::-webkit-scrollbar) {
  display: none;
}
:global(html.platform-bigpicture .library .grid .media-card) {
  flex: 0 0 var(--lib-card-w) !important;
  width: var(--lib-card-w) !important;
  min-width: 0;
  max-width: none;
}
:global(html.platform-bigpicture .library .grid .media-card .art) {
  width: 100%;
  height: auto;
  aspect-ratio: 2 / 3;
}
:global(html.platform-bigpicture .library .skeleton) {
  flex: 0 0 var(--lib-card-w);
  width: var(--lib-card-w);
  aspect-ratio: 2 / 3;
  height: auto;
}
:global(html.platform-bigpicture .library .shuffle-all) {
  gap: 7px;
  white-space: nowrap;
}
:global(html.platform-bigpicture .library .shuffle-all.is-busy) {
  opacity: 0.75;
}
:global(html.bp-compact.platform-bigpicture .library .shuffle-all) {
  padding: 0 12px;
  font-size: 12.5px;
}

/* Carousel layout: one big row filling the remaining height, the focused
   card expands its info panel to the right (see CatalogRail). */
:global(html.platform-bigpicture .library.lib-rail-mode) {
  padding-left: 28px;
  padding-right: 28px;
}
:global(html.platform-bigpicture .library.lib-rail-mode .page-header) {
  padding: 0 4px;
}
</style>
