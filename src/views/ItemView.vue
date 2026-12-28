<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, onMounted, ref, watch } from 'vue';
import { useRoute, useRouter } from 'vue-router';
import Icon from '@/components/Icon.vue';
import { api } from '@/lib/api';
import {
  canPlayDirectly,
  formatRuntime,
  formatTicks,
  heroArtwork,
  imageUrl,
  itemSubtitle,
  itemTypeLabel,
  landscapeUrl,
  posterUrl,
} from '@/lib/format';
import { itemCache, saveItemCache } from '@/lib/pageCache';
import { createPosterQuality } from '@/lib/posterQuality';
import { itemQualityInfo, loadSeriesQuality, type QualityInfo } from '@/lib/quality';
import {
  applyStatusBarTone,
  DEFAULT_STATUS_BAR_TONE,
  isMobileStatusBarPlatform,
  resetStatusBarTone,
  sampleStatusBarTone,
} from '@/lib/statusBar';
import type { BaseItem, Person } from '@/lib/types';
import { usePlayerStore } from '@/stores/player';
import { useUiStore } from '@/stores/ui';

const route = useRoute();
const router = useRouter();
const player = usePlayerStore();
const ui = useUiStore();

const item = ref<BaseItem | null>(null);
const similar = ref<BaseItem[]>([]);
const seasons = ref<BaseItem[]>([]);
const episodes = ref<BaseItem[]>([]);
const selectedSeasonId = ref<string | null>(null);
const tracks = ref<BaseItem[]>([]);
const loading = ref(true);
const episodesLoading = ref(false);
const error = ref<string | null>(null);
const busy = ref(false);
const showFullOverview = ref(false);
const failedCastImages = ref<Record<string, boolean>>({});
type TvDockTab = 'episodes' | 'tracks' | 'cast' | 'similar';
const tvTab = ref<TvDockTab>('similar');
const similarLoaded = ref(false);

// Episodes per season stay cached for the session so flipping seasons back
// and forth is instant and never flashes a spinner or shifts the rail.
const seasonEpisodesCache = new Map<string, BaseItem[]>();
const episodesListRef = ref<HTMLElement | null>(null);

function applyEpisodes(list: BaseItem[]): void {
  episodes.value = list;
  void nextTick(() => {
    if (episodesListRef.value) episodesListRef.value.scrollLeft = 0;
  });
}

const similarQuality = createPosterQuality();
function similarQualityLabel(target: BaseItem): string {
  return similarQuality.label(target);
}

const isSeries = computed(() => item.value?.Type === 'Series');
const isSeason = computed(() => item.value?.Type === 'Season');
const isAlbum = computed(() => item.value?.Type === 'MusicAlbum');
const isAudio = computed(() => item.value?.Type === 'Audio');
const isSinglePlayable = computed(() => canPlayDirectly(item.value) && !isAlbum.value);

const artwork = computed(() => heroArtwork(item.value, 1800));
const heroArt = computed(() => artwork.value.url);
const isPosterHero = computed(() => artwork.value.portrait);

const directQuality = computed(() => itemQualityInfo(item.value));
const seriesQuality = ref<QualityInfo | null>(null);
const qualityLabel = computed(() => directQuality.value?.label || seriesQuality.value?.label || '');

let statusBarSeq = 0;
async function syncStatusBar(): Promise<void> {
  if (!isMobileStatusBarPlatform()) return;
  const seq = ++statusBarSeq;
  const src = heroArt.value;
  if (!src) {
    void applyStatusBarTone(DEFAULT_STATUS_BAR_TONE);
    return;
  }
  const tone = await sampleStatusBarTone(src);
  if (seq !== statusBarSeq) return;
  void applyStatusBarTone(tone ?? DEFAULT_STATUS_BAR_TONE);
}

watch(
  heroArt,
  () => {
    void syncStatusBar();
  },
  { immediate: true },
);

watch(
  () => [item.value?.Id, item.value?.Type] as const,
  async ([id, type]) => {
    seriesQuality.value = null;
    if (!id || type !== 'Series' || directQuality.value) return;
    const quality = await loadSeriesQuality(id);
    if (item.value?.Id === id) seriesQuality.value = quality;
  },
  { immediate: true },
);

const selectedSeason = computed(
  () => seasons.value.find((season) => season.Id === selectedSeasonId.value) ?? null,
);

const resumeTicks = computed(() => item.value?.UserData?.PlaybackPositionTicks ?? 0);
const isFavorite = computed(() => !!item.value?.UserData?.IsFavorite);
const isPlayed = computed(() => !!item.value?.UserData?.Played);

function progressPercent(target: BaseItem | null | undefined): number {
  if (!target) return 0;
  const ud = target.UserData;
  if (!ud) return 0;
  if (ud.PlayedPercentage != null) {
    return Math.min(100, Math.max(0, ud.PlayedPercentage));
  }
  const runtime = target.RunTimeTicks ?? target.MediaSources?.[0]?.RunTimeTicks ?? 0;
  const pos = ud.PlaybackPositionTicks ?? 0;
  if (runtime > 0 && pos > 0) return Math.min(100, (pos / runtime) * 100);
  return 0;
}

function isEpInProgress(ep: BaseItem): boolean {
  const pos = ep.UserData?.PlaybackPositionTicks ?? 0;
  if (pos <= 0 || ep.UserData?.Played) return false;
  return progressPercent(ep) < 98;
}

const canResume = computed(() => {
  const it = item.value;
  if (!it || !isSinglePlayable.value || isPlayed.value) return false;
  return resumeTicks.value > 0 && progressPercent(it) < 98;
});

const nextEpisode = computed<BaseItem | null>(() => {
  if (!isSeries.value && !isSeason.value) return null;
  const list = episodes.value;
  return list.find((ep) => isEpInProgress(ep)) ?? list.find((ep) => !ep.UserData?.Played) ?? null;
});

const nextEpisodeLabel = computed(() => {
  const ep = nextEpisode.value;
  if (!ep) return '';
  const seasonNum = ep.ParentIndexNumber ?? selectedSeason.value?.IndexNumber;
  const epNum = ep.IndexNumber;
  const code =
    seasonNum != null && epNum != null
      ? `S${seasonNum}:E${String(epNum).padStart(2, '0')}`
      : epNum != null
        ? `E${String(epNum).padStart(2, '0')}`
        : '';
  return code ? `${code} · ${ep.Name ?? 'Эпизод'}` : ep.Name ?? 'Следующий эпизод';
});

const primaryLabel = computed(() => {
  if (isAlbum.value || isAudio.value) return 'Слушать';
  if (isSeries.value || isSeason.value) {
    return nextEpisode.value && isEpInProgress(nextEpisode.value) ? 'Продолжить' : 'Смотреть';
  }
  return canResume.value ? 'Продолжить' : 'Смотреть';
});

const playProgress = computed<number | null>(() => {
  if (isSeries.value || isSeason.value) {
    const ep = nextEpisode.value;
    if (!ep || !isEpInProgress(ep)) return null;
    return Math.max(2, Math.min(100, progressPercent(ep)));
  }
  if (!canResume.value) return null;
  return Math.max(2, Math.min(100, progressPercent(item.value)));
});

const actionHint = computed(() => {
  if (isSeries.value || isSeason.value) return nextEpisodeLabel.value;
  if (canResume.value) return `с ${formatTicks(resumeTicks.value)}`;
  return '';
});

const primaryIds = computed<string[]>(() => {
  const it = item.value;
  if (!it) return [];
  if (isAlbum.value) return tracks.value.map((t) => t.Id);
  if (isSeries.value || isSeason.value) return episodes.value.map((e) => e.Id);
  return [it.Id];
});

const originalTitle = computed(() => {
  const it = item.value;
  if (!it?.OriginalTitle) return '';
  return it.OriginalTitle.trim() !== (it.Name ?? '').trim() ? it.OriginalTitle : '';
});

const genres = computed(() => {
  const list = item.value?.Genres ?? [];
  const seen = new Set<string>();
  const out: string[] = [];
  for (const raw of list) {
    const value = raw.trim();
    if (!value) continue;
    const key = value.toLocaleLowerCase('ru');
    if (seen.has(key)) continue;
    seen.add(key);
    out.push(value.charAt(0).toLocaleUpperCase('ru') + value.slice(1));
    if (out.length >= 3) break;
  }
  return out;
});

function plural(n: number, one: string, few: string, many: string): string {
  const mod10 = n % 10;
  const mod100 = n % 100;
  if (mod10 === 1 && mod100 !== 11) return `${n} ${one}`;
  if (mod10 >= 2 && mod10 <= 4 && (mod100 < 12 || mod100 > 14)) return `${n} ${few}`;
  return `${n} ${many}`;
}

const runtimeLabel = computed(() => {
  const it = item.value;
  if (!it) return '';
  if (it.Type === 'Series') {
    return seasons.value.length ? plural(seasons.value.length, 'сезон', 'сезона', 'сезонов') : '';
  }
  if (it.Type === 'Season') {
    return episodes.value.length ? plural(episodes.value.length, 'серия', 'серии', 'серий') : '';
  }
  if (it.Type === 'MusicAlbum') {
    return tracks.value.length ? plural(tracks.value.length, 'трек', 'трека', 'треков') : '';
  }
  return formatRuntime(it.RunTimeTicks ?? it.MediaSources?.[0]?.RunTimeTicks);
});

const ageRating = computed(() => {
  const raw = (item.value?.OfficialRating ?? '').trim();
  if (!raw) return '';
  return raw.replace(/^age\s*/i, '').toUpperCase();
});

const communityRating = computed(() => item.value?.CommunityRating ?? null);
const overviewText = computed(() => item.value?.Overview ?? '');
const overviewEl = ref<HTMLElement | null>(null);
const overviewOverflow = ref(false);
// Only descriptions that can fill more than three lines get the toggle; the
// temporary clamp lets us measure real overflow instead of guessing by length.
const overviewCandidate = computed(() => overviewText.value.length > 140);

async function measureOverview(): Promise<void> {
  await nextTick();
  const el = overviewEl.value;
  if (!el || !item.value) {
    overviewOverflow.value = false;
    return;
  }
  if (showFullOverview.value) return;
  overviewOverflow.value = el.scrollHeight > el.clientHeight + 2;
}

const cast = computed<Person[]>(() => {
  const people = (item.value?.People ?? []).filter((p) => p.Name?.trim());
  const actors = people.filter((p) => p.Type === 'Actor');
  const list = actors.length ? actors : people;
  const seen = new Set<string>();
  const out: Person[] = [];
  for (const person of list) {
    const key = person.Id || person.Name || '';
    if (seen.has(key)) continue;
    seen.add(key);
    out.push(person);
    if (out.length >= 12) break;
  }
  return out;
});

