<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, onMounted, ref, watch } from 'vue';
import { RouterLink, useRouter } from 'vue-router';
import Icon from '@/components/Icon.vue';
import { api } from '@/lib/api';
import { bp, isBigPicture } from '@/lib/bigpicture';
import { formatTicks, heroArtwork, landscapeUrl, posterUrl, userImageUrl } from '@/lib/format';
import { homeCache } from '@/lib/pageCache';
import { createPosterQuality } from '@/lib/posterQuality';
import { requestInitialFocus } from '@/lib/tvNav';
import type { BaseItem, HomeData } from '@/lib/types';
import { usePlayerStore } from '@/stores/player';
import { useSessionStore } from '@/stores/session';
import { useUiStore } from '@/stores/ui';

interface MetaPart {
  text: string;
  match?: boolean;
}

const session = useSessionStore();
const player = usePlayerStore();
const ui = useUiStore();
const router = useRouter();

// Paint from the last session immediately; the refresh below updates silently.
const data = ref<HomeData | null>(homeCache.data);
const loading = ref(false);
const error = ref<string | null>(null);
const heroIndex = ref(0);
const autoPaused = ref(false);
const menuOpen = ref(false);
const favBusy = ref(false);
const favOverrides = ref<Record<string, boolean>>({});
const avatarFailed = ref(false);
const stripRef = ref<HTMLElement | null>(null);
const accountRef = ref<HTMLElement | null>(null);
const avatarRef = ref<HTMLButtonElement | null>(null);

let autoTimer: number | null = null;

function isPlayable(item: BaseItem): boolean {
  return ['Movie', 'Episode', 'Video', 'MusicVideo'].includes(item.Type ?? '');
}

function posterArt(item: BaseItem): string {
  // A resumed episode stands for its series in the catalog: posterUrl prefers
  // the series poster over the episode's landscape still.
  return posterUrl(item, 520) || landscapeUrl(item, 480);
}

function itemTitle(item: BaseItem): string {
  if (item.Type === 'Episode' && item.SeriesName) return item.SeriesName;
  return item.Name ?? 'Без названия';
}

function pickLastUnfinished(resume: BaseItem[]): BaseItem | null {
  let best: BaseItem | null = null;
  let bestDate = '';
  for (const item of resume) {
    if (!['Movie', 'Series', 'Episode'].includes(item.Type ?? '')) continue;
    const date = item.UserData?.LastPlayedDate ?? '';
    if (!best || date > bestDate) {
      best = item;
      bestDate = date;
    }
  }
  return best;
}

function progressPct(item: BaseItem): number {
  const ud = item.UserData;
  if (!ud) return 0;
  if (ud.PlayedPercentage != null) {
    return Math.min(100, Math.max(0, ud.PlayedPercentage));
  }
  const runtime = item.RunTimeTicks ?? 0;
  const pos = ud.PlaybackPositionTicks ?? 0;
  if (runtime > 0 && pos > 0) return Math.min(100, (pos / runtime) * 100);
  return 0;
}

function resumePosition(item: BaseItem): number | null {
  const pos = item.UserData?.PlaybackPositionTicks ?? 0;
  if (pos <= 0) return null;
  const pct = item.UserData?.PlayedPercentage;
  if (pct != null && pct >= 98) return null;
  return pos;
}

function formatRuntime(ticks: number | null | undefined): string {
  if (!ticks || ticks <= 0) return '';
  const totalMinutes = Math.round(ticks / 600_000_000);
  const hours = Math.floor(totalMinutes / 60);
  const minutes = totalMinutes % 60;
  if (hours <= 0) return `${minutes} мин`;
  return minutes > 0 ? `${hours} ч ${minutes} мин` : `${hours} ч`;
}

/**
 * Single catalog powering both the full-screen hero and the bottom poster
 * strip. Backend order is preserved: when something is unfinished the first
 * entry is the most recently played unfinished Movie/Series/Episode (pressing
 * Play or clicking the active poster resumes it in one click); the rest are
 * unwatched Movies/Series, freshly added first.
 */
const heroSlides = computed<BaseItem[]>(() => {
  const source = data.value;
  if (!source) return [];
  let pool: BaseItem[] = source.catalog ?? [];

  // Fallback for responses without a catalog field: pin the last unfinished
  // title first, then append unwatched Movies/Series from the other lists.
  if (!pool.length) {
    const seen = new Set<string>();
    const pinned = pickLastUnfinished(source.resume);
    if (pinned) {
      seen.add(pinned.Id);
      pool.push(pinned);
    }
    const inProgress = new Set<string>();
    for (const item of source.resume) {
      inProgress.add(item.Id);
      if (item.Type === 'Episode' && item.SeriesId) inProgress.add(item.SeriesId);
    }
    for (const item of [...source.latest, ...source.nextUp, ...source.resume]) {
      if (item.Type !== 'Movie' && item.Type !== 'Series') continue;
      if (seen.has(item.Id) || inProgress.has(item.Id)) continue;
      if (item.UserData?.Played) continue;
      if (
        (item.UserData?.PlaybackPositionTicks ?? 0) > 0 ||
        (item.UserData?.PlayedPercentage ?? 0) > 0
      ) {
        continue;
      }
      seen.add(item.Id);
      pool.push(item);
    }
  }

  const seen = new Set<string>();
  const items: BaseItem[] = [];
  for (let index = 0; index < pool.length; index += 1) {
    const item = pool[index];
    if (seen.has(item.Id)) continue;
    const isPinnedResume = index === 0 && resumePosition(item) != null;
    const typeOk =
      item.Type === 'Movie' || item.Type === 'Series' || (item.Type === 'Episode' && isPinnedResume);
    if (!typeOk) continue;
    if (!posterArt(item) && !heroArtwork(item, 640, { seriesStandIn: true }).url) continue;
    seen.add(item.Id);
    items.push(item);
    if (items.length >= 14) break;
  }
  return items;
});

const featured = computed<BaseItem | null>(() => heroSlides.value[heroIndex.value] ?? null);

const featuredTitle = computed(() => {
  const item = featured.value;
  if (!item) return '';
  if (item.Type === 'Episode' && item.SeriesName) return item.SeriesName;
  return item.Name ?? 'Без названия';
});

const titleClass = computed(() => ({
  long: featuredTitle.value.length > 20,
}));

/** Request the smallest hero bucket that still covers physical pixels. */
function heroImageMax(): number {
  if (typeof window === 'undefined') return 1920;
  const physical = Math.ceil((window.innerWidth || 1280) * (window.devicePixelRatio || 1));
  for (const bucket of [1280, 1920, 2560, 3840]) {
    if (physical <= bucket) return bucket;
  }
  return 3840;
}

const featuredArt = computed(() =>
  heroArtwork(featured.value, heroImageMax(), { seriesStandIn: true }),
);
const heroBackdrop = computed(() => featuredArt.value.url);
const heroPortrait = computed(() => featuredArt.value.portrait);

// Low-resolution backdrops (e.g. a 1920px original shown on a 3440px screen)
// get a soft cinematic blur instead of being stretched hard and pixelated.
const heroSoft = ref(false);
const heroBlur = ref(0);

