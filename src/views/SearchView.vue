<script setup lang="ts">
import { nextTick, onBeforeUnmount, onMounted, ref } from 'vue';
import { useRouter } from 'vue-router';
import Icon from '@/components/Icon.vue';
import MediaCard from '@/components/MediaCard.vue';
import { api } from '@/lib/api';
import { bp } from '@/lib/bigpicture';
import { searchCache } from '@/lib/pageCache';
import type { BaseItem } from '@/lib/types';

const router = useRouter();
// Restored from the last visit so Back shows the same results instantly.
const term = ref(searchCache.term);
const items = ref<BaseItem[]>(searchCache.items);
const total = ref(searchCache.total);
const loading = ref(false);
const searched = ref(searchCache.searched);
const error = ref<string | null>(null);
const resultsEl = ref<HTMLElement | null>(null);
let timer: number | undefined;
let seq = 0;

function saveSearchCache(): void {
  searchCache.term = term.value;
  searchCache.items = items.value;
  searchCache.total = total.value;
  searchCache.searched = searched.value;
  searchCache.scrollTop = resultsEl.value?.scrollTop ?? searchCache.scrollTop;
}

function onResultsScroll(): void {
  searchCache.scrollTop = resultsEl.value?.scrollTop ?? 0;
}

async function runSearch(focusResults = false) {
  const query = term.value.trim();
  if (!query) {
    items.value = [];
    total.value = 0;
    searched.value = false;
    error.value = null;
    saveSearchCache();
    return;
  }
  const mySeq = ++seq;
  loading.value = true;
  error.value = null;
  try {
    const result = await api.searchItems(query);
    if (mySeq !== seq) return;
    items.value = result.Items;
    total.value = result.TotalRecordCount;
    searched.value = true;
    saveSearchCache();
    if (
      focusResults &&
      items.value.length &&
      !bp.oskOpen &&
      !bp.quickAccessOpen &&
      document.documentElement.classList.contains('platform-bigpicture')
    ) {
      await nextTick();
      resultsEl.value?.querySelector<HTMLElement>('.media-card')?.focus();
    }
  } catch (e) {
    if (mySeq !== seq) return;
    error.value = e instanceof Error ? e.message : String(e);
  } finally {
    if (mySeq === seq) loading.value = false;
  }
}

function onInput() {
  window.clearTimeout(timer);
  timer = window.setTimeout(() => void runSearch(), 320);
}

function onKeydown(event: KeyboardEvent): void {
  if (event.key !== 'Escape' || event.defaultPrevented) return;
  if (document.documentElement.classList.contains('vesper-cinema')) return;
  // Back from the results rail returns focus to the search field first.
  if (resultsEl.value?.contains(document.activeElement)) {
    event.preventDefault();
    document.querySelector<HTMLInputElement>('.search-input')?.focus();
    return;
  }
  event.preventDefault();
  if (window.history.length > 1) router.back();
  else void router.push('/');
}

onMounted(() => {
  window.addEventListener('keydown', onKeydown);
  if (searchCache.term && searchCache.scrollTop > 0) {
    void nextTick(() => {
      if (resultsEl.value) resultsEl.value.scrollTop = searchCache.scrollTop;
    });
  }
});
onBeforeUnmount(() => {
  window.clearTimeout(timer);
  saveSearchCache();
  window.removeEventListener('keydown', onKeydown);
});
</script>

<template>
  <div class="page search-page">
    <header class="page-header">
      <h1>Поиск</h1>
    </header>

    <div class="search-box">
      <Icon name="search" :size="20" />
      <input
        v-model="term"
        class="search-input"
        type="search"
        placeholder="Фильмы, сериалы, музыка, эпизоды…"
        autofocus
        data-focus-key="search-input"
        @input="onInput"
        @keydown.enter="runSearch(true)"
      />
      <span v-if="loading" class="spinner" />
    </div>

    <div v-if="error" class="empty-state">
      <Icon name="info" :size="28" />
      <h3>Ошибка поиска</h3>
      <p>{{ error }}</p>
    </div>

    <template v-else-if="searched && items.length">
      <p class="hint count">Найдено: {{ total }}</p>
      <div ref="resultsEl" class="grid" @scroll.passive="onResultsScroll">
        <MediaCard v-for="item in items" :key="item.Id" :item="item" :width="164" />
      </div>
    </template>

    <div v-else-if="searched && !loading" class="empty-state">
      <Icon name="search" :size="28" />
      <h3>Ничего не найдено</h3>
      <p>Попробуйте другой запрос.</p>
    </div>

    <div v-else-if="!term.trim()" class="empty-state">
      <Icon name="search" :size="28" />
      <h3>Начните вводить название</h3>
      <p>Поиск идёт по всей медиатеке Jellyfin: фильмы, сериалы, эпизоды, альбомы и треки.</p>
    </div>
  </div>