const tvDockTabs = computed<{ key: TvDockTab; label: string }[]>(() => {
  const tabs: { key: TvDockTab; label: string }[] = [];
  if (isSeries.value || isSeason.value) tabs.push({ key: 'episodes', label: 'Эпизоды' });
  if (isAlbum.value) tabs.push({ key: 'tracks', label: 'Треки' });
  if (cast.value.length) tabs.push({ key: 'cast', label: 'В ролях' });
  if (similar.value.length) tabs.push({ key: 'similar', label: 'Похожее' });
  return tabs;
});
watch(
  [tvDockTabs, similarLoaded],
  ([tabs, done]) => {
    if (!tabs.length) return;
    if (tabs.some((tab) => tab.key === tvTab.value)) return;
    if (!done && tvTab.value === 'similar') return;
    tvTab.value = tabs[0].key;
  },
  { immediate: true },
);

const tvMetaParts = computed<{ text: string; cls?: string }[]>(() => {
  const it = item.value;
  if (!it) return [];
  const parts: { text: string; cls?: string }[] = [];
  if (communityRating.value != null) {
    parts.push({ text: `${communityRating.value.toFixed(1)} IMDb`, cls: 'tv-imdb' });
  }
  if (it.ProductionYear) parts.push({ text: String(it.ProductionYear) });
  if (runtimeLabel.value) parts.push({ text: runtimeLabel.value });
  if (genres.value.length) parts.push({ text: genres.value.join(' · '), cls: 'tv-genres' });
  return parts;
});

const directorsLine = computed(() => {
  const seen = new Set<string>();
  const names: string[] = [];
  for (const person of item.value?.People ?? []) {
    if (person.Type !== 'Director' || !person.Name?.trim()) continue;
    const name = person.Name.trim();
    if (seen.has(name)) continue;
    seen.add(name);
    names.push(name);
  }
  if (!names.length) return '';
  const shown = names.slice(0, 2).join(', ');
  const suffix = names.length > 2 ? ` +${names.length - 2}` : '';
  return `${names.length === 1 ? 'Режиссёр' : 'Режиссёры'}: ${shown}${suffix}`;
});

function castImage(person: Person): string {
  if (!person.Id || !person.PrimaryImageTag || failedCastImages.value[person.Id]) return '';
  return imageUrl(person.Id, 'Primary', { tag: person.PrimaryImageTag, max: 180 });
}

function markCastFailed(id: string | null | undefined): void {
  if (!id) return;
  failedCastImages.value = { ...failedCastImages.value, [id]: true };
}

function initials(name: string | null | undefined): string {
  const words = (name ?? '').trim().split(/\s+/).filter(Boolean);
  if (!words.length) return '?';
  return words
    .slice(0, 2)
    .map((word) => word.charAt(0).toLocaleUpperCase('ru'))
    .join('');
}

function similarPoster(sim: BaseItem): string {
  return posterUrl(sim, 420) || landscapeUrl(sim, 420);
}

function similarMeta(sim: BaseItem): string {
  const parts: string[] = [];
  if (sim.ProductionYear) parts.push(String(sim.ProductionYear));
  const runtime = formatRuntime(sim.RunTimeTicks ?? sim.MediaSources?.[0]?.RunTimeTicks);
  if (runtime) parts.push(runtime);
  else if (sim.Type === 'Series') parts.push('Сериал');
  else if (sim.Type === 'Movie') parts.push('Фильм');
  return parts.join(' · ');
}

function openItem(target: BaseItem): void {
  if (!target?.Id) return;
  void router.push({ name: 'item', params: { id: target.Id } });
}

function episodeThumb(ep: BaseItem): string {
  const tag = ep.ImageTags?.Primary;
  if (tag) return imageUrl(ep.Id, 'Primary', { tag, max: 440 });
  const backdropTag = ep.BackdropImageTags?.[0];
  if (backdropTag) return imageUrl(ep.Id, 'Backdrop', { tag: backdropTag, max: 440 });
  return '';
}

function episodeCode(ep: BaseItem, index: number): string {
  const seasonNum = ep.ParentIndexNumber ?? selectedSeason.value?.IndexNumber;
  const epNum = ep.IndexNumber ?? index + 1;
  return seasonNum != null
    ? `S${seasonNum} E${String(epNum).padStart(2, '0')}`
    : `E${String(epNum).padStart(2, '0')}`;
}

function saveCurrentItemCache(id: string): void {
  const it = item.value;
  if (!it || it.Id !== id) return;
  saveItemCache(id, {
    item: it,
    seasons: seasons.value,
    episodes: episodes.value,
    tracks: tracks.value,
    similar: similar.value,
    similarLoaded: similarLoaded.value,
    selectedSeasonId: selectedSeasonId.value,
    tvTab: tvTab.value,
  });
}

function hydrateItemFromCache(id: string): boolean {
  const cached = itemCache.get(id);
  if (!cached) return false;
  item.value = cached.item;
  seasons.value = cached.seasons;
  episodes.value = cached.episodes;
  tracks.value = cached.tracks;
  similar.value = cached.similar;
  similarLoaded.value = cached.similarLoaded;
  selectedSeasonId.value = cached.selectedSeasonId;
  tvTab.value = cached.tvTab as TvDockTab;
  loading.value = false;
  episodesLoading.value = false;
  return true;
}

async function load() {
  const id = String(route.params.id ?? '');
  if (!id) return;
  // Returning to a title paints from cache at once; fresh data revalidates
  // silently in the background without resetting the visible content.
  const cached = hydrateItemFromCache(id);
  error.value = null;
  showFullOverview.value = false;
  failedCastImages.value = {};
  if (!cached) {
    loading.value = true;
    item.value = null;
    similarLoaded.value = false;
    similar.value = [];
    seasons.value = [];
    episodes.value = [];
    tracks.value = [];
    selectedSeasonId.value = null;
  }
  try {
    const loaded = await api.getItem(id);
    item.value = loaded;
    tvTab.value =
      loaded.Type === 'Series' || loaded.Type === 'Season'
        ? 'episodes'
        : loaded.Type === 'MusicAlbum'
          ? 'tracks'
          : 'similar';
    void api
      .getSimilar(id, 12)
      .then((list) => (similar.value = list))
      .catch(() => {})
      .finally(() => {
        similarLoaded.value = true;
      });
    if (loaded.Type === 'Series') {
      const list = await api.getSeasons(id);
      seasons.value = list;
      const currentSeasonValid = selectedSeasonId.value != null && list.some((s) => s.Id === selectedSeasonId.value);
      if (!cached || !currentSeasonValid) {
        const withResume = list.find((s) => (s.UserData?.UnplayedItemCount ?? 0) > 0) ?? list[0];
        if (withResume) await selectSeason(withResume.Id);
      } else if (selectedSeasonId.value) {
        // Refresh the already-visible season in place (no spinner flash).
        try {
          const fresh = await api.getEpisodes(id, selectedSeasonId.value);
          seasonEpisodesCache.set(`${id}:${selectedSeasonId.value}`, fresh);
          episodes.value = fresh;
        } catch {
          /* keep cached episodes */
        }
      }
    } else if (loaded.Type === 'Season' && loaded.SeriesId) {
      if (!cached || selectedSeasonId.value !== loaded.Id) await selectSeason(loaded.Id);
    } else if (loaded.Type === 'MusicAlbum') {
      const result = await api.libraryItems(loaded.Id, 'music', {
        includeItemTypes: ['Audio'],
        limit: 200,
        startIndex: 0,
        sortBy: 'IndexNumber',
        sortOrder: 'Ascending',
      });
      tracks.value = result.Items;
    }
    saveCurrentItemCache(id);
  } catch (e) {
    if (!cached) error.value = e instanceof Error ? e.message : String(e);
  } finally {
    loading.value = false;
    saveCurrentItemCache(id);
    void measureOverview();
    if (document.documentElement.classList.contains('platform-bigpicture') && item.value) {
      void nextTick(() => {
        const active = document.activeElement;
        if (
          !active ||
          active === document.body ||
          active.classList.contains('glass-btn') ||
          active.closest('.skeleton-hero')
        ) {
          document.querySelector<HTMLElement>('.item-page .hero-play')?.focus();
        }
      });
    }
  }
}

async function selectSeason(seasonId: string) {
  const it = item.value;
  const seriesId = it?.Type === 'Series' ? it.Id : it?.SeriesId;
  if (!seriesId) return;
  if (selectedSeasonId.value === seasonId && episodes.value.length) return;
  selectedSeasonId.value = seasonId;
  const cacheKey = `${seriesId}:${seasonId}`;
  const cached = seasonEpisodesCache.get(cacheKey);
  if (cached) {
    // Instant switch from the session cache: no spinner, no height change.
    episodesLoading.value = false;
    applyEpisodes(cached);
    saveCurrentItemCache(String(route.params.id ?? ''));
    return;
  }
  // Keep the previous season's cards on screen while the next season loads so
  // the rail never collapses/re-expands and focus does not jump.
  episodesLoading.value = true;
  try {
    const list = await api.getEpisodes(seriesId, seasonId);
    seasonEpisodesCache.set(cacheKey, list);
    if (selectedSeasonId.value !== seasonId) return;
    applyEpisodes(list);
    saveCurrentItemCache(String(route.params.id ?? ''));
  } catch (e) {
    if (selectedSeasonId.value === seasonId) {
      ui.toast(e instanceof Error ? e.message : String(e), 'error');
    }
  } finally {
    if (selectedSeasonId.value === seasonId) episodesLoading.value = false;
  }
}

async function playMain() {
  const it = item.value;
  if (!it) return;
  if (isAlbum.value) {
    if (!tracks.value.length) return;
    const firstResume = tracks.value[0].UserData?.PlaybackPositionTicks ?? 0;
    await player.playItems(
      tracks.value.map((t) => t.Id),
      0,
      false,
      firstResume || null,
    );
    return;
  }
  if (isSeries.value || isSeason.value) {
    if (!episodes.value.length) {
      ui.toast('В этом сезоне нет эпизодов', 'info');
      return;
    }
    const next = nextEpisode.value;
    if (next) {
      const index = episodes.value.findIndex((e) => e.Id === next.Id);
      if (index >= 0) {
        await playFromEpisode(next, index);
        return;
      }
    }
    await playFromEpisode(episodes.value[0], 0);
    return;
  }
  await player.playItems([it.Id], 0, false, canResume.value ? resumeTicks.value : null);
}

async function playShuffle() {
  const it = item.value;
  if (!it) return;
  if (isSinglePlayable.value && primaryIds.value.length <= 1) {
    await player.playItems([it.Id], 0, false, 0);
    return;
  }
  if (!primaryIds.value.length) {
    ui.toast('Нечего воспроизводить', 'info');
    return;
  }
  await player.playItems(primaryIds.value, 0, true, null);
}