function measureHeroSoft(): void {
  const img = document.querySelector<HTMLImageElement>('.hm-slide .hm-backdrop');
  if (!img || !img.naturalWidth || heroPortrait.value) {
    heroSoft.value = false;
    heroBlur.value = 0;
    return;
  }
  // Compare physical pixels: the shell zoom stretches a logical-sized image
  // across zoom× more device pixels, which is where large screens show blur.
  const zoom = parseFloat(getComputedStyle(document.documentElement).getPropertyValue('--bp-zoom')) || 1;
  const dpr = window.devicePixelRatio || 1;
  const shownPhysical = (img.clientWidth || window.innerWidth) * zoom * dpr;
  const ratio = shownPhysical / img.naturalWidth;
  if (ratio > 1.02) {
    heroSoft.value = true;
    heroBlur.value = Math.min(12, Math.max(4, (ratio - 1) * 10 + 4));
  } else {
    heroSoft.value = false;
    heroBlur.value = 0;
  }
}

function onHeroArtLoad(): void {
  measureHeroSoft();
}

watch(heroBackdrop, () => {
  heroSoft.value = false;
});

// Delay extra series-quality lookups until after the first paint/images so
// they do not compete with the hero artwork on startup.
const quality = createPosterQuality({ deferMs: 900, fallbackSd: false });
function qualityLabel(item: BaseItem | null | undefined): string {
  return quality.label(item);
}

const HM_DESC_MAX_LINES = 6;
let stripObserver: ResizeObserver | null = null;

function updateHmDescLines(): void {
  const strip = stripRef.value;
  if (!strip) return;
  const box = strip.querySelector<HTMLElement>('.hm-card.active .hm-info-desc');
  const text = box?.querySelector<HTMLElement>('.hm-info-overview');
  if (!box || !text) {
    strip.style.removeProperty('--hm-desc-lines');
    return;
  }
  const cs = getComputedStyle(text);
  const lh = parseFloat(cs.lineHeight) || (parseFloat(cs.fontSize) || 13) * 1.42;
  const available = box.clientHeight;
  if (available < 4) return;
  const lines = Math.max(1, Math.min(HM_DESC_MAX_LINES, Math.floor((available + 1) / lh)));
  strip.style.setProperty('--hm-desc-lines', String(lines));
}

const episodeLabel = computed(() => {
  const item = featured.value;
  if (!item || item.Type !== 'Episode') return '';
  if (item.ParentIndexNumber != null && item.IndexNumber != null) {
    return `S${item.ParentIndexNumber} E${item.IndexNumber}`;
  }
  return '';
});

const typeLabel = computed(() => {
  switch (featured.value?.Type) {
    case 'Movie':
      return 'Фильм';
    case 'Series':
      return 'Сериал';
    case 'Episode':
      return 'Сериал';
    case 'MusicVideo':
      return 'Клип';
    case 'Video':
      return 'Видео';
    default:
      return '';
  }
});

const rating = computed(() => featured.value?.CommunityRating ?? null);
const runtimeLabel = computed(() =>
  formatRuntime(featured.value?.RunTimeTicks ?? featured.value?.MediaSources?.[0]?.RunTimeTicks),
);

const metaParts = computed<MetaPart[]>(() => {
  const item = featured.value;
  if (!item) return [];
  const parts: MetaPart[] = [];
  if (typeLabel.value) parts.push({ text: typeLabel.value });
  if (rating.value != null) parts.push({ text: `${rating.value.toFixed(1)} IMDb`, match: true });
  if (episodeLabel.value) parts.push({ text: episodeLabel.value });
  if (item.ProductionYear) parts.push({ text: String(item.ProductionYear) });
  if (runtimeLabel.value && item.Type !== 'Series') parts.push({ text: runtimeLabel.value });
  return parts.slice(0, 5);
});

const canPlay = computed(() => Boolean(featured.value && isPlayable(featured.value)));
const primaryLabel = computed(() => {
  const item = featured.value;
  if (!item) return 'Смотреть';
  if (!isPlayable(item)) return 'Открыть';
  return resumePosition(item) ? 'Продолжить' : 'Смотреть';
});

/** Watch progress (percent) shown as the background fill of «Продолжить». */
const playProgress = computed<number | null>(() => {
  const item = featured.value;
  if (!item || !isPlayable(item) || resumePosition(item) == null) return null;
  return Math.max(2, Math.min(100, progressPct(item)));
});

const isFavorite = computed(() => {
  const item = featured.value;
  if (!item) return false;
  const override = favOverrides.value[item.Id];
  return override !== undefined ? override : Boolean(item.UserData?.IsFavorite);
});

const navLibraries = computed<BaseItem[]>(() => {
  const libs = data.value?.libraries ?? [];
  const preferred = libs.filter(
    (lib) =>
      ['movies', 'tvshows', 'music'].includes(lib.CollectionType ?? '') ||
      lib.CollectionType == null,
  );
  return (preferred.length ? preferred : libs).slice(0, 3);
});

const userName = computed(() => session.activeServer?.userName?.trim() || 'Пользователь');
const userInitial = computed(() => userName.value.slice(0, 1).toUpperCase());
const serverName = computed(() => session.activeServer?.name ?? 'Jellyfin');
const avatarUrl = computed(() => {
  const server = session.activeServer;
  if (!server?.userId) return '';
  return userImageUrl(server.userId, { tag: server.userImageTag, max: 160 });
});

watch(avatarUrl, () => {
  avatarFailed.value = false;
});

function stopAutoTimer(): void {
  if (autoTimer != null) {
    window.clearInterval(autoTimer);
    autoTimer = null;
  }
}

function startAutoTimer(): void {
  stopAutoTimer();
  if (window.matchMedia('(prefers-reduced-motion: reduce)').matches) return;
  // Big Picture is focus-driven: the hero never rotates under the user while
  // they browse with a gamepad/remote/keyboard. Phones keep the ambient rotation.
  if (document.documentElement.classList.contains('platform-bigpicture')) return;
  autoTimer = window.setInterval(() => {
    // Never rotate the hero while the cinema player covers the page, the
    // avatar menu is open, the window is unfocused/occluded, or a poster row
    // is hovered: swapping a full-size backdrop during playback would fetch
    // large images and repaint behind the native video layer for nothing.
    if (autoPaused.value || menuOpen.value || player.cinemaOpen) return;
    if (document.hidden || !document.hasFocus()) return;
    const len = heroSlides.value.length;
    if (len > 1) heroIndex.value = (heroIndex.value + 1) % len;
  }, 11000);
}

function restartAutoTimer(): void {
  startAutoTimer();
}

function centerActivePoster(): void {
  const strip = stripRef.value;
  if (!strip) return;
  const active = strip.querySelector<HTMLElement>('.hm-card.active');
  if (!active) return;
  const left = active.offsetLeft - (strip.clientWidth - active.clientWidth) / 2;
  strip.scrollTo({ left: Math.max(0, left), behavior: 'smooth' });
}

/** Focus preview: keyboard/gamepad focus selects the poster and its hero. */
function panelEpisodeLabel(item: BaseItem): string {
  if (item.Type === 'Episode' && item.ParentIndexNumber != null && item.IndexNumber != null) {
    return `S${item.ParentIndexNumber} E${item.IndexNumber}`;
  }
  return '';
}

function panelEyebrow(item: BaseItem): string {
  const parts: string[] = [];
  switch (item.Type) {
    case 'Movie':
      parts.push('Фильм');
      break;
    case 'Series':
    case 'Episode':
      parts.push('Сериал');
      break;
    case 'MusicVideo':
      parts.push('Клип');
      break;
    case 'Video':
      parts.push('Видео');
      break;
    default:
      if (item.Type) parts.push(item.Type);
  }
  const ep = panelEpisodeLabel(item);
  if (ep) parts.push(ep);
  return parts.join(' · ');
}