</template>

<style scoped lang="scss">
.search-box {
  display: flex;
  align-items: center;
  gap: 10px;
  padding: 10px 16px;
  border-radius: 14px;
  background: var(--bg-elev);
  border: 1px solid var(--border);
  color: var(--muted);
  margin-bottom: 20px;
  max-width: 720px;
}
.search-box:focus-within {
  border-color: var(--accent);
}
.search-input {
  flex: 1;
  background: none;
  border: none;
  outline: none;
  font-size: 16px;
  color: var(--text);
  padding: 2px 0;
}
.search-input::placeholder {
  color: var(--muted);
}
.count {
  margin: 0 0 12px;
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

/* Android TV: flat search line + horizontal poster rail (no page scroll) */
:global(html.platform-bigpicture .search-page) {
  max-width: none;
  overflow: hidden;
}
:global(html.platform-bigpicture .search-page .page-header) {
  margin-bottom: 4px;
}
:global(html.platform-bigpicture .search-page .page-header h1) {
  font-size: 28px;
}
/* Same rounded field as the library search / selects. */
:global(html.platform-bigpicture .search-page .search-box) {
  flex: none;
  max-width: 780px;
  height: var(--bp-ctl-h, 44px);
  margin: 0 0 10px;
  padding: 0 14px;
  gap: 10px;
  border: 1px solid rgba(255, 255, 255, 0.1);
  border-radius: var(--bp-r-sm, 12px);
  background: rgba(255, 255, 255, 0.045);
  color: rgba(255, 255, 255, 0.7);
  transition:
    background-color 0.18s ease,
    border-color 0.18s ease,
    color 0.18s ease;
}
:global(html.platform-bigpicture .search-page .search-box:focus-within) {
  background: var(--tv-focus);
  border-color: var(--tv-focus);
  color: var(--accent-ink);
  outline: none;
}
:global(html.platform-bigpicture .search-page .search-box:focus-within svg) {
  color: var(--accent-ink) !important;
}
:global(html.platform-bigpicture .search-page .search-input) {
  height: auto;
  font-size: 15px;
  color: #fff;
}
:global(html.platform-bigpicture .search-page .search-box:focus-within .search-input),
:global(html.platform-bigpicture .search-page .search-box:focus-within .search-input::placeholder) {
  color: var(--accent-ink) !important;
}
:global(html.platform-bigpicture .search-page .search-box:focus-within .search-input::placeholder) {
  color: rgba(21, 17, 5, 0.55) !important;
}
:global(html.platform-bigpicture .search-page .search-input:focus) {
  outline: none !important;
}
:global(html.platform-bigpicture .search-page .count) {
  flex: none;
  margin: 0 0 6px;
  font-size: 13px;
}
:global(html.platform-bigpicture .search-page .grid) {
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
}
:global(html.platform-bigpicture .search-page .grid::-webkit-scrollbar) {
  display: none;
}
:global(html.platform-bigpicture .search-page .grid .media-card) {
  flex: 0 0 var(--lib-card-w) !important;
  width: var(--lib-card-w) !important;
  min-width: 0;
  max-width: none;
}
:global(html.platform-bigpicture .search-page .grid .media-card .art) {
  width: 100%;
  height: auto;
  aspect-ratio: 2 / 3;
}
:global(html.platform-bigpicture .search-page .empty-state) {
  flex: 1;
  padding: 20px 16px;
  gap: 8px;
  justify-content: center;
}
:global(html.platform-bigpicture .search-page .empty-state h3) {
  font-size: 19px;
}
:global(html.platform-bigpicture .search-page .empty-state p) {
  margin: 0;
  max-width: 560px;
  font-size: 14px;
}
</style>