async function playFromEpisode(episode: BaseItem, index: number) {
  const ids = episodes.value.slice(index).map((e) => e.Id);
  if (!ids.length) return;
  const startTicks = isEpInProgress(episode)
    ? (episode.UserData?.PlaybackPositionTicks ?? null)
    : null;
  await player.playItems(ids, 0, false, startTicks);
}

async function playFromTrack(index: number) {
  if (!tracks.value.length) return;
  await player.playItems(
    tracks.value.map((t) => t.Id),
    index,
    false,
    0,
  );
}

async function enqueue(ids: string[]) {
  if (!ids.length) return;
  await player.appendItems(ids, false);
  ui.toast(`Добавлено в очередь: ${ids.length}`, 'success', 1900, { icon: 'queue' });
}

async function toggleFavorite() {
  const it = item.value;
  if (!it) return;
  try {
    await api.setFavorite(it.Id, !isFavorite.value);
    it.UserData = { ...(it.UserData ?? {}), IsFavorite: !isFavorite.value };
    saveCurrentItemCache(String(route.params.id ?? ''));
    ui.toast(isFavorite.value ? 'Добавлено в избранное' : 'Убрано из избранного', 'success', 1900, {
      icon: isFavorite.value ? 'heart-fill' : 'heart',
    });
  } catch (e) {
    ui.toast(e instanceof Error ? e.message : String(e), 'error');
  }
}

async function togglePlayed() {
  const it = item.value;
  if (!it) return;
  busy.value = true;
  try {
    await api.setPlayed(it.Id, !isPlayed.value);
    it.UserData = { ...(it.UserData ?? {}), Played: !isPlayed.value };
    saveCurrentItemCache(String(route.params.id ?? ''));
    ui.toast(isPlayed.value ? 'Отмечено просмотренным' : 'Отметка снята', 'success', 1900, {
      icon: isPlayed.value ? 'check' : 'refresh',
    });
  } catch (e) {
    ui.toast(e instanceof Error ? e.message : String(e), 'error');
  } finally {
    busy.value = false;
  }
}

function goBack() {
  if (window.history.length > 1) router.back();
  else void router.push('/');
}

function onResize(): void {
  if (!showFullOverview.value) void measureOverview();
}

function onKeydown(event: KeyboardEvent): void {
  if (event.key !== 'Escape' || event.defaultPrevented) return;
  // The cinema player overlay owns Back/Escape while it is open.
  if (document.documentElement.classList.contains('vesper-cinema')) return;
  const target = event.target as HTMLElement | null;
  if (target && /^(INPUT|TEXTAREA|SELECT)$/.test(target.tagName)) return;
  event.preventDefault();
  goBack();
}

watch(
  () => route.params.id,
  () => {
    if (route.name === 'item') void load();
  },
);

onMounted(() => {
  window.addEventListener('keydown', onKeydown);
  window.addEventListener('resize', onResize);
  void load();
});
onBeforeUnmount(() => {
  statusBarSeq += 1;
  window.removeEventListener('keydown', onKeydown);
  window.removeEventListener('resize', onResize);
  resetStatusBarTone();
});
</script>