function panelStats(item: BaseItem): { label: string; value: string }[] {
  const stats: { label: string; value: string }[] = [];
  const rating = item.CommunityRating;
  if (rating != null) stats.push({ label: 'Рейтинг', value: `${rating.toFixed(1)} IMDb` });
  if (item.ProductionYear) stats.push({ label: 'Год', value: String(item.ProductionYear) });
  const runtime = formatRuntime(item.RunTimeTicks ?? item.MediaSources?.[0]?.RunTimeTicks);
  if (runtime && item.Type !== 'Series') stats.push({ label: 'Длительность', value: runtime });
  const ep = panelEpisodeLabel(item);
  if (ep) stats.push({ label: 'Эпизод', value: ep });
  const pct = progressPct(item);
  if (pct > 1 && pct < 98) stats.push({ label: 'Прогресс', value: `${Math.round(pct)}%` });
  if (item.OfficialRating) stats.push({ label: 'Возраст', value: item.OfficialRating });
  return stats.slice(0, 4);
}

function panelGenres(item: BaseItem): string {
  return (item.Genres ?? []).filter(Boolean).slice(0, 3).join(' · ');
}

function panelActionLabel(item: BaseItem): string {
  if (!isPlayable(item)) return 'Открыть';
  return resumePosition(item) != null ? 'Продолжить' : 'Смотреть';
}

function panelResumeHint(item: BaseItem): string {
  const pos = resumePosition(item);
  if (pos == null || !isPlayable(item)) return '';
  return `с ${formatTicks(pos)}`;
}

function panelFavorite(item: BaseItem): boolean {
  const override = favOverrides.value[item.Id];
  return override !== undefined ? override : Boolean(item.UserData?.IsFavorite);
}

function previewSlide(index: number): void {
  if (index === heroIndex.value) return;
  if (index < 0 || index >= heroSlides.value.length) return;
  heroIndex.value = index;
}

function onPosterFocus(index: number): void {
  if (!isBigPicture()) return;
  // Mouse clicks focus the card too; mouse preview happens on hover instead
  // so a click always opens/plays the card under the cursor.
  if (bp.inputMode === 'mouse' || bp.inputMode === 'touch') return;
  previewSlide(index);
}

// Hover preview reacts to real pointer movement only: a cursor parked over
// the strip when Home opens must not replace the first slide on its own.
let stripPointerX = 0;
let stripPointerY = 0;
let stripPointerKnown = false;

function onStripPointerMove(event: PointerEvent): void {
  if (!isBigPicture() || event.pointerType === 'touch') return;
  if (
    stripPointerKnown &&
    Math.abs(event.clientX - stripPointerX) < 2 &&
    Math.abs(event.clientY - stripPointerY) < 2
  ) {
    return;
  }
  stripPointerKnown = true;
  stripPointerX = event.clientX;
  stripPointerY = event.clientY;
  const card = (event.target instanceof Element ? event.target : null)?.closest<HTMLElement>('.hm-card');
  if (!card || !stripRef.value) return;
  const cards = Array.from(stripRef.value.querySelectorAll<HTMLElement>('.hm-card'));
  const index = cards.indexOf(card);
  if (index >= 0) previewSlide(index);
}

function onStripPointerLeave(): void {
  stripPointerKnown = false;
}

watch(heroSlides, (slides) => {
  if (heroIndex.value >= slides.length) heroIndex.value = 0;
  void nextTick(centerActivePoster);
});

watch(heroIndex, () => {
  void nextTick(centerActivePoster);
  void nextTick(updateHmDescLines);
  // The active card expands sideways with an info panel: re-center after the
  // width transition settles so the selected card stays in the middle.
  if (document.documentElement.classList.contains('platform-bigpicture')) {
    window.setTimeout(() => {
      centerActivePoster();
      updateHmDescLines();
    }, 360);
  }
});

function isResumable(item: BaseItem): boolean {
  return isPlayable(item) && resumePosition(item) != null;
}

function onPosterClick(item: BaseItem, index: number): void {
  if (index === heroIndex.value) {
    // One click on the pinned unfinished title continues playback.
    if (isResumable(item)) {
      primaryAction();
      return;
    }
    openItem(item);
    return;
  }
  heroIndex.value = index;
  restartAutoTimer();
}

function posterTitle(item: BaseItem, index: number): string {
  const title = itemTitle(item);
  if (index === heroIndex.value) {
    return isResumable(item) ? `${title} — продолжить просмотр` : `${title} — открыть`;
  }
  return `${title} — показать`;
}

function openItem(item: BaseItem | null): void {
  if (!item) return;
  void router.push({ name: 'item', params: { id: item.Id } });
}

function primaryAction(): void {
  const item = featured.value;
  if (!item) return;
  if (!isPlayable(item)) {
    openItem(item);
    return;
  }
  void player.playItems([item.Id], 0, false, resumePosition(item));
}

async function toggleFavorite(): Promise<void> {
  const item = featured.value;
  if (!item || favBusy.value) return;
  const next = !isFavorite.value;
  favBusy.value = true;
  favOverrides.value = { ...favOverrides.value, [item.Id]: next };
  try {
    await api.setFavorite(item.Id, next);
    if (item.UserData) item.UserData.IsFavorite = next;
    ui.toast(next ? 'Добавлено в избранное' : 'Убрано из избранного', 'success', 1900, {
      icon: next ? 'heart-fill' : 'heart',
    });
  } catch (e) {
    favOverrides.value = { ...favOverrides.value, [item.Id]: !next };
    ui.toast(e instanceof Error ? e.message : String(e), 'error');
  } finally {
    favBusy.value = false;
  }
}

function goSearch(): void {
  menuOpen.value = false;
  void router.push({ name: 'search' });
}

function focusMenuFirst(): void {
  void nextTick(() => {
    const first = accountRef.value?.querySelector<HTMLElement>('.hm-menu-item');
    first?.focus({ preventScroll: true });
  });
}

function toggleMenu(): void {
  menuOpen.value = !menuOpen.value;
  if (menuOpen.value) focusMenuFirst();
}

function closeMenu(returnFocus = false): void {
  menuOpen.value = false;
  if (returnFocus) {
    void nextTick(() => avatarRef.value?.focus({ preventScroll: true }));
  }
}

function changeServer(): void {
  menuOpen.value = false;
  void router.push({ name: 'setup', query: { change: '1' } });
}

async function refreshMedia(): Promise<void> {
  menuOpen.value = false;
  await reload();
  if (!error.value) ui.toast('Медиатека обновлена', 'success', 2000);
}

function onDocumentPointerDown(event: PointerEvent): void {
  if (!menuOpen.value) return;
  const target = event.target as Node | null;
  if (accountRef.value && target && !accountRef.value.contains(target)) {
    menuOpen.value = false;
  }
}

function onKeydown(event: KeyboardEvent): void {
  if (event.key === 'Escape' && menuOpen.value) {
    event.preventDefault();
    closeMenu(true);
  }
}

async function reload(): Promise<void> {
  // With cached home data there is no skeleton: keep showing it and swap in
  // the refreshed payload when it arrives.
  if (!data.value) loading.value = true;
  error.value = null;
  try {
    const fresh = await session.loadHome();
    data.value = fresh;
    homeCache.data = fresh;
    await nextTick();
    centerActivePoster();
    requestInitialFocus();
  } catch (e) {
    if (!data.value) error.value = e instanceof Error ? e.message : String(e);
  } finally {
    loading.value = false;
  }
}