<template>
  <div v-if="loading" class="item-page" aria-busy="true">
    <div class="skeleton-hero">
      <div class="skeleton-back shimmer" />
      <div class="skeleton-copy">
        <div class="skeleton-line w25 shimmer" />
        <div class="skeleton-line title shimmer" />
        <div class="skeleton-line w40 shimmer" />
        <div class="skeleton-chips">
          <div class="skeleton-chip shimmer" />
          <div class="skeleton-chip shimmer" />
          <div class="skeleton-chip shimmer" />
        </div>
        <div class="skeleton-line w85 shimmer" />
        <div class="skeleton-line w70 shimmer" />
        <div class="skeleton-actions">
          <div class="skeleton-play shimmer" />
          <div class="skeleton-btn shimmer" />
          <div class="skeleton-btn shimmer" />
        </div>
      </div>
    </div>
    <div class="skeleton-body" aria-hidden="true">
      <div v-for="n in 3" :key="n" class="skeleton-row">
        <div class="s-thumb shimmer" />
        <div class="s-lines">
          <span class="shimmer" />
          <span class="shimmer" />
        </div>
      </div>
    </div>
  </div>

  <div v-else-if="error" class="item-page">
    <div class="page">
      <div class="empty-state">
        <Icon name="info" :size="30" />
        <h3>Не удалось открыть элемент</h3>
        <p>{{ error }}</p>
        <div class="row-actions">
          <button class="btn" type="button" @click="goBack">Назад</button>
          <button class="btn primary" type="button" @click="load">Повторить</button>
        </div>
      </div>
    </div>
  </div>

  <div v-else-if="item" class="item-page" :class="{ 'tv-no-dock': !tvDockTabs.length }">
    <section
      class="hero"
      :class="{ 'no-art': !heroArt, 'poster-art': isPosterHero }"
    >
      <img v-if="heroArt" class="hero-art" :src="heroArt" alt="" decoding="async" />
      <div class="hero-scrim" aria-hidden="true" />

      <div class="hero-top" data-tauri-drag-region="deep">
        <button
          class="glass-btn"
          type="button"
          title="Назад (Esc)"
          aria-label="Назад"
          data-focus-key="item-back"
          @click="goBack"
        >
          <Icon name="left" :size="22" />
        </button>
        <button
          class="glass-btn tv-hero-fav"
          :class="{ on: isFavorite }"
          type="button"
          :title="isFavorite ? 'Убрать из избранного' : 'В избранное'"
          :aria-label="isFavorite ? 'Убрать из избранного' : 'В избранное'"
          :aria-pressed="isFavorite"
          data-focus-key="item-favorite"
          data-bp-action="x"
          @click="toggleFavorite"
        >
          <Icon :name="isFavorite ? 'heart-fill' : 'heart'" :size="19" />
        </button>
      </div>

      <div class="hero-inner">
        <div class="hero-copy">
          <p class="eyebrow">
            <span class="eyebrow-type">{{ itemTypeLabel(item) }}</span>
            <template v-if="originalTitle">
              <span class="eyebrow-dot" aria-hidden="true">•</span>
              <span class="eyebrow-original">{{ originalTitle }}</span>
            </template>
          </p>

          <h1 class="hero-title" :class="{ long: (item.Name?.length ?? 0) > 24 }">
            {{ item.Name ?? 'Без названия' }}
            <span v-if="item.ProductionYear" class="year">({{ item.ProductionYear }})</span>
          </h1>

          <p v-if="genres.length" class="genres">
            <template v-for="(genre, index) in genres" :key="genre">
              <span v-if="index > 0" class="genre-sep" aria-hidden="true">•</span>
              <span>{{ genre }}</span>
            </template>
          </p>

          <p v-if="tvMetaParts.length" class="tv-hero-meta">
            <template v-for="(part, index) in tvMetaParts" :key="`${part.text}-${index}`">
              <span v-if="index > 0" class="tv-dot" aria-hidden="true">•</span>
              <span :class="part.cls">{{ part.text }}</span>
            </template>
          </p>

          <div class="meta-row">
            <div class="meta-chips">
              <span v-if="runtimeLabel" class="meta-runtime">
                <Icon :name="isSeries || isSeason ? 'tv' : 'clock'" :size="16" />
                {{ runtimeLabel }}
              </span>
              <span v-if="ageRating" class="meta-chip age">{{ ageRating }}</span>
              <span v-if="qualityLabel" class="meta-chip quality">{{ qualityLabel }}</span>
              <span v-if="communityRating != null" class="meta-chip imdb">
                <span class="imdb-word">IMDb</span>
                <span>{{ communityRating.toFixed(1) }}/10</span>
              </span>
            </div>
            <button
              class="fav-btn"
              :class="{ on: isFavorite }"
              type="button"
              :title="isFavorite ? 'Убрать из избранного' : 'В избранное'"
              :aria-label="isFavorite ? 'Убрать из избранного' : 'В избранное'"
              :aria-pressed="isFavorite"
              @click="toggleFavorite"
            >
              <Icon :name="isFavorite ? 'heart-fill' : 'heart'" :size="21" />
            </button>
          </div>

          <div v-if="overviewText" class="overview-block">
            <p
              ref="overviewEl"
              class="overview"
              :class="{ clamped: !showFullOverview && (overviewOverflow || overviewCandidate) }"
            >
              {{ overviewText }}
            </p>
            <button
              v-if="overviewOverflow"
              class="read-more"
              type="button"
              @click="showFullOverview = !showFullOverview"
            >
              {{ showFullOverview ? 'Свернуть' : 'Читать далее' }}
            </button>
          </div>

          <div class="actions">
            <div class="primary-wrap">
              <button
                class="hero-play"
                :class="{ 'has-progress': playProgress != null }"
                :style="playProgress != null ? { '--im-progress': `${playProgress}%` } : undefined"
                type="button"
                :disabled="busy"
                data-focus-key="item-primary"
                @click="playMain"
              >
                <span v-if="playProgress != null" class="hero-play-fill" aria-hidden="true" />
                <span class="hero-play-label">{{ primaryLabel }}</span>
              </button>
              <span v-if="actionHint" class="action-hint" :title="actionHint">{{ actionHint }}</span>
            </div>

            <div class="secondary-actions">
              <button
                v-if="primaryIds.length > 1"
                class="action-btn action-shuffle"
                type="button"
                title="Случайный порядок"
                data-focus-key="item-shuffle"
                @click="playShuffle"
              >
                <Icon name="shuffle" :size="17" />
                Вперемешку
              </button>
              <button
                v-if="primaryIds.length"
                class="action-btn"
                type="button"
                :title="isSinglePlayable ? 'Добавить в очередь' : 'Добавить всё в очередь'"
                data-focus-key="item-queue"
                data-bp-action="y"
                @click="enqueue(primaryIds)"
              >
                <Icon name="plus" :size="17" />
                В очередь
              </button>
              <button
                class="action-btn"
                :class="{ active: isPlayed }"
                type="button"
                :aria-pressed="isPlayed"
                :disabled="busy"
                :title="isPlayed ? 'Отмечено просмотренным — снять отметку' : 'Отметить просмотренным'"
                @click="togglePlayed"
              >
                <Icon name="check" :size="17" />
                {{ isPlayed ? 'Просмотрено' : 'Отметить' }}
              </button>
            </div>
          </div>
        </div>
      </div>
    </section>

    <div class="item-body">
      <div class="body-inner">
        <div v-if="tvDockTabs.length" class="tv-dock-tabs" role="tablist" aria-label="Разделы">
          <button
            v-for="tab in tvDockTabs"
            :key="tab.key"
            class="tv-dock-tab"
            :class="{ active: tvTab === tab.key }"
            type="button"
            role="tab"
            :aria-selected="tvTab === tab.key"
            :data-focus-key="`item-tab-${tab.key}`"
            @click="tvTab = tab.key"
          >
            {{ tab.label }}
          </button>
        </div>
        <section
          v-if="isSeries || isSeason"
          class="block episodes-block tv-dock-pane"
          :class="{ 'tv-pane-active': tvTab === 'episodes' }"
        >
          <div class="section-head">
            <h2>Эпизоды</h2>
            <span class="section-aside">
              {{ episodesLoading ? 'Загрузка…' : plural(episodes.length, 'серия', 'серии', 'серий') }}
            </span>
          </div>

          <div v-if="seasons.length > 1" class="season-tabs" role="tablist" aria-label="Сезоны">
            <button
              v-for="season in seasons"
              :key="season.Id"
              class="season-tab"
              :class="{ active: selectedSeasonId === season.Id }"
              type="button"
              role="tab"
              :aria-selected="selectedSeasonId === season.Id"
              @click="selectSeason(season.Id)"
            >
              {{ season.Name ?? 'Сезон' }}
            </button>
          </div>

          <div v-if="episodesLoading && !episodes.length" class="episodes-state"><span class="spinner" /></div>
          <div v-else-if="!episodes.length" class="episodes-state">В этом сезоне нет эпизодов</div>
          <ul
            v-else
            ref="episodesListRef"
            class="episode-list"
            :class="{ 'is-loading': episodesLoading }"
            :aria-busy="episodesLoading"
          >
            <li
              v-for="(ep, index) in episodes"
              :key="ep.Id"
              class="episode"
              :class="{
                watched: ep.UserData?.Played,
                current: player.current?.itemId === ep.Id,
              }"
            >
              <button
                class="episode-main"
                type="button"
                :title="`Смотреть: ${ep.Name ?? ''}`"
                @click="playFromEpisode(ep, index)"
              >
                <span class="episode-art">
                  <img
                    v-if="episodeThumb(ep)"
                    :src="episodeThumb(ep)"
                    alt=""
                    loading="lazy"
                    decoding="async"
                  />
                  <span v-else class="episode-art-fallback"><Icon name="tv" :size="24" /></span>
                  <span class="episode-play" aria-hidden="true">
                    <Icon name="play" :size="20" />
                  </span>
                  <span v-if="isEpInProgress(ep)" class="episode-progress" aria-hidden="true">
                    <i :style="{ width: `${progressPercent(ep)}%` }" />
                  </span>
                </span>

                <span class="episode-info">
                  <span class="episode-head">
                    <span class="episode-code">{{ episodeCode(ep, index) }}</span>
                    <span class="episode-title">{{ ep.Name ?? `Эпизод ${index + 1}` }}</span>
                  </span>
                  <span class="episode-meta">
                    <span v-if="formatRuntime(ep.RunTimeTicks)">
                      {{ formatRuntime(ep.RunTimeTicks) }}
                    </span>
                    <template v-if="ep.CommunityRating">
                      <span class="meta-dot" aria-hidden="true">•</span>
                      <span>★ {{ ep.CommunityRating.toFixed(1) }}</span>
                    </template>
                    <template v-if="ep.UserData?.Played">
                      <span class="meta-dot" aria-hidden="true">•</span>
                      <span class="ep-watched">Просмотрено</span>
                    </template>
                    <template v-else-if="isEpInProgress(ep)">
                      <span class="meta-dot" aria-hidden="true">•</span>
                      <span class="ep-watched">Продолжить</span>
                    </template>
                  </span>
                  <span v-if="ep.Overview" class="episode-overview">{{ ep.Overview }}</span>
                </span>
              </button>
              <button
                class="episode-queue"
                type="button"
                title="Добавить в очередь (удерживайте A / Enter)"
                aria-label="Добавить в очередь"
                data-focus-skip
                @click="enqueue([ep.Id])"
              >
                <Icon name="plus" :size="18" />
              </button>
            </li>
          </ul>
          <div
            v-if="episodesLoading && episodes.length"
            class="episodes-loading"
            role="status"
            aria-label="Загрузка серий"
          >
            <span class="spinner" />
          </div>
        </section>

        <section
          v-if="isAlbum"
          class="block tracks-block tv-dock-pane"
          :class="{ 'tv-pane-active': tvTab === 'tracks' }"
        >
          <div class="section-head">
            <h2>Треки</h2>
            <span class="section-aside">{{ plural(tracks.length, 'трек', 'трека', 'треков') }}</span>
          </div>
          <div v-if="!tracks.length" class="episodes-state">В альбоме нет треков</div>
          <ol v-else class="track-list">
            <li
              v-for="(track, index) in tracks"
              :key="track.Id"
              class="track"
              :class="{ playing: player.current?.itemId === track.Id }"
            >
              <button
                class="track-main"
                type="button"
                :title="`Слушать: ${track.Name ?? ''}`"
                @click="playFromTrack(index)"
              >
                <span class="track-num">
                  <Icon
                    v-if="player.current?.itemId === track.Id && player.isPlaying"
                    name="volume"
                    :size="16"
                  />
                  <template v-else>{{ track.IndexNumber ?? index + 1 }}</template>
                </span>
                <span class="track-info">
                  <span class="track-title">{{ track.Name ?? 'Трек' }}</span>
                  <span class="track-sub">{{ itemSubtitle(track) }}</span>
                </span>
                <span class="track-dur">{{ formatTicks(track.RunTimeTicks) }}</span>
              </button>
              <button
                class="episode-queue"
                type="button"
                title="Добавить в очередь (удерживайте A / Enter)"
                aria-label="Добавить в очередь"
                data-focus-skip
                @click="enqueue([track.Id])"
              >
                <Icon name="plus" :size="18" />
              </button>
            </li>
          </ol>
        </section>

        <section
          v-if="cast.length"
          class="block cast-block tv-dock-pane"
          :class="{ 'tv-pane-active': tvTab === 'cast' }"
        >
          <div class="section-head">
            <h2>В ролях</h2>
            <span v-if="directorsLine" class="section-aside" :title="directorsLine">
              {{ directorsLine }}
            </span>
          </div>
          <ul class="cast-row">
            <li
              v-for="(person, index) in cast"
              :key="person.Id ?? `${person.Name ?? 'person'}-${index}`"
              class="cast-member"
              :title="person.Role ? `${person.Name} — ${person.Role}` : (person.Name ?? '')"
            >
              <span class="cast-avatar">
                <img
                  v-if="castImage(person)"
                  :src="castImage(person)"
                  :alt="person.Name ?? ''"
                  loading="lazy"
                  decoding="async"
                  @error="markCastFailed(person.Id)"
                />
                <span v-else class="cast-fallback">{{ initials(person.Name) }}</span>
              </span>
              <span class="cast-name">{{ person.Name }}</span>
            </li>
          </ul>
        </section>

        <section
          v-if="similar.length"
          class="block more-block tv-dock-pane"
          :class="{ 'tv-pane-active': tvTab === 'similar' }"
        >
          <div class="section-head">
            <h2>Похожее</h2>
            <span class="section-aside">Вам может понравиться</span>
          </div>
          <div class="more-row">
            <button
              v-for="sim in similar"
              :key="sim.Id"
              class="more-card"
              type="button"
              :title="sim.Name ?? ''"
              @click="openItem(sim)"
            >
              <span class="more-art">
                <img
                  v-if="similarPoster(sim)"
                  :src="similarPoster(sim)"
                  :alt="sim.Name ?? ''"
                  loading="lazy"
                  decoding="async"
                />
                <span v-else class="more-art-fallback">
                  <Icon :name="sim.Type === 'Series' ? 'tv' : 'film'" :size="28" />
                </span>
                <span v-if="similarQualityLabel(sim)" class="quality-badge">{{ similarQualityLabel(sim) }}</span>
                <span v-if="sim.CommunityRating" class="more-rating">
                  <span aria-hidden="true">★</span> {{ sim.CommunityRating.toFixed(1) }}
                </span>
                <span class="more-play" aria-hidden="true"><Icon name="play" :size="22" /></span>
                <span
                  v-if="progressPercent(sim) > 1 && progressPercent(sim) < 98 && !sim.UserData?.Played"
                  class="more-progress"
                  aria-hidden="true"
                >
                  <i :style="{ width: `${progressPercent(sim)}%` }" />
                </span>
              </span>
              <span class="more-title">{{ sim.Name ?? 'Без названия' }}</span>
              <span v-if="similarMeta(sim)" class="more-meta">{{ similarMeta(sim) }}</span>
            </button>
          </div>
        </section>
      </div>
    </div>
  </div>
</template>

<style scoped lang="scss">
.item-page {
  --im-pad: clamp(20px, 3.8vw, 56px);
  --im-yellow: #f5c518;
  min-height: 100%;
  background: var(--bg);
  color: #fff;
}

/* ---------- hero ---------- */
.hero {
  position: relative;
  isolation: isolate;
  display: flex;
  align-items: flex-end;
  min-height: clamp(480px, 68vh, 660px);
  padding-bottom: clamp(22px, 3.4vh, 38px);
  background: #0b0e16;
  overflow: hidden;
}
.hero-art {
  position: absolute;
  inset: 0;
  z-index: -2;
  width: 100%;
  height: 100%;
  display: block;
  object-fit: cover;
  object-position: center 24%;
}
.hero.poster-art .hero-art {
  object-position: center;
  filter: blur(36px) saturate(1.2) brightness(0.52);
  transform: scale(1.24);
}
.hero-scrim {
  position: absolute;
  inset: 0;
  z-index: -1;
  pointer-events: none;
  background:
    linear-gradient(
      180deg,
      rgba(5, 7, 12, 0.48) 0%,
      rgba(5, 7, 12, 0) 20%,
      rgba(5, 7, 12, 0) 42%,
      rgba(7, 9, 15, 0.72) 72%,
      var(--bg) 100%
    ),
    linear-gradient(
      90deg,
      rgba(5, 7, 12, 0.56) 0%,
      rgba(5, 7, 12, 0.12) 46%,
      rgba(5, 7, 12, 0) 74%
    );
}
.hero.no-art {
  background: #0d111a;
}
.hero.no-art .hero-scrim {
  background: linear-gradient(180deg, rgba(5, 7, 12, 0.15), var(--bg));
}
.hero-top {
  position: absolute;
  top: 0;
  left: 0;
  right: 0;
  z-index: 3;
  display: flex;
  align-items: center;
  justify-content: space-between;
  padding: 18px var(--im-pad) 0;
}
.glass-btn {
  width: 44px;
  height: 44px;
  display: grid;
  place-items: center;
  padding: 0;
  border-radius: 50%;
  border: 1px solid rgba(255, 255, 255, 0.16);
  background: rgba(8, 10, 16, 0.55);
  color: #fff;
  transition:
    background-color 0.18s ease,
    border-color 0.18s ease;
}
.glass-btn:hover {
  background: rgba(255, 255, 255, 0.16);
  border-color: rgba(255, 255, 255, 0.5);
}
.glass-btn:active {
  background: rgba(255, 255, 255, 0.22);
}
.hero-inner {
  position: relative;
  z-index: 2;
  width: 100%;
  max-width: 1320px;
  margin: 0 auto;
  padding: clamp(110px, 17vh, 200px) var(--im-pad) 0;
}
.hero-copy {
  max-width: 900px;
  animation: im-hero-in 0.55s var(--ease-out) both;
}
@keyframes im-hero-in {
  from {
    opacity: 0;
    transform: translateY(14px);
  }
  to {
    opacity: 1;
    transform: none;
  }
}
.eyebrow {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 8px;
  margin: 0 0 12px;
  font-size: 12px;
  font-weight: 650;
  color: rgba(255, 255, 255, 0.68);
  line-height: 1.3;
}
.eyebrow-type {
  color: var(--im-yellow);
  text-transform: uppercase;
  letter-spacing: 0.13em;
  font-weight: 750;
  font-size: 11.5px;
}
.eyebrow-dot {
  color: rgba(255, 255, 255, 0.35);
}
.eyebrow-original {
  text-transform: uppercase;
  letter-spacing: 0.08em;
  font-size: 11.5px;
  font-weight: 600;
  color: rgba(255, 255, 255, 0.56);
  overflow-wrap: anywhere;
}
.hero-title {
  margin: 0;
  font-size: clamp(36px, 4.6vw, 68px);
  line-height: 0.98;
  font-weight: 800;
  letter-spacing: -0.025em;
  text-transform: uppercase;
  color: #fff;
  text-wrap: balance;
  overflow-wrap: anywhere;
}
.hero-title.long {
  font-size: clamp(28px, 3.6vw, 52px);
}
.hero-title .year {
  font-size: 0.72em;
  font-weight: 500;
  letter-spacing: -0.01em;
  color: rgba(255, 255, 255, 0.55);
  white-space: nowrap;
  vertical-align: 0.08em;
}
.genres {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 4px 10px;
  margin: 14px 0 0;
  font-size: clamp(13.5px, 1.05vw, 16px);
  font-weight: 500;
  color: rgba(255, 255, 255, 0.8);
}
.genre-sep {
  color: rgba(255, 255, 255, 0.4);
  font-size: 0.85em;
}
.meta-row {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 16px;
  margin-top: 16px;
  max-width: 900px;
}
.meta-chips {
  display: flex;
  align-items: center;
  flex-wrap: wrap;
  gap: 8px 10px;
  min-width: 0;
}
.meta-runtime {
  display: inline-flex;
  align-items: center;
  gap: 7px;
  margin-right: 2px;
  font-size: 13.5px;
  font-weight: 600;
  color: rgba(255, 255, 255, 0.9);
  white-space: nowrap;
}
.meta-runtime .icon {
  color: rgba(255, 255, 255, 0.65);
}
.meta-chip {
  display: inline-flex;
  align-items: center;
  height: 25px;
  padding: 0 9px;
  border-radius: 6px;
  font-size: 11.5px;
  font-weight: 750;
  line-height: 1;
  white-space: nowrap;
}
.meta-chip.age {
  min-width: 36px;
  justify-content: center;
  background: rgba(255, 255, 255, 0.15);
  border: 1px solid rgba(255, 255, 255, 0.12);
  color: #fff;
  letter-spacing: 0.03em;
}
.meta-chip.quality {
  background: #c62828;
  color: #fff;
  text-transform: uppercase;
  letter-spacing: 0.045em;
  font-weight: 800;
}
.meta-chip.imdb {
  gap: 5px;
  padding: 0 10px;
  background: var(--im-yellow);
  color: #14110a;
  font-weight: 800;
}
.imdb-word {
  font-weight: 900;
}
.fav-btn {
  flex: none;
  width: 46px;
  height: 46px;
  display: grid;
  place-items: center;
  padding: 0;
  border-radius: 50%;
  border: 1.5px solid rgba(255, 255, 255, 0.62);
  background: rgba(8, 10, 16, 0.45);
  color: #fff;
  transition:
    background-color 0.18s ease,
    border-color 0.18s ease,
    color 0.18s ease,
    transform 0.16s ease;
}
.fav-btn:hover {
  background: rgba(255, 255, 255, 0.16);
  border-color: #fff;
}
.fav-btn:active {
  transform: scale(0.94);
}
.fav-btn.on {
  background: var(--im-yellow);
  border-color: var(--im-yellow);
  color: #14110a;
}
.fav-btn.on:hover {
  background: #ffd84a;
  border-color: #ffd84a;
}
.overview-block {
  margin-top: 16px;
  max-width: 820px;
}
.overview {
  margin: 0;
  color: rgba(255, 255, 255, 0.72);
  font-size: 14.5px;
  line-height: 1.62;
  white-space: pre-line;
}
.overview.clamped {
  display: -webkit-box;
  -webkit-line-clamp: 3;
  -webkit-box-orient: vertical;
  overflow: hidden;
}
.read-more {
  margin-top: 6px;
  padding: 0;
  border: none;
  background: none;
  color: var(--im-yellow);
  font-size: 13.5px;
  font-weight: 700;
}
.read-more:hover {
  color: #ffd84a;
}

/* ---------- actions ---------- */
.actions {
  display: flex;
  align-items: center;
  flex-wrap: wrap;
  gap: 12px 18px;
  margin-top: 22px;
  max-width: 900px;
}
.primary-wrap {
  display: flex;
  align-items: center;
  flex-wrap: wrap;
  gap: 8px 12px;
  min-width: 0;
}
.hero-play {
  position: relative;
  overflow: hidden;
  height: 50px;
  padding: 0 30px;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  border: none;
  border-radius: 999px;
  background: var(--im-yellow);
  color: #0e0f0c;
  font-size: 13px;
  font-weight: 800;
  letter-spacing: 0.075em;
  text-transform: uppercase;
  line-height: 1;
  transition:
    background-color 0.18s ease,
    border-color 0.18s ease,
    color 0.18s ease;
}
.hero-play-label {
  position: relative;
  z-index: 1;
}
.hero-play-fill {
  position: absolute;
  left: 0;
  top: 0;
  bottom: 0;
  width: var(--im-progress, 0%);
  z-index: 0;
  background: var(--im-yellow);
  transition: width 0.35s var(--ease-out);
}
/* «Продолжить»: непрозрачный двухцветный фон-прогресс, как на главной. */
.hero-play.has-progress {
  background: #a87d0d;
  color: #151105;
}
.hero-play:hover {
  background: #ffd84a;
}
.hero-play.has-progress:hover {
  background: #b98d12;
}
.hero-play.has-progress:hover .hero-play-fill {
  background: #ffd84a;
}
.hero-play:disabled {
  opacity: 0.55;
  cursor: default;
}
.action-hint {
  max-width: 280px;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  font-size: 12.5px;
  font-weight: 550;
  color: rgba(255, 255, 255, 0.56);
}
.secondary-actions {
  display: flex;
  align-items: center;
  flex-wrap: wrap;
  gap: 8px;
}
.action-btn {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  gap: 7px;
  height: 42px;
  padding: 0 15px;
  border-radius: 12px;
  border: 1px solid rgba(255, 255, 255, 0.1);
  background: rgba(255, 255, 255, 0.055);
  color: rgba(255, 255, 255, 0.88);
  font-size: 12.5px;
  font-weight: 650;
  white-space: nowrap;
  transition:
    background-color 0.16s ease,
    border-color 0.16s ease,
    color 0.16s ease;
}
.action-btn:hover:not(:disabled) {
  background: rgba(255, 255, 255, 0.11);
  border-color: rgba(255, 255, 255, 0.24);
  color: #fff;
}
.action-btn:active:not(:disabled) {
  background: rgba(255, 255, 255, 0.15);
}
.action-btn.active {
  background: rgba(245, 197, 24, 0.14);
  border-color: var(--im-yellow);
  color: #ffd84a;
}
.action-btn:disabled {
  opacity: 0.45;
  cursor: default;
}

/* ---------- content body ---------- */
.item-body {
  position: relative;
  background: var(--bg);
}
.body-inner {
  max-width: 1320px;
  margin: 0 auto;
  padding: 12px var(--im-pad) 140px;
}
.block {
  margin-bottom: clamp(28px, 3.6vh, 42px);
}
.section-head {
  display: flex;
  align-items: baseline;
  justify-content: space-between;
  gap: 14px;
  margin-bottom: 14px;
}
.section-head h2 {
  margin: 0;
  font-size: clamp(20px, 1.9vw, 26px);
  font-weight: 750;
  letter-spacing: -0.025em;
  line-height: 1.1;
  color: #fff;
}
.section-aside {
  max-width: 55%;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  text-align: right;
  font-size: 12.5px;
  font-weight: 550;
  color: var(--muted);
}