onMounted(() => {
  document.addEventListener('pointerdown', onDocumentPointerDown);
  window.addEventListener('keydown', onKeydown);
  window.addEventListener('resize', measureHeroSoft);
  startAutoTimer();
  void nextTick(() => {
    updateHmDescLines();
    measureHeroSoft();
    requestInitialFocus();
    if (typeof ResizeObserver !== 'undefined' && stripRef.value) {
      stripObserver = new ResizeObserver(() => updateHmDescLines());
      stripObserver.observe(stripRef.value);
    }
    window.setTimeout(updateHmDescLines, 120);
    window.setTimeout(updateHmDescLines, 420);
    void document.fonts?.ready.then(() => updateHmDescLines());
  });
  // Cached home data is already painted; refresh in the background.
  void reload();
});

onBeforeUnmount(() => {
  stopAutoTimer();
  document.removeEventListener('pointerdown', onDocumentPointerDown);
  window.removeEventListener('keydown', onKeydown);
  window.removeEventListener('resize', measureHeroSoft);
  stripObserver?.disconnect();
  stripObserver = null;
});
</script>

<template>
  <div class="hm-root" :class="{ 'menu-open': menuOpen }">
    <div v-if="featured" class="hm-bg" data-tauri-drag-region>
      <Transition name="hm-fade">
        <div
          v-if="heroBackdrop"
          :key="`${featured.Id}:${heroPortrait}`"
          class="hm-slide"
          :class="{ 'is-poster': heroPortrait, 'is-soft': heroSoft && !heroPortrait }"
          :style="heroSoft && !heroPortrait ? { '--hm-blur': `${heroBlur.toFixed(1)}px` } : undefined"
        >
          <img
            class="hm-backdrop"
            :src="heroBackdrop"
            alt=""
            decoding="async"
            fetchpriority="high"
            @load="onHeroArtLoad"
          />
        </div>
      </Transition>
      <div class="hm-shade hm-shade-left" />
    </div>

    <header class="hm-nav" data-tauri-drag-region="deep">
      <nav class="hm-links" aria-label="Основная навигация">
        <RouterLink to="/" class="hm-link active">Главная</RouterLink>
        <RouterLink
          v-for="lib in navLibraries"
          :key="lib.Id"
          :to="{ name: 'library', params: { id: lib.Id } }"
          class="hm-link"
          :title="lib.Name ?? 'Медиатека'"
        >
          {{ lib.Name ?? 'Медиатека' }}
        </RouterLink>
      </nav>

      <div class="hm-actions">
        <button class="hm-icon" type="button" title="Поиск" aria-label="Поиск" @click="goSearch">
          <Icon name="search" :size="22" />
        </button>
        <div ref="accountRef" class="hm-account">
          <button
            ref="avatarRef"
            class="hm-avatar"
            type="button"
            :title="userName"
            :aria-label="`Профиль: ${userName}`"
            :aria-expanded="menuOpen"
            aria-haspopup="menu"
            @click.stop="toggleMenu"
          >
            <img
              v-if="avatarUrl && !avatarFailed"
              class="hm-avatar-img"
              :src="avatarUrl"
              alt=""
              decoding="async"
              @error="avatarFailed = true"
            />
            <span v-else>{{ userInitial }}</span>
          </button>
          <Transition name="hm-pop">
            <div v-if="menuOpen" class="hm-menu" role="menu" @click.stop>
              <div class="hm-menu-head">
                <b>{{ userName }}</b>
                <span>{{ serverName }}</span>
              </div>
              <button class="hm-menu-item" type="button" role="menuitem" @click="refreshMedia">
                <Icon name="refresh" :size="17" :class="{ spin: loading }" />
                Обновить медиатеку
              </button>
              <RouterLink to="/remote" class="hm-menu-item" role="menuitem" @click="closeMenu">
                <Icon name="remote" :size="17" />
                Пульт
              </RouterLink>
              <RouterLink to="/trackers" class="hm-menu-item" role="menuitem" @click="closeMenu">
                <Icon name="magnet" :size="17" />
                Трекеры
              </RouterLink>
              <RouterLink to="/downloads" class="hm-menu-item" role="menuitem" @click="closeMenu">
                <Icon name="download" :size="17" />
                Загрузки
              </RouterLink>
              <RouterLink to="/settings" class="hm-menu-item" role="menuitem" @click="closeMenu">
                <Icon name="settings" :size="17" />
                Настройки
              </RouterLink>
              <div class="hm-menu-sep" />
              <button class="hm-menu-item" type="button" role="menuitem" @click="changeServer">
                <Icon name="link" :size="17" />
                Сменить сервер
              </button>
            </div>
          </Transition>
        </div>
      </div>
    </header>

    <template v-if="featured">
      <div class="hm-copy">
        <Transition name="hm-copy" mode="out-in">
          <div :key="featured.Id" class="hm-copy-inner">
            <h1 class="hm-title" :class="titleClass">{{ featuredTitle }}</h1>
            <div v-if="metaParts.length" class="hm-meta">
              <template v-for="(part, index) in metaParts" :key="`${featured.Id}-${index}`">
                <span v-if="index > 0" class="hm-dot" aria-hidden="true" />
                <span :class="{ 'hm-match': part.match }">{{ part.text }}</span>
              </template>
            </div>
            <div class="hm-btns">
              <button
                class="hm-play"
                :class="{ 'has-progress': playProgress != null }"
                :style="playProgress != null ? { '--hm-progress': `${playProgress}%` } : undefined"
                type="button"
                data-focus-key="home-primary"
                @click="primaryAction"
              >
                <span v-if="playProgress != null" class="hm-play-fill" aria-hidden="true" />
                <span class="hm-play-label">{{ primaryLabel }}</span>
              </button>
              <button
                class="hm-fav"
                :class="{ on: isFavorite }"
                type="button"
                :disabled="favBusy"
                :title="isFavorite ? 'Убрать из избранного' : 'Добавить в избранное'"
                :aria-label="isFavorite ? 'Убрать из избранного' : 'Добавить в избранное'"
                :aria-pressed="isFavorite"
                data-focus-key="home-favorite"
                data-bp-action="x"
                @click="toggleFavorite"
              >
                <Icon :name="isFavorite ? 'check' : 'plus'" :size="22" />
              </button>
            </div>
          </div>
        </Transition>
      </div>

      <div
        v-if="heroSlides.length"
        class="hm-catalog"
        @mouseenter="autoPaused = true"
        @mouseleave="autoPaused = false"
      >
        <div class="hm-catalog-label">Каталог</div>
        <div
          ref="stripRef"
          class="hm-strip"
          @pointermove.passive="onStripPointerMove"
          @pointerleave="onStripPointerLeave"
        >
          <button
            v-for="(item, index) in heroSlides"
            :key="item.Id"
            type="button"
            class="hm-card"
            :class="{ active: index === heroIndex }"
            :title="posterTitle(item, index)"
            :aria-label="itemTitle(item)"
            :aria-current="index === heroIndex ? 'true' : undefined"
            :data-focus-key="`home-card-${item.Id}`"
            @focus="onPosterFocus(index)"
            @click="onPosterClick(item, index)"
          >
            <span class="hm-poster">
              <img :src="posterArt(item)" :alt="itemTitle(item)" loading="lazy" decoding="async" />
              <span v-if="qualityLabel(item)" class="quality-badge hm-quality">{{ qualityLabel(item) }}</span>
              <span
                v-if="progressPct(item) > 1 && progressPct(item) < 98"
                class="hm-progress"
                aria-hidden="true"
              >
                <i :style="{ width: `${progressPct(item)}%` }" />
              </span>
            </span>
            <span class="hm-info" :class="{ 'no-desc': !item.Overview }" aria-hidden="true">
              <span class="hm-info-top">
                <span class="hm-info-eyebrow">{{ panelEyebrow(item) }}</span>
                <span class="hm-info-title">{{ itemTitle(item) }}</span>
                <span v-if="panelGenres(item)" class="hm-info-genres">{{ panelGenres(item) }}</span>
              </span>
              <span v-if="item.Overview" class="hm-info-desc">
                <span class="hm-info-overview">{{ item.Overview }}</span>
              </span>
              <span v-if="panelStats(item).length" class="hm-info-stats">
                <span v-for="stat in panelStats(item)" :key="stat.label" class="hm-info-stat">
                  <span class="hm-info-stat-label">{{ stat.label }}</span>
                  <span class="hm-info-stat-value">{{ stat.value }}</span>
                </span>
              </span>
              <span class="hm-info-foot">
                <span class="hm-info-cta">
                  <Icon :name="isPlayable(item) ? 'play' : 'info'" :size="16" />
                  <span>{{ panelActionLabel(item) }}</span>
                  <template v-if="panelResumeHint(item)">
                    <span class="hm-info-sep" aria-hidden="true">·</span>
                    <span class="hm-info-resume">{{ panelResumeHint(item) }}</span>
                  </template>
                </span>
                <span v-if="panelFavorite(item)" class="hm-info-fav" aria-label="В избранном">
                  <Icon name="heart-fill" :size="14" />
                </span>
              </span>
            </span>
          </button>
        </div>
      </div>
    </template>

    <div v-else-if="error" class="hm-state">
      <Icon name="info" :size="34" />
      <h3>Не удалось загрузить медиатеку</h3>
      <p>{{ error }}</p>
      <button class="hm-play" type="button" @click="reload">Повторить</button>
    </div>

    <div v-else-if="data && !heroSlides.length" class="hm-state">
      <Icon name="film" :size="34" />
      <h3>Нет непросмотренных фильмов и сериалов</h3>
      <p>Все фильмы и сериалы уже просмотрены или в медиатеке пока нет подходящего контента.</p>
      <button class="hm-play" type="button" @click="refreshMedia">Обновить</button>
    </div>

    <div v-else class="hm-state">
      <span class="spinner" />
      <p>Загружаем медиатеку…</p>
    </div>
  </div>