/* ---------- episodes ---------- */
.season-tabs {
  display: flex;
  gap: 8px;
  margin: 0 -2px 12px;
  padding: 2px 2px 8px;
  overflow-x: auto;
  scrollbar-width: none;
}
.season-tab {
  flex: none;
  height: 34px;
  padding: 0 15px;
  border-radius: 999px;
  border: 1px solid rgba(255, 255, 255, 0.1);
  background: rgba(255, 255, 255, 0.05);
  color: rgba(255, 255, 255, 0.72);
  font-size: 12.5px;
  font-weight: 650;
  white-space: nowrap;
  transition:
    background-color 0.16s ease,
    border-color 0.16s ease,
    color 0.16s ease;
}
.season-tab:hover {
  background: rgba(255, 255, 255, 0.1);
  color: #fff;
}
.season-tab.active {
  background: var(--im-yellow);
  border-color: var(--im-yellow);
  color: #14110a;
  font-weight: 750;
}
.episodes-state {
  display: flex;
  align-items: center;
  justify-content: center;
  min-height: 120px;
  color: var(--muted);
  font-size: 13.5px;
}
.episode-list {
  list-style: none;
  margin: 0;
  padding: 0;
  display: flex;
  flex-direction: column;
  gap: 8px;
}
.episode {
  display: flex;
  align-items: center;
  gap: 6px;
  padding: 8px 10px 8px 8px;
  border-radius: 16px;
  border: 1px solid transparent;
  background: rgba(255, 255, 255, 0.025);
  transition:
    background-color 0.16s ease,
    border-color 0.16s ease;
}
.episode:hover {
  background: rgba(255, 255, 255, 0.06);
  border-color: rgba(255, 255, 255, 0.1);
}
.episode.current {
  border-color: rgba(245, 197, 24, 0.45);
  background: rgba(245, 197, 24, 0.06);
}
.episode-main {
  flex: 1;
  min-width: 0;
  display: flex;
  align-items: center;
  gap: 18px;
  padding: 0;
  border: none;
  background: none;
  text-align: left;
  border-radius: 12px;
  color: inherit;
}
.episode-art {
  position: relative;
  width: clamp(150px, 17vw, 224px);
  aspect-ratio: 16 / 9;
  flex: none;
  border-radius: 11px;
  overflow: hidden;
  background: var(--bg-elev-2);
  border: 1px solid rgba(255, 255, 255, 0.09);
  display: grid;
  place-items: center;
  color: var(--muted);
  transition: border-color 0.16s ease;
}
.episode-art img {
  width: 100%;
  height: 100%;
  display: block;
  object-fit: cover;
  transition:
    transform 0.45s var(--ease-out),
    opacity 0.2s ease;
}
.episode:hover .episode-art {
  border-color: rgba(245, 197, 24, 0.6);
}
.episode:hover .episode-art img {
  transform: scale(1.035);
  opacity: 0.9;
}
.episode-play {
  position: absolute;
  inset: 0;
  display: grid;
  place-items: center;
  background: rgba(5, 7, 12, 0.32);
  color: #fff;
  opacity: 0;
  transition: opacity 0.16s ease;
}
.episode-play .icon {
  width: 40px;
  height: 40px;
  padding: 11px;
  border-radius: 50%;
  background: rgba(8, 10, 16, 0.62);
  border: 1px solid rgba(255, 255, 255, 0.32);
}
.episode:hover .episode-play,
.episode-main:focus-visible .episode-play {
  opacity: 1;
}
.episode-progress {
  position: absolute;
  left: 8px;
  right: 8px;
  bottom: 8px;
  height: 3px;
  border-radius: 999px;
  background: rgba(255, 255, 255, 0.28);
  overflow: hidden;
}
.episode-progress i {
  display: block;
  height: 100%;
  border-radius: inherit;
  background: var(--im-yellow);
}
.episode-info {
  flex: 1;
  min-width: 0;
  display: flex;
  flex-direction: column;
  gap: 4px;
  padding: 3px 0;
}
.episode-head {
  display: flex;
  align-items: baseline;
  gap: 10px;
  min-width: 0;
}
.episode-code {
  flex: none;
  font-size: 11.5px;
  font-weight: 750;
  letter-spacing: 0.06em;
  text-transform: uppercase;
  color: var(--im-yellow);
  font-variant-numeric: tabular-nums;
}
.episode-title {
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  font-size: 15.5px;
  font-weight: 650;
  line-height: 1.3;
  color: #fff;
}
.episode-meta {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 6px;
  font-size: 12.5px;
  color: var(--muted);
}
.meta-dot {
  color: rgba(255, 255, 255, 0.28);
}
.ep-watched {
  color: var(--im-yellow);
  font-weight: 600;
}
.episode.watched .ep-watched {
  color: var(--success);
}
.episode-overview {
  margin-top: 2px;
  display: -webkit-box;
  -webkit-line-clamp: 2;
  -webkit-box-orient: vertical;
  overflow: hidden;
  white-space: pre-line;
  font-size: 13px;
  line-height: 1.48;
  color: rgba(255, 255, 255, 0.56);
}
.episode-queue {
  flex: none;
  width: 38px;
  height: 38px;
  display: grid;
  place-items: center;
  padding: 0;
  border: 1px solid transparent;
  border-radius: 10px;
  background: transparent;
  color: var(--muted);
  opacity: 0.55;
  transition:
    opacity 0.16s ease,
    background-color 0.16s ease,
    color 0.16s ease,
    border-color 0.16s ease;
}
.episode:hover .episode-queue,
.episode-queue:focus-visible {
  opacity: 1;
}
.episode-queue:hover {
  background: rgba(255, 255, 255, 0.1);
  border-color: rgba(255, 255, 255, 0.16);
  color: #fff;
}

/* ---------- album tracks ---------- */
.track-list {
  list-style: none;
  margin: 0;
  padding: 0;
  display: flex;
  flex-direction: column;
  gap: 4px;
}
.track {
  display: flex;
  align-items: center;
  gap: 4px;
  padding: 0 8px 0 4px;
  border-radius: 12px;
  border: 1px solid transparent;
  transition:
    background-color 0.15s ease,
    border-color 0.15s ease;
}
.track:hover {
  background: rgba(255, 255, 255, 0.055);
  border-color: rgba(255, 255, 255, 0.09);
}
.track-main {
  flex: 1;
  min-width: 0;
  display: flex;
  align-items: center;
  gap: 14px;
  padding: 10px 10px 10px 12px;
  border: none;
  background: none;
  text-align: left;
  border-radius: 12px;
  color: inherit;
}
.track-num {
  width: 26px;
  text-align: center;
  color: var(--muted);
  font-size: 13px;
  flex: none;
  font-variant-numeric: tabular-nums;
}
.track-info {
  flex: 1;
  min-width: 0;
  display: flex;
  flex-direction: column;
  gap: 1px;
}
.track-title {
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  font-size: 14.5px;
  font-weight: 600;
  color: var(--text);
}
.track.playing .track-title {
  color: #ffd84a;
}
.track-sub {
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  font-size: 12.5px;
  color: var(--muted);
}
.track-dur {
  flex: none;
  font-size: 12.5px;
  color: var(--muted);
  font-variant-numeric: tabular-nums;
}

/* ---------- cast ---------- */
.cast-row {
  list-style: none;
  margin: 0;
  padding: 2px 0 10px;
  display: flex;
  gap: clamp(18px, 2.2vw, 28px);
  overflow-x: auto;
  scrollbar-width: none;
}
.cast-member {
  flex: none;
  width: 82px;
  display: flex;
  flex-direction: column;
  align-items: center;
  gap: 8px;
  text-align: center;
}
.cast-avatar {
  width: 72px;
  height: 72px;
  display: grid;
  place-items: center;
  overflow: hidden;
  border-radius: 50%;
  background: #141824;
  border: 1px solid rgba(255, 255, 255, 0.14);
  box-shadow: 0 0 0 3px rgba(255, 255, 255, 0.03);
}
.cast-avatar img {
  width: 100%;
  height: 100%;
  display: block;
  object-fit: cover;
}
.cast-fallback {
  font-size: 19px;
  font-weight: 750;
  letter-spacing: 0.02em;
  color: rgba(255, 255, 255, 0.7);
}
.cast-name {
  display: -webkit-box;
  -webkit-line-clamp: 2;
  -webkit-box-orient: vertical;
  overflow: hidden;
  font-size: 12.5px;
  font-weight: 600;
  line-height: 1.3;
  color: rgba(255, 255, 255, 0.88);
}

/* ---------- more like this ---------- */
.more-row {
  display: flex;
  gap: clamp(12px, 1.4vw, 18px);
  margin: 0 -2px;
  padding: 2px 2px 10px;
  overflow-x: auto;
  scrollbar-width: none;
}
.more-card {
  flex: none;
  width: clamp(132px, 13vw, 168px);
  display: flex;
  flex-direction: column;
  gap: 8px;
  padding: 0;
  border: none;
  border-radius: 12px;
  background: none;
  color: #fff;
  text-align: left;
  transition: transform 0.22s var(--ease-out);
}
.more-card:hover {
  transform: translateY(-3px);
}
.more-art {
  position: relative;
  width: 100%;
  aspect-ratio: 2 / 3;
  display: grid;
  place-items: center;
  overflow: hidden;
  border-radius: 11px;
  background: var(--bg-elev-2);
  border: 1px solid rgba(255, 255, 255, 0.1);
  color: var(--muted);
  transition: border-color 0.16s ease;
}
.more-card:hover .more-art {
  border-color: var(--im-yellow);
}
.more-art img {
  width: 100%;
  height: 100%;
  display: block;
  object-fit: cover;
  transition:
    transform 0.45s var(--ease-out),
    opacity 0.2s ease;
}
.more-card:hover .more-art img {
  transform: scale(1.04);
  opacity: 0.88;
}
.more-rating {
  position: absolute;
  top: 8px;
  right: 8px;
  display: inline-flex;
  align-items: center;
  gap: 4px;
  height: 22px;
  padding: 0 7px;
  border-radius: 6px;
  background: rgba(6, 8, 13, 0.82);
  color: #fff;
  font-size: 11.5px;
  font-weight: 750;
  font-variant-numeric: tabular-nums;
}
.more-rating span {
  color: var(--im-yellow);
}
.more-play {
  position: absolute;
  left: 50%;
  top: 50%;
  width: 42px;
  height: 42px;
  margin: -21px 0 0 -21px;
  display: grid;
  place-items: center;
  border-radius: 50%;
  background: rgba(8, 10, 16, 0.68);
  border: 1px solid rgba(255, 255, 255, 0.32);
  color: #fff;
  opacity: 0;
  transform: scale(0.8);
  transition:
    opacity 0.18s ease,
    transform 0.22s var(--ease-out);
}
.more-card:hover .more-play,
.more-card:focus-visible .more-play {
  opacity: 1;
  transform: scale(1);
}
.more-progress {
  position: absolute;
  left: 8px;
  right: 8px;
  bottom: 8px;
  height: 3px;
  border-radius: 999px;
  background: rgba(255, 255, 255, 0.28);
  overflow: hidden;
}
.more-progress i {
  display: block;
  height: 100%;
  border-radius: inherit;
  background: var(--im-yellow);
}
.more-title {
  display: -webkit-box;
  -webkit-line-clamp: 2;
  -webkit-box-orient: vertical;
  overflow: hidden;
  font-size: 13.5px;
  font-weight: 650;
  line-height: 1.3;
  color: rgba(255, 255, 255, 0.94);
  transition: color 0.16s ease;
}
.more-card:hover .more-title {
  color: var(--im-yellow);
}
.more-meta {
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  font-size: 12px;
  color: var(--muted);
}