</template>

<style scoped lang="scss">
.hm-root {
  --hm-pad: clamp(22px, 3.4vw, 58px);
  --hm-yellow: #f5c518;
  position: relative;
  height: 100%;
  min-height: 0;
  display: flex;
  flex-direction: column;
  overflow: hidden;
  /* The scaled backdrop is clipped inside .hm-bg; clip here too so the page
     can never become a scroll container for focus scrollIntoView(). */
  overflow: clip;
  background: #05070c;
  color: #fff;
  isolation: isolate;
}

/* ---------- backdrop ---------- */
.hm-bg {
  position: absolute;
  inset: 0;
  z-index: 0;
  /* A soft/poster backdrop is transform-scaled beyond the frame. Without an
     own clip that overflow leaks into the root's scrollable area and any
     scrollIntoView() on a focused poster scrolls the whole page (backdrop
     plus hero copy) sideways. */
  overflow: hidden;
  pointer-events: none;
  background: #05070c;
}
.hm-slide {
  position: absolute;
  inset: 0;
}
.hm-backdrop {
  position: absolute;
  inset: 0;
  width: 100%;
  height: 100%;
  object-fit: cover;
  object-position: center 22%;
}
/* Low-resolution backdrop: a soft cinematic blur reads as intentional depth
   instead of a pixelated upscale on large screens. */
.hm-slide.is-soft .hm-backdrop {
  filter: blur(var(--hm-blur, 6px)) saturate(1.05) brightness(0.95);
  transform: scale(1.04);
}
/* Portrait poster fallback: turn it into a soft ambient fill instead of
   stretching/cropping the poster across the whole hero. */
.hm-slide.is-poster .hm-backdrop {
  object-position: center;
  filter: blur(42px) saturate(1.2) brightness(0.52);
  transform: scale(1.28);
}
.hm-shade {
  position: absolute;
  inset: 0;
  pointer-events: none;
}
/* Flat translucent scrim (no gradients): subtle full-frame tint so the backdrop
   stays visible without any hard-edged dark blocks over the hero. */
.hm-shade-left {
  background: rgba(3, 5, 9, 0.34);
}

/* ---------- top menu ---------- */
.hm-nav {
  position: relative;
  z-index: 10;
  flex: none;
  height: clamp(68px, 9.6vh, 92px);
  box-sizing: border-box;
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 18px;
  padding: 0 max(var(--hm-pad), var(--wc-right-inset, 0px)) 0
    max(var(--hm-pad), var(--wc-left-inset, 0px));
  user-select: none;
}
.hm-links {
  display: flex;
  align-items: center;
  gap: clamp(18px, 2.4vw, 36px);
  min-width: 0;
  overflow: hidden;
}
.hm-link {
  position: relative;
  flex: none;
  padding: 6px 0;
  color: rgba(255, 255, 255, 0.7);
  font-size: clamp(11.5px, 0.88vw, 13px);
  font-weight: 600;
  letter-spacing: 0.1em;
  text-transform: uppercase;
  text-decoration: none;
  white-space: nowrap;
  transition: color 0.2s ease;
}
.hm-link:hover,
.hm-link.active {
  color: #fff;
}
.hm-actions {
  display: flex;
  align-items: center;
  gap: clamp(8px, 1.2vw, 16px);
  flex: none;
}
.hm-icon {
  width: 38px;
  height: 38px;
  display: grid;
  place-items: center;
  padding: 0;
  border: none;
  border-radius: 50%;
  background: transparent;
  color: rgba(255, 255, 255, 0.86);
  transition:
    background-color 0.18s ease,
    color 0.18s ease;
}
.hm-icon:hover {
  background: rgba(255, 255, 255, 0.12);
  color: #fff;
}
.hm-account {
  position: relative;
}
.hm-avatar {
  width: clamp(34px, 3vw, 42px);
  height: clamp(34px, 3vw, 42px);
  display: grid;
  place-items: center;
  padding: 0;
  overflow: hidden;
  border-radius: 50%;
  border: 1px solid rgba(255, 255, 255, 0.45);
  background: rgba(16, 19, 28, 0.72);
  color: #fff;
  font-size: 14px;
  font-weight: 700;
  transition: border-color 0.18s ease;
}
.hm-avatar-img {
  width: 100%;
  height: 100%;
  display: block;
  object-fit: cover;
}
.hm-avatar:hover {
  border-color: #fff;
}

/* ---------- account menu ---------- */
.hm-menu {
  position: absolute;
  right: 0;
  top: calc(100% + 12px);
  z-index: 40;
  width: 248px;
  padding: 7px;
  border-radius: 12px;
  border: 1px solid rgba(255, 255, 255, 0.14);
  background: #10131c;
}
.hm-menu-head {
  display: flex;
  flex-direction: column;
  gap: 2px;
  padding: 8px 10px 10px;
  margin-bottom: 4px;
  border-bottom: 1px solid rgba(255, 255, 255, 0.08);
}
.hm-menu-head b {
  font-size: 13.5px;
  font-weight: 650;
  color: #fff;
}
.hm-menu-head span {
  font-size: 11.5px;
  color: rgba(255, 255, 255, 0.5);
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}
.hm-menu-item {
  display: flex;
  align-items: center;
  gap: 10px;
  width: 100%;
  height: 36px;
  padding: 0 10px;
  border: none;
  border-radius: 9px;
  background: transparent;
  color: rgba(255, 255, 255, 0.86);
  font-size: 13px;
  font-weight: 500;
  text-align: left;
  text-decoration: none;
  transition:
    background-color 0.16s ease,
    color 0.16s ease;
}
.hm-menu-item:hover {
  background: rgba(255, 255, 255, 0.09);
  color: #fff;
}
.hm-menu-sep {
  height: 1px;
  margin: 5px 4px;
  background: rgba(255, 255, 255, 0.08);
}
.spin {
  animation: hm-spin 0.9s linear infinite;
}
@keyframes hm-spin {
  to {
    transform: rotate(360deg);
  }
}