/* ---------- states ---------- */
.row-actions {
  display: flex;
  gap: 8px;
  margin-top: 8px;
}
.skeleton-hero {
  position: relative;
  min-height: clamp(480px, 68vh, 660px);
  display: flex;
  align-items: flex-end;
  padding: 110px var(--im-pad) 38px;
  background: #0b0e16;
}
.skeleton-back {
  position: absolute;
  top: 18px;
  left: var(--im-pad);
  width: 44px;
  height: 44px;
  border-radius: 50%;
}
.skeleton-copy {
  width: 100%;
  max-width: 820px;
  margin: 0 auto;
  display: flex;
  flex-direction: column;
  gap: 14px;
}
.skeleton-line {
  width: 100%;
  height: 14px;
  border-radius: 7px;
}
.skeleton-line.w25 {
  width: 25%;
  height: 11px;
}
.skeleton-line.w40 {
  width: 40%;
}
.skeleton-line.w70 {
  width: 70%;
}
.skeleton-line.w85 {
  width: 85%;
}
.skeleton-line.title {
  width: 62%;
  height: clamp(38px, 4.2vw, 58px);
  border-radius: 14px;
}
.skeleton-chips {
  display: flex;
  gap: 10px;
}
.skeleton-chip {
  width: 72px;
  height: 25px;
  border-radius: 6px;
}
.skeleton-actions {
  display: flex;
  gap: 10px;
  margin-top: 6px;
}
.skeleton-play {
  width: 150px;
  height: 50px;
  border-radius: 999px;
}
.skeleton-btn {
  width: 120px;
  height: 42px;
  border-radius: 12px;
}
.skeleton-body {
  max-width: 1320px;
  margin: 0 auto;
  padding: 30px var(--im-pad) 60px;
  display: flex;
  flex-direction: column;
  gap: 12px;
}
.skeleton-row {
  display: flex;
  align-items: center;
  gap: 16px;
  height: 92px;
}
.skeleton-row .s-thumb {
  width: 156px;
  height: 88px;
  flex: none;
  border-radius: 10px;
}
.skeleton-row .s-lines {
  flex: 1;
  display: flex;
  flex-direction: column;
  gap: 8px;
}
.skeleton-row .s-lines span:first-child {
  display: block;
  width: 34%;
  height: 14px;
  border-radius: 6px;
}
.skeleton-row .s-lines span:last-child {
  display: block;
  width: 62%;
  height: 12px;
  border-radius: 6px;
}
.shimmer {
  background: rgba(255, 255, 255, 0.07);
  animation: im-shimmer 1.5s ease-in-out infinite;
}
@keyframes im-shimmer {
  0%,
  100% {
    opacity: 0.55;
  }
  50% {
    opacity: 1;
  }
}

/* ---------- focus ---------- */
.glass-btn:focus-visible,
.hero-play:focus-visible,
.fav-btn:focus-visible,
.action-btn:focus-visible,
.season-tab:focus-visible,
.episode-main:focus-visible,
.episode-queue:focus-visible,
.track-main:focus-visible,
.more-card:focus-visible,
.read-more:focus-visible {
  outline: 3px solid var(--im-yellow);
  outline-offset: 3px;
}

/* ---------- mobile app (edge-to-edge, behind the status bar) ---------- */
html.platform-mobile .hero {
  min-height: clamp(520px, 78vh, 720px);
  min-height: clamp(520px, 78svh, 720px);
}
html.platform-mobile .hero-top {
  padding-top: calc(14px + env(safe-area-inset-top, 0px));
}
html.platform-mobile .hero-inner {
  padding-top: calc(104px + env(safe-area-inset-top, 0px));
}
html.platform-mobile .body-inner {
  padding-bottom: calc(140px + env(safe-area-inset-bottom, 0px));
}

/* ---------- responsive ---------- */
@media (max-width: 900px) {
  .hero {
    min-height: clamp(450px, 64vh, 600px);
  }
  .hero-title {
    font-size: clamp(32px, 5.6vw, 50px);
  }
  .hero-title.long {
    font-size: clamp(26px, 4.6vw, 40px);
  }
  .episode-art {
    width: clamp(132px, 18vw, 180px);
  }
  .episode-overview {
    -webkit-line-clamp: 1;
  }
}
@media (max-width: 640px) {
  .item-page {
    --im-pad: 16px;
  }
  .hero {
    min-height: clamp(430px, 68vh, 560px);
  }
  .hero-inner {
    padding-top: 120px;
  }
  .hero-top {
    padding-top: 14px;
  }
  .hero-title {
    font-size: clamp(28px, 8vw, 38px);
  }
  .hero-title.long {
    font-size: clamp(22px, 6.4vw, 32px);
  }
  .meta-row {
    align-items: flex-start;
    gap: 10px;
  }
  .fav-btn {
    width: 42px;
    height: 42px;
  }
  .overview {
    font-size: 14px;
  }
  .hero-play {
    height: 46px;
    padding: 0 24px;
  }
  .action-hint {
    max-width: 100%;
  }
  .body-inner {
    padding-bottom: 120px;
  }
  .episode {
    padding: 6px;
    border-radius: 14px;
  }
  .episode-main {
    align-items: flex-start;
    gap: 12px;
  }
  .episode-art {
    width: 124px;
    border-radius: 9px;
  }
  .episode-head {
    flex-direction: column;
    align-items: flex-start;
    gap: 2px;
  }
  .episode-title {
    display: -webkit-box;
    -webkit-line-clamp: 2;
    -webkit-box-orient: vertical;
    white-space: normal;
    font-size: 14px;
  }
  .episode-overview {
    display: none;
  }
  .episode-queue {
    width: 32px;
    height: 32px;
    opacity: 0.75;
  }
  .cast-member {
    width: 72px;
  }
  .cast-avatar {
    width: 64px;
    height: 64px;
  }
  .more-card {
    width: 132px;
  }
  .section-aside {
    max-width: 50%;
    font-size: 11.5px;
  }
}

@media (prefers-reduced-motion: reduce) {
  .hero-copy,
  .shimmer {
    animation: none;
  }
}