/* ---------- hero copy ---------- */
.hm-copy {
  position: relative;
  z-index: 4;
  flex: 1 1 auto;
  min-height: 0;
  display: flex;
  align-items: center;
  padding: 0 var(--hm-pad);
}
.hm-copy-inner {
  max-width: min(64vw, 1040px);
  padding-bottom: clamp(4px, 3vh, 30px);
  will-change: opacity, transform;
}
.hm-title {
  margin: 0 0 clamp(10px, 1.6vh, 18px);
  font-size: clamp(40px, 5.6vw, 86px);
  line-height: 0.98;
  font-weight: 800;
  letter-spacing: -0.02em;
  text-transform: uppercase;
  color: #fff;
  overflow-wrap: anywhere;
  text-wrap: balance;
}
.hm-title.long {
  font-size: clamp(32px, 4.5vw, 68px);
}
.hm-meta {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 7px 10px;
  margin-bottom: clamp(16px, 2.4vh, 26px);
  font-size: clamp(13px, 1.02vw, 15.5px);
  font-weight: 500;
  color: rgba(255, 255, 255, 0.9);
}
.hm-dot {
  display: inline-block;
  width: 3px;
  height: 3px;
  border-radius: 50%;
  background: rgba(255, 255, 255, 0.45);
}
.hm-match {
  color: #3ddc97;
  font-weight: 700;
}
.hm-btns {
  display: flex;
  align-items: center;
  gap: 12px;
}
.hm-play {
  position: relative;
  overflow: hidden;
  height: clamp(46px, 4.2vw, 54px);
  padding: 0 clamp(26px, 2.5vw, 38px);
  display: inline-flex;
  align-items: center;
  justify-content: center;
  border: none;
  border-radius: 999px;
  background: var(--hm-yellow);
  color: #0e0f0c;
  font-size: clamp(12.5px, 0.95vw, 14.5px);
  font-weight: 800;
  letter-spacing: 0.07em;
  text-transform: uppercase;
  line-height: 1;
  transition:
    background-color 0.18s ease,
    border-color 0.18s ease,
    color 0.18s ease;
}
.hm-play-label {
  position: relative;
  z-index: 1;
}
.hm-play-fill {
  position: absolute;
  left: 0;
  top: 0;
  bottom: 0;
  width: var(--hm-progress, 0%);
  z-index: 0;
  background: #f5c518;
  transition: width 0.35s var(--ease-out);
}
/* «Продолжить»: непрозрачный двухцветный фон-прогресс. Просмотренная часть —
   ярко-жёлтая (#f5c518), оставшаяся — тёмное золото (#a87d0d). Тёмный текст
   читается на обоих цветах (контраст > 5:1). */
.hm-play.has-progress {
  background: #a87d0d;
  border: none;
  color: #151105;
}
.hm-play:hover {
  background: #ffd84a;
}
.hm-play.has-progress:hover {
  background: #b98d12;
  color: #151105;
}
.hm-play.has-progress:hover .hm-play-fill {
  background: #ffd84a;
}
.hm-fav {
  width: clamp(46px, 4.2vw, 54px);
  height: clamp(46px, 4.2vw, 54px);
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
    color 0.18s ease;
}
.hm-fav:hover {
  background: rgba(255, 255, 255, 0.16);
  border-color: #fff;
}
.hm-fav.on {
  background: var(--hm-yellow);
  border-color: var(--hm-yellow);
  color: #0e0f0c;
}
.hm-fav:disabled {
  opacity: 0.7;
}

/* ---------- bottom poster catalog ---------- */
.hm-catalog {
  position: relative;
  z-index: 5;
  flex: none;
  padding-bottom: max(clamp(16px, 2.8vh, 32px), env(safe-area-inset-bottom));
}
.hm-catalog-label {
  padding: 0 var(--hm-pad) 8px;
  font-size: 11px;
  font-weight: 650;
  letter-spacing: 0.13em;
  text-transform: uppercase;
  color: rgba(255, 255, 255, 0.9);
}
.hm-strip {
  position: relative;
  display: flex;
  align-items: flex-end;
  gap: clamp(8px, 0.72vw, 12px);
  width: fit-content;
  max-width: 100%;
  margin-left: auto;
  margin-right: auto;
  overflow-x: auto;
  overflow-y: hidden;
  padding: 12px var(--hm-pad) 4px;
  scrollbar-width: none;
  -webkit-overflow-scrolling: touch;
}
.hm-strip::-webkit-scrollbar {
  display: none;
}
.hm-card {
  --hm-poster-h: clamp(150px, 25vh, 236px);
  position: relative;
  flex: none;
  display: flex;
  align-items: stretch;
  height: var(--hm-poster-h);
  width: calc(var(--hm-poster-h) * 0.6667);
  padding: 0;
  border-radius: 8px;
  overflow: hidden;
  border: 2px solid transparent;
  background: #10131c;
  text-align: left;
  transition: border-color 0.16s ease;
}
.hm-card:hover {
  border-color: rgba(255, 255, 255, 0.55);
}
.hm-card.active {
  border-color: var(--hm-yellow);
}
.hm-poster {
  position: relative;
  display: block;
  flex: none;
  width: 100%;
  height: 100%;
  overflow: hidden;
}
.hm-card img {
  width: 100%;
  height: 100%;
  display: block;
  object-fit: cover;
}
.hm-info {
  display: none;
}
.hm-progress {
  position: absolute;
  left: 7px;
  right: 7px;
  bottom: 7px;
  height: 3px;
  border-radius: 999px;
  background: rgba(255, 255, 255, 0.28);
  overflow: hidden;
}
.hm-progress i {
  display: block;
  height: 100%;
  border-radius: inherit;
  background: var(--hm-yellow);
}

/* ---------- loading / error / empty ---------- */
.hm-state {
  position: relative;
  z-index: 4;
  flex: 1;
  min-height: 0;
  display: flex;
  flex-direction: column;
  align-items: center;
  justify-content: center;
  gap: 12px;
  padding: 24px;
  text-align: center;
  color: rgba(255, 255, 255, 0.7);
}
.hm-state h3 {
  margin: 0;
  color: #fff;
  font-size: 20px;
  font-weight: 700;
}
.hm-state p {
  margin: 0;
  max-width: 480px;
  font-size: 14px;
  line-height: 1.5;
}
.hm-state .hm-play {
  margin-top: 6px;
}

/* ---------- transitions ---------- */
.hm-fade-enter-active,
.hm-fade-leave-active {
  transition: opacity 0.8s ease;
}
.hm-fade-enter-from,
.hm-fade-leave-to {
  opacity: 0;
}
.hm-copy-enter-active {
  transition:
    opacity 0.4s ease,
    transform 0.5s var(--ease-out);
}
.hm-copy-leave-active {
  transition:
    opacity 0.2s ease,
    transform 0.2s ease;
}
.hm-copy-enter-from {
  opacity: 0;
  transform: translateY(16px);
}
.hm-copy-leave-to {
  opacity: 0;
  transform: translateY(-8px);
}
.hm-pop-enter-active,
.hm-pop-leave-active {
  transition:
    opacity 0.16s ease,
    transform 0.18s var(--ease-out);
  transform-origin: top right;
}
.hm-pop-enter-from,
.hm-pop-leave-to {
  opacity: 0;
  transform: translateY(-6px) scale(0.96);
}

.hm-link:focus-visible,
.hm-icon:focus-visible,
.hm-avatar:focus-visible,
.hm-play:focus-visible,
.hm-fav:focus-visible,
.hm-card:focus-visible,
.hm-menu-item:focus-visible {
  outline: 2px solid var(--hm-yellow);
  outline-offset: 3px;
}

/* ---------- responsive ---------- */
@media (max-width: 900px) {
  .hm-title {
    font-size: clamp(32px, 6.4vw, 54px);
  }
  .hm-title.long {
    font-size: clamp(26px, 5vw, 42px);
  }
  .hm-copy-inner {
    max-width: 82vw;
  }
  .hm-card {
    --hm-poster-h: clamp(130px, 22vh, 190px);
  }
}
@media (max-width: 600px) {
  .hm-root {
    --hm-pad: 18px;
  }
  .hm-nav {
    height: 60px;
    padding-top: max(10px, env(safe-area-inset-top));
  }
  .hm-links {
    gap: 14px;
  }
  .hm-link {
    font-size: 11px;
    letter-spacing: 0.07em;
  }
  .hm-copy-inner {
    max-width: 100%;
  }
  .hm-title {
    font-size: clamp(28px, 9vw, 40px);
  }
  .hm-title.long {
    font-size: clamp(24px, 7.4vw, 34px);
  }
  .hm-meta {
    gap: 6px 8px;
    font-size: 12.5px;
  }
  .hm-card {
    --hm-poster-h: clamp(116px, 20vh, 160px);
  }
  .hm-strip {
    gap: 8px;
  }
  .hm-icon {
    width: 34px;
    height: 34px;
  }
}

:global(html.platform-touch .hm-root) {
  -webkit-tap-highlight-color: transparent;
}
:global(html.platform-mobile .hm-nav) {
  height: calc(60px + env(safe-area-inset-top, 0px));
}
:global(html.platform-mobile .content.content-home) {
  padding-bottom: 0 !important;
}
:global(html.platform-bigpicture .hm-link) {
  font-size: 18px;
  letter-spacing: 0.08em;
}
/* Big Picture hero & centered fluid poster dock. Sizes use the logical
   viewport (--bp-vw/--bp-vh) so 960×540 TV, 1280×820 windows and a 3440×1440
   desktop at zoom keep the same proportions; posters grow with the screen. */