/* ---------- Android TV: hero + tabbed dock, one 16:9 canvas ---------- */
.tv-dock-tabs,
.tv-hero-meta,
.tv-hero-fav {
  display: none;
}
:global(html.platform-bigpicture .item-page) {
  height: 100%;
  overflow: hidden;
  display: flex;
  flex-direction: column;
  background: #07090f;
}
:global(html.platform-bigpicture .item-page .hero) {
  /* Hero grows into whatever the detail dock below leaves free: no dead void
     under short rails, and the artwork keeps filling the screen. */
  flex: 1 1 auto;
  height: auto;
  min-height: 200px;
  padding-bottom: 0;
  background: #07090f;
}
:global(html.platform-bigpicture .item-page .hero-art) {
  height: 100%;
}
:global(html.platform-bigpicture .item-page .hero-scrim) {
  background:
    linear-gradient(
      180deg,
      rgba(5, 7, 12, 0.36) 0%,
      rgba(5, 7, 12, 0) 26%,
      rgba(7, 9, 15, 0.72) 74%,
      #07090f 100%
    ),
    linear-gradient(
      90deg,
      rgba(5, 7, 12, 0.62) 0%,
      rgba(5, 7, 12, 0.2) 48%,
      rgba(5, 7, 12, 0) 78%
    );
}
:global(html.platform-bigpicture .item-page .hero-top) {
  padding: 10px 28px 0;
  align-items: center;
}
:global(html.platform-bigpicture .item-page .tv-hero-fav) {
  display: grid;
  width: 42px;
  height: 42px;
  background: rgba(8, 10, 16, 0.45);
  border-color: rgba(255, 255, 255, 0.22);
  color: #fff;
}
:global(html.platform-bigpicture .item-page .tv-hero-fav.on) {
  background: var(--im-yellow);
  border-color: var(--im-yellow);
  color: #14110a;
}
:global(html.platform-bigpicture .item-page .glass-btn) {
  width: 42px;
  height: 42px;
  background: rgba(8, 10, 16, 0.45);
}
:global(html.platform-bigpicture .item-page .hero-inner) {
  padding: 38px 28px 22px;
}
:global(html.platform-bigpicture .item-page .hero-copy) {
  max-width: 800px;
}
:global(html.platform-bigpicture .item-page .eyebrow) {
  margin-bottom: 3px;
  font-size: 11px;
}
:global(html.platform-bigpicture .item-page .eyebrow-type) {
  font-size: 10.5px;
  letter-spacing: 0.12em;
}
:global(html.platform-bigpicture .item-page .eyebrow-dot),
:global(html.platform-bigpicture .item-page .eyebrow-original) {
  display: none;
}
:global(html.platform-bigpicture .item-page .hero-title) {
  font-size: 34px;
  line-height: 1;
}
:global(html.platform-bigpicture .item-page .hero-title.long) {
  font-size: 29px;
}
:global(html.platform-bigpicture .item-page .hero-title .year) {
  display: none;
}
:global(html.platform-bigpicture .item-page .genres),
:global(html.platform-bigpicture .item-page .meta-chips),
:global(html.platform-bigpicture .item-page .meta-row .fav-btn) {
  display: none;
}
:global(html.platform-bigpicture .item-page .meta-row) {
  display: none;
}
:global(html.platform-bigpicture .item-page .tv-hero-meta) {
  display: flex;
  align-items: center;
  flex-wrap: wrap;
  gap: 4px 8px;
  margin: 7px 0 0;
  font-size: 14px;
  font-weight: 500;
  color: rgba(255, 255, 255, 0.86);
  line-height: 1.3;
}
:global(html.platform-bigpicture .item-page .tv-imdb) {
  color: #3ddc97;
  font-weight: 700;
}
:global(html.platform-bigpicture .item-page .tv-dot) {
  color: rgba(255, 255, 255, 0.38);
}
:global(html.platform-bigpicture .item-page .tv-genres) {
  color: rgba(255, 255, 255, 0.72);
}
:global(html.platform-bigpicture .item-page .overview-block) {
  margin-top: 7px;
  max-width: 760px;
}
:global(html.platform-bigpicture .item-page .overview) {
  font-size: 13.5px;
  line-height: 1.45;
  color: rgba(255, 255, 255, 0.7);
}
:global(html.platform-bigpicture .item-page .overview.clamped) {
  -webkit-line-clamp: 2;
}
:global(html.platform-bigpicture .item-page .read-more) {
  display: none;
}
:global(html.platform-bigpicture .item-page .actions) {
  margin-top: 8px;
  gap: 8px;
}
:global(html.platform-bigpicture .item-page .hero-play) {
  height: var(--bp-ctl-h, 44px);
  padding: 0 22px;
  border-radius: var(--bp-r-sm, 12px);
  font-size: 13.5px;
}
:global(html.platform-bigpicture .item-page .action-hint),
:global(html.platform-bigpicture .item-page .action-shuffle) {
  display: none;
}
:global(html.platform-bigpicture .item-page .action-btn) {
  height: var(--bp-ctl-h, 44px);
  padding: 0 14px;
  border-radius: var(--bp-r-sm, 12px);
  font-size: 13px;
  background: transparent;
  border-color: rgba(255, 255, 255, 0.14);
  color: rgba(255, 255, 255, 0.86);
}
:global(html.platform-bigpicture .item-page .item-body) {
  flex: 0 0 auto;
  min-height: 0;
  background: #07090f;
}
:global(html.platform-bigpicture .item-page .body-inner) {
  max-width: none;
  height: auto;
  margin: 0;
  padding: 0 28px 14px;
  display: flex;
  flex-direction: column;
  overflow: visible;
}
:global(html.platform-bigpicture .item-page .tv-dock-tabs) {
  display: flex;
  align-items: center;
  gap: 12px;
  flex: none;
  height: 38px;
  margin-bottom: 8px;
  border-bottom: 1px solid rgba(255, 255, 255, 0.08);
}
:global(html.platform-bigpicture .item-page .tv-dock-tab) {
  height: 38px;
  padding: 0 8px 2px;
  border: none;
  border-bottom: 2px solid transparent;
  border-radius: 0 0 0 0;
  background: transparent;
  color: rgba(255, 255, 255, 0.58);
  font-size: 13px;
  font-weight: 650;
  letter-spacing: 0.06em;
  text-transform: uppercase;
  white-space: nowrap;
}
:global(html.platform-bigpicture .item-page .tv-dock-tab.active) {
  color: #fff;
  border-bottom-color: var(--accent);
}
:global(html.platform-bigpicture .item-page .block) {
  display: none;
  flex: 1 1 auto;
  min-height: 0;
  margin: 0;
  overflow: hidden;
}
:global(html.platform-bigpicture .item-page .block.tv-pane-active) {
  display: flex;
  flex-direction: column;
}
:global(html.platform-bigpicture .item-page .section-head) {
  display: none;
}
:global(html.platform-bigpicture .item-page .season-tabs) {
  flex: none;
  gap: 6px;
  margin: 0 0 6px;
  padding: 0 0 4px;
  overflow-x: auto;
}
:global(html.platform-bigpicture .item-page .season-tab) {
  height: 30px;
  padding: 0 12px;
  font-size: 12px;
  background: transparent;
  border-color: rgba(255, 255, 255, 0.14);
}
:global(html.platform-bigpicture .item-page .season-tab.active) {
  background: var(--im-yellow);
  color: #14110a;
}
:global(html.platform-bigpicture .item-page .episodes-block) {
  position: relative;
}
:global(html.platform-bigpicture .item-page .episode-list) {
  flex: 1 1 auto;
  min-height: 0;
  display: flex;
  flex-direction: row;
  align-items: flex-start;
  gap: 12px;
  overflow-x: auto;
  overflow-y: hidden;
  padding: 2px 4px 4px;
  margin: 0 -4px;
  scrollbar-width: none;
  transition: opacity 0.18s ease;
}
:global(html.platform-bigpicture .item-page .episode-list.is-loading) {
  opacity: 0.45;
  pointer-events: none;
}
:global(html.platform-bigpicture .item-page .episodes-loading) {
  position: absolute;
  inset: 0;
  z-index: 4;
  display: grid;
  place-items: center;
  pointer-events: none;
}
:global(html.platform-bigpicture .item-page .episode-list::-webkit-scrollbar),
:global(html.platform-bigpicture .item-page .track-list::-webkit-scrollbar),
:global(html.platform-bigpicture .item-page .cast-row::-webkit-scrollbar),
:global(html.platform-bigpicture .item-page .more-row::-webkit-scrollbar) {
  display: none;
}
:global(html.platform-bigpicture .item-page .episode) {
  position: relative;
  flex: 0 0 clamp(200px, calc(var(--bp-vw, 100vw) * 0.165), 380px);
  display: flex;
  flex-direction: column;
  align-items: stretch;
  gap: 0;
  padding: 0;
  border: none;
  border-radius: 0;
  background: transparent;
}
:global(html.platform-bigpicture .item-page .episode:hover),
:global(html.platform-bigpicture .item-page .episode.current) {
  border: none;
  background: transparent;
}
:global(html.platform-bigpicture .item-page .episode-main) {
  flex: none;
  display: flex;
  flex-direction: column;
  align-items: stretch;
  gap: 5px;
  /* Padding leaves room for the yellow focus plate around art + caption. */
  padding: 6px;
  border-radius: 14px;
  background: transparent;
}
:global(html.platform-bigpicture .item-page .episode-art) {
  width: 100%;
  height: auto;
  aspect-ratio: 16 / 9;
  border-radius: 10px;
}
:global(html.platform-bigpicture .item-page .episode-info) {
  padding: 2px 4px 0;
  gap: 2px;
}
:global(html.platform-bigpicture .item-page .episode-head) {
  flex-wrap: nowrap;
  gap: 6px;
}
:global(html.platform-bigpicture .item-page .episode-code) {
  font-size: 10.5px;
}
:global(html.platform-bigpicture .item-page .episode-title) {
  font-size: 13px;
  white-space: nowrap;
}
:global(html.platform-bigpicture .item-page .episode-meta) {
  font-size: 11.5px;
}
:global(html.platform-bigpicture .item-page .episode-overview) {
  display: none;
}
:global(html.platform-bigpicture .item-page .episodes-block .episode-queue) {
  position: absolute;
  top: 6px;
  right: 6px;
  width: 30px;
  height: 30px;
  opacity: 0;
  border-color: rgba(255, 255, 255, 0.2);
  background: rgba(8, 10, 16, 0.68);
  color: #fff;
}
:global(html.platform-bigpicture .item-page .episode:hover .episode-queue),
:global(html.platform-bigpicture .item-page .episode:focus-within .episode-queue) {
  opacity: 1;
}
:global(html.platform-bigpicture .item-page .episode-main:focus-visible .episode-art),
:global(html.platform-bigpicture .item-page .episode-main[data-spatial-focus] .episode-art) {
  border-color: rgba(21, 17, 5, 0.28) !important;
}
/* album tracks: fixed-height two-column list with hidden inner scroll */
:global(html.platform-bigpicture .item-page .track-list) {
  flex: 0 1 auto;
  min-height: 0;
  max-height: clamp(180px, calc(var(--bp-vh, 100vh) - 470px), 540px);
  display: grid;
  grid-template-columns: repeat(2, minmax(0, 1fr));
  align-content: start;
  gap: 2px 18px;
  overflow-y: auto;
  overflow-x: hidden;
  padding: 0 4px 4px 0;
  scrollbar-width: none;
}
:global(html.platform-bigpicture .item-page .track) {
  padding: 0 4px 0 0;
  border-radius: 8px;
  border: none;
  background: transparent;
}
:global(html.platform-bigpicture .item-page .track:hover) {
  background: rgba(255, 255, 255, 0.06);
  border: none;
}
:global(html.platform-bigpicture .item-page .track-main) {
  gap: 10px;
  padding: 6px 8px;
}
:global(html.platform-bigpicture .item-page .track-title) {
  font-size: 13.5px;
}
:global(html.platform-bigpicture .item-page .track-sub),
:global(html.platform-bigpicture .item-page .track-dur) {
  font-size: 11.5px;
}
:global(html.platform-bigpicture .item-page .tracks-block .episode-queue) {
  position: static;
  width: 30px;
  height: 30px;
  opacity: 0.55;
  background: transparent;
  border-color: transparent;
}
:global(html.platform-bigpicture .item-page .cast-row) {
  flex: 1 1 auto;
  min-height: 0;
  align-items: flex-start;
  gap: 18px;
  padding: 4px 4px 6px;
  overflow-x: auto;
  overflow-y: hidden;
  scrollbar-width: none;
}
:global(html.platform-bigpicture .item-page .cast-member) {
  width: 84px;
  gap: 6px;
  padding: 6px;
}
:global(html.platform-bigpicture .item-page .cast-avatar) {
  width: 68px;
  height: 68px;
}
:global(html.platform-bigpicture .item-page .cast-name) {
  font-size: 12px;
}
:global(html.platform-bigpicture .item-page .more-row) {
  flex: 1 1 auto;
  min-height: 0;
  align-items: flex-start;
  gap: 12px;
  margin: 0 -4px;
  padding: 2px 4px 4px;
  overflow-x: auto;
  overflow-y: hidden;
  scrollbar-width: none;
}
:global(html.platform-bigpicture .item-page .more-card) {
  flex: 0 0 clamp(190px, calc(var(--bp-vw, 100vw) * 0.145), 320px);
  width: auto;
  gap: 5px;
  padding: 6px;
}
:global(html.platform-bigpicture .item-page .more-art) {
  width: 100%;
  height: auto;
  aspect-ratio: 16 / 9;
  border-radius: 10px;
}
:global(html.platform-bigpicture .item-page .more-title) {
  font-size: 12.5px;
  -webkit-line-clamp: 1;
}
:global(html.platform-bigpicture .item-page .more-meta) {
  font-size: 11px;
}
/* Compact logical canvases: the hero is short, so tighten copy + buttons to
   keep the eyebrow/title clear of the back/favorite row. */
:global(html.bp-compact.platform-bigpicture .item-page .hero-top) {
  padding: 4px 28px 0;
}
:global(html.bp-compact.platform-bigpicture .item-page .hero-top .glass-btn),
:global(html.bp-compact.platform-bigpicture .item-page .tv-hero-fav) {
  width: 30px;
  height: 30px;
}
:global(html.bp-compact.platform-bigpicture .item-page .hero-inner) {
  padding-bottom: 6px;
}
:global(html.bp-compact.platform-bigpicture .item-page .eyebrow) {
  margin-bottom: 1px;
  font-size: 10px;
}
:global(html.bp-compact.platform-bigpicture .item-page .hero-title) {
  font-size: 28px;
}
:global(html.bp-compact.platform-bigpicture .item-page .hero-title.long) {
  font-size: 24px;
}
:global(html.bp-compact.platform-bigpicture .item-page .tv-hero-meta) {
  margin-top: 4px;
  font-size: 12.5px;
}
:global(html.bp-compact.platform-bigpicture .item-page .overview-block) {
  margin-top: 4px;
}
:global(html.bp-compact.platform-bigpicture .item-page .overview) {
  font-size: 12px;
  line-height: 1.4;
}
:global(html.bp-compact.platform-bigpicture .item-page .actions) {
  margin-top: 6px;
  gap: 6px;
}
:global(html.bp-compact.platform-bigpicture .item-page .hero-play) {
  height: 34px;
  padding: 0 18px;
  font-size: 11.5px;
}
:global(html.bp-compact.platform-bigpicture .item-page .action-btn) {
  height: 32px;
  padding: 0 10px;
  font-size: 11px;
}
/* Compact canvas + Now Playing bar: give the space back to the episode rail
   by shrinking the hero copy (the player bar carries the title already). */
:global(html.bp-compact.platform-bigpicture .content.has-player .item-page .hero) {
  min-height: 104px;
}
:global(html.bp-compact.platform-bigpicture .content.has-player .item-page .overview-block) {
  display: none;
}
:global(html.platform-bigpicture .item-page.tv-no-dock .hero) {
  flex: 1 1 auto;
  height: auto;
}
:global(html.platform-bigpicture .item-page.tv-no-dock .hero-inner) {
  padding-bottom: 26px;
}
:global(html.platform-bigpicture .item-page.tv-no-dock .item-body) {
  display: none;
}
:global(html.platform-bigpicture .item-page .skeleton-hero) {
  flex: 0 0 282px;
  min-height: 0;
}
</style>