:global(html.platform-bigpicture .hm-title) {
  font-size: clamp(42px, calc(var(--bp-vw, 100vw) * 0.052), 98px);
}
:global(html.platform-bigpicture .hm-title.long) {
  font-size: clamp(36px, calc(var(--bp-vw, 100vw) * 0.043), 84px);
}
:global(html.platform-bigpicture .hm-meta) {
  font-size: clamp(15px, calc(var(--bp-vh, 100vh) * 0.021), 19px);
  gap: 8px 12px;
  margin-bottom: clamp(14px, calc(var(--bp-vh, 100vh) * 0.026), 24px);
}
:global(html.platform-bigpicture .hm-play),
:global(html.platform-bigpicture .hm-fav) {
  height: clamp(52px, calc(var(--bp-vh, 100vh) * 0.07), 66px);
  min-width: clamp(52px, calc(var(--bp-vh, 100vh) * 0.07), 66px);
  font-size: clamp(15px, calc(var(--bp-vh, 100vh) * 0.02), 18px);
}
:global(html.platform-bigpicture .hm-copy-inner) {
  max-width: min(33%, 620px);
}
:global(html.platform-bigpicture .hm-catalog) {
  padding-left: var(--hm-pad);
  padding-right: var(--hm-pad);
  padding-bottom: clamp(12px, calc(var(--bp-vh, 100vh) * 0.02), 24px);
}
:global(html.platform-bigpicture .hm-catalog-label) {
  padding: 0 0 6px;
  text-align: center;
  font-size: clamp(11px, calc(var(--bp-vh, 100vh) * 0.016), 14px);
}
:global(html.platform-bigpicture .hm-strip) {
  width: fit-content;
  max-width: 100%;
  margin-left: auto;
  margin-right: auto;
  padding: 22px 18px 16px;
  gap: clamp(10px, calc(var(--bp-vw, 100vw) * 0.009), 22px);
}
:global(html.platform-bigpicture .hm-card) {
  --hm-poster-h: clamp(150px, calc(170px + (var(--bp-vh, 100vh) - 540px) * 0.48), 480px);
  --hm-info-w: clamp(250px, calc(var(--bp-vw, 100vw) * 0.27), 520px);
  width: auto;
  border-radius: 12px;
}
:global(html.platform-bigpicture .hm-poster) {
  width: calc(var(--hm-poster-h) * 0.6667);
}
/* Expanded focus card: the active poster reveals an info panel on its side. */
:global(html.platform-bigpicture .hm-info) {
  display: flex;
  flex: 0 0 auto;
  flex-direction: column;
  justify-content: flex-start;
  gap: clamp(5px, calc(var(--bp-vh, 100vh) * 0.014), 12px);
  width: 0;
  min-width: 0;
  padding: 0;
  opacity: 0;
  overflow: hidden;
  text-align: left;
  color: #fff;
  white-space: normal;
  transition:
    width 0.32s var(--ease-out),
    padding 0.32s var(--ease-out),
    opacity 0.2s ease;
}
:global(html.platform-bigpicture .hm-card.active .hm-info) {
  width: var(--hm-info-w);
  padding: clamp(12px, calc(var(--bp-vh, 100vh) * 0.022), 22px)
    clamp(14px, calc(var(--bp-vw, 100vw) * 0.012), 26px);
  opacity: 1;
}
:global(html.platform-bigpicture .hm-info-top) {
  display: flex;
  flex-direction: column;
  gap: 4px;
  min-width: 0;
  flex: none;
}
:global(html.platform-bigpicture .hm-info-eyebrow) {
  display: block;
  font-size: clamp(9.5px, calc(var(--bp-vh, 100vh) * 0.015), 11.5px);
  font-weight: 700;
  letter-spacing: 0.12em;
  text-transform: uppercase;
  color: var(--hm-yellow);
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}
:global(html.platform-bigpicture .hm-info-title) {
  display: -webkit-box;
  -webkit-box-orient: vertical;
  -webkit-line-clamp: 2;
  overflow: hidden;
  font-size: clamp(16px, calc(var(--bp-vh, 100vh) * 0.03), 28px);
  line-height: 1.08;
  font-weight: 800;
  letter-spacing: -0.015em;
  text-transform: uppercase;
  color: #fff;
}
:global(html.platform-bigpicture .hm-info-meta) {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 3px 8px;
  font-size: clamp(10.5px, calc(var(--bp-vh, 100vh) * 0.018), 14.5px);
  font-weight: 500;
  color: rgba(255, 255, 255, 0.84);
}
:global(html.platform-bigpicture .hm-info-match) {
  color: #3ddc97;
  font-weight: 700;
}
:global(html.platform-bigpicture .hm-info-dot) {
  display: inline-block;
  width: 3px;
  height: 3px;
  border-radius: 50%;
  background: rgba(255, 255, 255, 0.42);
}
:global(html.platform-bigpicture .hm-info-genres) {
  display: block;
  font-size: clamp(10.5px, calc(var(--bp-vh, 100vh) * 0.017), 13.5px);
  color: rgba(255, 255, 255, 0.52);
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}
:global(html.platform-bigpicture .hm-info-desc) {
  display: flex;
  flex: 1 1 0;
  min-height: 0;
  overflow: hidden;
}
:global(html.platform-bigpicture .hm-info-overview) {
  display: -webkit-box;
  -webkit-box-orient: vertical;
  -webkit-line-clamp: var(--hm-desc-lines, 3);
  line-clamp: var(--hm-desc-lines, 3);
  overflow: hidden;
  align-self: flex-start;
  width: 100%;
  min-height: 0;
  font-size: clamp(10.5px, calc(var(--bp-vh, 100vh) * 0.018), 14.5px);
  line-height: 1.42;
  color: rgba(255, 255, 255, 0.7);
}
:global(html.platform-bigpicture .hm-info-stats) {
  display: grid;
  grid-template-columns: repeat(2, minmax(0, 1fr));
  gap: clamp(4px, calc(var(--bp-vh, 100vh) * 0.012), 10px)
    clamp(10px, calc(var(--bp-vw, 100vw) * 0.012), 22px);
  flex: none;
  min-width: 0;
}
:global(html.platform-bigpicture .hm-info-stat) {
  display: flex;
  flex-direction: column;
  gap: 1px;
  min-width: 0;
}
:global(html.platform-bigpicture .hm-info-stat-label) {
  font-size: clamp(8.5px, calc(var(--bp-vh, 100vh) * 0.013), 10.5px);
  font-weight: 700;
  letter-spacing: 0.1em;
  text-transform: uppercase;
  color: rgba(255, 255, 255, 0.42);
  white-space: nowrap;
}
:global(html.platform-bigpicture .hm-info-stat-value) {
  font-size: clamp(11px, calc(var(--bp-vh, 100vh) * 0.019), 15px);
  font-weight: 600;
  color: rgba(255, 255, 255, 0.92);
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}
:global(html.platform-bigpicture .hm-info-foot) {
  display: flex;
  align-items: center;
  gap: 10px;
  flex: none;
  min-width: 0;
  margin-top: 0;
}
:global(html.platform-bigpicture .hm-info.no-desc .hm-info-foot) {
  margin-top: auto;
}
:global(html.platform-bigpicture .hm-info-cta) {
  display: inline-flex;
  align-items: center;
  gap: 8px;
  height: clamp(32px, calc(var(--bp-vh, 100vh) * 0.05), 46px);
  padding: 0 clamp(12px, calc(var(--bp-vw, 100vw) * 0.012), 22px);
  border-radius: 999px;
  background: rgba(255, 255, 255, 0.13);
  border: 1px solid rgba(255, 255, 255, 0.18);
  font-size: clamp(11.5px, calc(var(--bp-vh, 100vh) * 0.02), 15.5px);
  font-weight: 700;
  color: #fff;
  white-space: nowrap;
}
:global(html.platform-bigpicture .hm-info-cta svg) {
  color: var(--hm-yellow);
  flex: none;
}
:global(html.platform-bigpicture .hm-info-sep) {
  color: rgba(255, 255, 255, 0.4);
}
:global(html.platform-bigpicture .hm-info-resume) {
  font-weight: 500;
  color: rgba(255, 255, 255, 0.65);
  font-variant-numeric: tabular-nums;
}
:global(html.platform-bigpicture .hm-info-fav) {
  display: inline-grid;
  place-items: center;
  width: clamp(28px, calc(var(--bp-vh, 100vh) * 0.04), 36px);
  height: clamp(28px, calc(var(--bp-vh, 100vh) * 0.04), 36px);
  flex: none;
  border-radius: 50%;
  background: rgba(245, 197, 24, 0.16);
  color: var(--hm-yellow);
}
/* Compact logical canvases (540px TV / tiny desktop windows) */
:global(html.bp-compact.platform-bigpicture .hm-title) {
  font-size: clamp(34px, calc(var(--bp-vw, 100vw) * 0.043), 52px);
}
:global(html.bp-compact.platform-bigpicture .hm-title.long) {
  font-size: clamp(30px, calc(var(--bp-vw, 100vw) * 0.036), 44px);
}
:global(html.bp-compact.platform-bigpicture .hm-meta) {
  font-size: 14px;
  margin-bottom: 10px;
}
:global(html.bp-compact.platform-bigpicture .hm-play),
:global(html.bp-compact.platform-bigpicture .hm-fav) {
  height: 50px;
  min-width: 50px;
  font-size: 14.5px;
}
:global(html.bp-compact.platform-bigpicture .hm-copy-inner) {
  padding-bottom: 8px;
}
:global(html.bp-compact.platform-bigpicture .hm-card) {
  --hm-poster-h: clamp(136px, calc(146px + (var(--bp-vh, 100vh) - 540px) * 0.4), 230px);
  --hm-info-w: clamp(196px, calc(var(--bp-vw, 100vw) * 0.28), 290px);
}
:global(html.bp-compact.platform-bigpicture .hm-info) {
  gap: 2px;
}
:global(html.bp-compact.platform-bigpicture .hm-card.active .hm-info) {
  padding: 9px 11px;
}
:global(html.bp-compact.platform-bigpicture .hm-info-top) {
  gap: 2px;
}
:global(html.bp-compact.platform-bigpicture .hm-info-eyebrow) {
  font-size: 8.5px;
  letter-spacing: 0.1em;
}
:global(html.bp-compact.platform-bigpicture .hm-info-title) {
  font-size: 13.5px;
  -webkit-line-clamp: 1;
}
:global(html.bp-compact.platform-bigpicture .hm-info-meta) {
  font-size: 10px;
  gap: 2px 6px;
}
:global(html.bp-compact.platform-bigpicture .hm-info-genres),
:global(html.bp-compact.platform-bigpicture .hm-info-stats) {
  display: none;
}
:global(html.bp-compact.platform-bigpicture .hm-info-overview) {
  font-size: 10.5px;
  line-height: 1.32;
  -webkit-line-clamp: var(--hm-desc-lines, 2);
  line-clamp: var(--hm-desc-lines, 2);
}
:global(html.bp-compact.platform-bigpicture .hm-info-cta) {
  height: 26px;
  padding: 0 9px;
  font-size: 10.5px;
  gap: 5px;
}
:global(html.bp-compact.platform-bigpicture .hm-info-cta svg) {
  width: 12px;
  height: 12px;
}
:global(html.bp-compact.platform-bigpicture .hm-info-resume) {
  font-size: 9.5px;
}
:global(html.bp-compact.platform-bigpicture .hm-info-fav) {
  width: 24px;
  height: 24px;
}
:global(html.bp-compact.platform-bigpicture .hm-strip) {
  padding-top: 16px;
  padding-bottom: 12px;
}
:global(html.bp-compact.platform-bigpicture .hm-catalog) {
  padding-bottom: 10px;
}
:global(html.platform-bigpicture .hm-link:focus-visible),
:global(html.platform-bigpicture .hm-icon:focus-visible),
:global(html.platform-bigpicture .hm-avatar:focus-visible),
:global(html.platform-bigpicture .hm-play:focus-visible),
:global(html.platform-bigpicture .hm-fav:focus-visible),
:global(html.platform-bigpicture .hm-card:focus-visible),
:global(html.platform-bigpicture .hm-menu-item:focus-visible) {
  border-color: var(--hm-yellow);
}
@media (prefers-reduced-motion: reduce) {
  .hm-fade-enter-active,
  .hm-fade-leave-active,
  .hm-copy-enter-active,
  .hm-copy-leave-active,
  .hm-pop-enter-active,
  .hm-pop-leave-active {
    transition: none;
  }
  .hm-card {
    transition: none;
  }
}
</style>
