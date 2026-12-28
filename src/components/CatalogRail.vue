<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, onMounted, ref, watch } from 'vue';
import Icon from '@/components/Icon.vue';
import { formatRuntime, landscapeUrl, posterUrl } from '@/lib/format';
import { createPosterQuality } from '@/lib/posterQuality';
import type { BaseItem } from '@/lib/types';

const props = defineProps<{ items: BaseItem[]; activeId?: string | null }>();
const emit = defineEmits<{
  (e: 'open', item: BaseItem): void;
  (e: 'end'): void;
  (e: 'scrollPos', left: number): void;
  (e: 'active', id: string): void;
}>();

const railRef = ref<HTMLElement | null>(null);
function validId(id: string | null | undefined): string {
  if (id && props.items.some((i) => i.Id === id)) return id;
  return props.items[0]?.Id ?? '';
}
// First card is expanded on open unless a remembered card is passed in.
const activeId = ref<string>(validId(props.activeId));

const activeIndex = computed(() => {
  const idx = props.items.findIndex((i) => i.Id === activeId.value);
  return idx >= 0 ? idx : 0;
});

watch(
  () => props.items,
  (list) => {
    if (!list.length) {
      activeId.value = '';
      return;
    }
    if (!list.some((i) => i.Id === activeId.value)) {
      activeId.value = validId(props.activeId);
      emit('active', activeId.value);
    }
  },
);

watch(
  () => props.activeId,
  (id) => {
    if (!id) return;
    if (props.items.some((i) => i.Id === id) && activeId.value !== id) {
      activeId.value = id;
      void nextTick(updateDescLines);
    }
  },
);

const quality = createPosterQuality();
function qualityLabel(item: BaseItem | null | undefined): string {
  return quality.label(item);
}

// The description fills whatever height is left between the title/genres and
// the stats/CTA; clamp it to whole lines so long synopses end with an ellipsis
// instead of being cut mid-line or pushing the CTA out of the card.
const DESC_MAX_LINES = 7;
let descObserver: ResizeObserver | null = null;

function updateDescLines(): void {
  const rail = railRef.value;
  if (!rail) return;
  const box = rail.querySelector<HTMLElement>('.lib-card.active .lib-info-desc');
  const text = box?.querySelector<HTMLElement>('.lib-info-overview');
  if (!box || !text) {
    rail.style.removeProperty('--lib-desc-lines');
    return;
  }
  const cs = getComputedStyle(text);
  const lh = parseFloat(cs.lineHeight) || (parseFloat(cs.fontSize) || 14) * 1.42;
  const available = box.clientHeight;
  if (available < 4) return;
  const lines = Math.max(1, Math.min(DESC_MAX_LINES, Math.floor((available + 1) / lh)));
  rail.style.setProperty('--lib-desc-lines', String(lines));
}

function observeActiveDesc(): void {
  if (!descObserver || !railRef.value) return;
  const box = railRef.value.querySelector<HTMLElement>('.lib-card.active .lib-info-desc');
  if (box) descObserver.observe(box);
  updateDescLines();
}

function setActive(item: BaseItem, recenter = true): void {
  if (activeId.value === item.Id) return;
  activeId.value = item.Id;
  emit('active', item.Id);
  void nextTick(observeActiveDesc);
  window.setTimeout(updateDescLines, 30);
  // Hovering expands the card in place; only keyboard/D-pad focus re-centers
  // the shelf (an auto-scroll under a stationary cursor would flip cards).
  if (recenter) scheduleCenter();
}

onMounted(() => {
  void nextTick(observeActiveDesc);
  if (typeof ResizeObserver !== 'undefined' && railRef.value) {
    descObserver = new ResizeObserver(() => updateDescLines());
    descObserver.observe(railRef.value);
    observeActiveDesc();
  }
  void document.fonts?.ready.then(() => updateDescLines());
});

watch(
  () => props.items,
  () => {
    void nextTick(updateDescLines);
  },
);

function scheduleCenter(): void {
  // The info-panel width transition (0.32s) changes the shelf layout. Center
  // once, immediately, using the *settled* geometry projection below: waiting
  // for the transition and centering again would visibly drag the whole shelf
  // backwards for a moment.
  void nextTick(() => center(true));
}

/** Final width of an expanded `.lib-info` (box-sizing: border-box). */
function expandedInfoWidth(rail: HTMLElement): number {
  const probe = document.createElement('div');
  probe.style.cssText =
    'position:absolute;left:-9999px;top:0;visibility:hidden;pointer-events:none;width:var(--lib-info-w);';
  rail.appendChild(probe);
  const width = probe.offsetWidth;
  probe.remove();
  return width;
}

/**
 * Scroll offset that centers the active card once the panel animation has
 * settled: every `.lib-info` collapses to 0 except the active card's, which
 * reaches `infoW`. Reading live offsets/widths alone is wrong mid-transition
 * (old card still wide, new card still narrow), which caused a second,
 * opposite correction 380ms later.
 */
function finalCenterLeft(rail: HTMLElement, card: HTMLElement, infoW: number): number {
  const cards = Array.from(rail.querySelectorAll<HTMLElement>('.lib-card'));
  let finalLeft = card.offsetLeft;
  let infosNow = 0;
  for (const sibling of cards) {
    const info = sibling.querySelector<HTMLElement>('.lib-info');
    const width = info ? info.offsetWidth : 0;
    infosNow += width;
    if (
      sibling !== card &&
      (sibling.compareDocumentPosition(card) & Node.DOCUMENT_POSITION_FOLLOWING) !== 0
    ) {
      // Panels before the active card collapse and pull it left.
      finalLeft -= width;
    }
  }
  const activeInfo = card.querySelector<HTMLElement>('.lib-info');
  const activeInfoNow = activeInfo ? activeInfo.offsetWidth : 0;
  const finalWidth = card.offsetWidth - activeInfoNow + infoW;
  const finalScrollWidth = rail.scrollWidth - infosNow + infoW;
  const max = Math.max(0, finalScrollWidth - rail.clientWidth);
  const target = finalLeft - Math.max(18, (rail.clientWidth - finalWidth) / 2);
  return Math.max(0, Math.min(max, target));
}

function center(smooth: boolean): void {
  const rail = railRef.value;
  if (!rail) return;
  const card = rail.querySelector<HTMLElement>('.lib-card.active');
  if (!card) return;
  const infoW = expandedInfoWidth(rail);
  if (infoW <= 0) return;
  const left = finalCenterLeft(rail, card, infoW);
  try {
    rail.scrollTo({ left, behavior: smooth ? 'smooth' : 'auto' });
  } catch {
    rail.scrollLeft = left;
  }
}

function art(item: BaseItem): string {
  return posterUrl(item, 720) || landscapeUrl(item, 900);
}

function eyebrow(item: BaseItem): string {
  const type =
    item.Type === 'Movie'
      ? 'Фильм'
      : item.Type === 'Series'
        ? 'Сериал'
        : item.Type === 'MusicAlbum'
          ? 'Альбом'
          : item.Type === 'Audio'
            ? 'Трек'
            : item.Type === 'Playlist'
              ? 'Плейлист'
              : 'Медиа';
  return item.ProductionYear ? `${type} · ${item.ProductionYear}` : type;
}

function genres(item: BaseItem): string {
  return (item.Genres ?? []).filter(Boolean).slice(0, 3).join(' · ');
}

function progressPct(item: BaseItem): number {
  const ud = item.UserData;
  if (!ud) return 0;
  if (ud.PlayedPercentage != null) return Math.min(100, Math.max(0, ud.PlayedPercentage));
  const runtime = item.RunTimeTicks ?? item.MediaSources?.[0]?.RunTimeTicks ?? 0;
  const pos = ud.PlaybackPositionTicks ?? 0;
  if (runtime > 0 && pos > 0) return Math.min(100, (pos / runtime) * 100);
  return 0;
}

function stats(item: BaseItem): { label: string; value: string }[] {
  const list: { label: string; value: string }[] = [];
  if (item.CommunityRating != null) list.push({ label: 'Рейтинг', value: `${item.CommunityRating.toFixed(1)} IMDb` });
  if (item.ProductionYear) list.push({ label: 'Год', value: String(item.ProductionYear) });
  const runtime = formatRuntime(item.RunTimeTicks ?? item.MediaSources?.[0]?.RunTimeTicks);
  if (runtime && item.Type !== 'Series') list.push({ label: 'Длительность', value: runtime });
  const pct = progressPct(item);
  if (pct > 1 && pct < 98) list.push({ label: 'Прогресс', value: `${Math.round(pct)}%` });
  if (item.OfficialRating) list.push({ label: 'Возраст', value: item.OfficialRating });
  if (item.Type === 'Series' && item.UserData?.UnplayedItemCount != null) {
    list.push({ label: 'Осталось', value: `${item.UserData.UnplayedItemCount} сер.` });
  }
  return list.slice(0, 4);
}

function actionLabel(item: BaseItem): string {
  const pct = progressPct(item);
  return pct > 1 && pct < 98 ? 'Продолжить' : item.Type === 'Movie' || item.Type === 'Episode' ? 'Смотреть' : 'Открыть';
}

function onFocus(item: BaseItem): void {
  setActive(item);
}

// Hover expansion follows *real* pointer movement only. A stationary cursor
// resting over the rail while the page opens must not hijack the first card
// (Chromium synthesises mouseenter for newly rendered elements under it).
let lastPointerX = 0;
let lastPointerY = 0;
let pointerKnown = false;

function onRailPointerMove(event: PointerEvent): void {
  if (event.pointerType === 'touch') return;
  if (
    pointerKnown &&
    Math.abs(event.clientX - lastPointerX) < 2 &&
    Math.abs(event.clientY - lastPointerY) < 2
  ) {
    return;
  }
  pointerKnown = true;
  lastPointerX = event.clientX;
  lastPointerY = event.clientY;
  const card = (event.target instanceof Element ? event.target : null)?.closest<HTMLElement>('.lib-card');
  if (!card || !railRef.value) return;
  const cards = Array.from(railRef.value.querySelectorAll<HTMLElement>('.lib-card'));
  const item = props.items[cards.indexOf(card)];
  if (item) setActive(item, false);
}

function onRailPointerLeave(): void {
  pointerKnown = false;
}

function onScroll(): void {
  const rail = railRef.value;
  if (!rail) return;
  const remaining = rail.scrollWidth - rail.scrollLeft - rail.clientWidth;
  if (remaining < Math.max(260, rail.clientWidth * 0.6)) emit('end');
}

let scrollRaf = 0;

function onRailScroll(): void {
  if (scrollRaf) return;
  scrollRaf = window.requestAnimationFrame(() => {
    scrollRaf = 0;
    emit('scrollPos', railRef.value?.scrollLeft ?? 0);
  });
  onScroll();
}

/** Card nearest the rail's center (used when restoring a scrolled shelf). */
function syncActiveToScroll(): void {
  const rail = railRef.value;
  if (!rail || !props.items.length) return;
  const center = rail.scrollLeft + rail.clientWidth / 2;
  let bestId = props.items[0].Id;
  let bestDist = Number.POSITIVE_INFINITY;
  rail.querySelectorAll<HTMLElement>('.lib-card').forEach((card, i) => {
    const item = props.items[i];
    if (!item) return;
    const mid = card.offsetLeft + card.offsetWidth / 2;
    const dist = Math.abs(mid - center);
    if (dist < bestDist) {
      bestDist = dist;
      bestId = item.Id;
    }
  });
  activeId.value = bestId;
}

function scrollToOffset(left: number): void {
  void nextTick(() => {
    if (!railRef.value) return;
    railRef.value.scrollLeft = left;
    // Restoring a saved shelf keeps its remembered card; a fresh shelf (or
    // scroll 0) always starts with the first card — never the second one
    // merely because it sits nearer the rail's geometric center.
    const preferred =
      props.activeId && props.items.some((i) => i.Id === props.activeId) ? props.activeId : null;
    if (preferred) {
      if (activeId.value !== preferred) {
        activeId.value = preferred;
        emit('active', preferred);
      }
      void nextTick(observeActiveDesc);
      return;
    }
    if (left <= 2) {
      activeId.value = validId(null);
      emit('active', activeId.value);
      void nextTick(observeActiveDesc);
      return;
    }
    syncActiveToScroll();
    emit('active', activeId.value);
  });
}

function revealActive(): void {
  center(false);
}

onBeforeUnmount(() => {
  if (scrollRaf) window.cancelAnimationFrame(scrollRaf);
  descObserver?.disconnect();
  descObserver = null;
});

defineExpose({ scrollToOffset, revealActive });
</script>

<template>
  <div
    ref="railRef"
    class="lib-rail"
    @scroll.passive="onRailScroll"
    @pointermove.passive="onRailPointerMove"
    @pointerleave="onRailPointerLeave"
  >
    <button
      v-for="(item, index) in items"
      :key="item.Id"
      type="button"
      class="lib-card"
      :class="{ active: index === activeIndex }"
      :title="item.Name ?? ''"
      :aria-label="item.Name ?? 'Без названия'"
      :data-focus-key="`media-${item.Id}`"
      @focus="onFocus(item)"
      @click="emit('open', item)"
    >
      <span class="lib-poster">
        <img v-if="art(item)" :src="art(item)" :alt="item.Name ?? ''" decoding="async" />
        <span v-else class="lib-poster-fallback"><Icon name="film" :size="30" /></span>
        <span v-if="qualityLabel(item)" class="quality-badge lib-quality">{{ qualityLabel(item) }}</span>
        <span
          v-if="progressPct(item) > 1 && progressPct(item) < 98"
          class="lib-progress"
          aria-hidden="true"
        >
          <i :style="{ width: `${progressPct(item)}%` }" />
        </span>
      </span>
      <span class="lib-info" :class="{ 'no-desc': !item.Overview }" aria-hidden="true">
        <span class="lib-info-top">
          <span class="lib-info-eyebrow">{{ eyebrow(item) }}</span>
          <span class="lib-info-title">{{ item.Name ?? 'Без названия' }}</span>
          <span v-if="genres(item)" class="lib-info-genres">{{ genres(item) }}</span>
        </span>
        <span v-if="item.Overview" class="lib-info-desc">
          <span class="lib-info-overview">{{ item.Overview }}</span>
        </span>
        <span v-if="stats(item).length" class="lib-info-stats">
          <span v-for="stat in stats(item)" :key="stat.label" class="lib-info-stat">
            <span class="lib-info-stat-label">{{ stat.label }}</span>
            <span class="lib-info-stat-value">{{ stat.value }}</span>
          </span>
        </span>
        <span class="lib-info-foot">
          <span class="lib-info-cta">
            <Icon :name="index === activeIndex ? 'play' : 'info'" :size="16" />
            <span>{{ actionLabel(item) }}</span>
          </span>
          <span v-if="item.UserData?.IsFavorite" class="lib-info-fav" aria-label="В избранном">
            <Icon name="heart-fill" :size="14" />
          </span>
        </span>
      </span>
    </button>
  </div>
</template>

<style scoped lang="scss">
.lib-rail {
  --lib-info-w: clamp(240px, calc(var(--bp-vw, 100vw) * 0.24), 460px);
  flex: 1 1 auto;
  min-height: 0;
  display: flex;
  align-items: stretch;
  gap: clamp(12px, calc(var(--bp-vw, 100vw) * 0.012), 26px);
  overflow-x: auto;
  overflow-y: hidden;
  padding: 14px 18px 16px;
  margin: 0 -18px;
  scrollbar-width: none;
  scroll-padding: 26px;
  -webkit-overflow-scrolling: touch;
}
.lib-rail::-webkit-scrollbar {
  display: none;
}
.lib-card {
  position: relative;
  flex: none;
  display: flex;
  align-items: stretch;
  align-self: stretch;
  height: auto;
  min-height: 0;
  width: auto;
  padding: 0;
  border: 2px solid transparent;
  border-radius: 16px;
  overflow: hidden;
  background: #10131c;
  text-align: left;
  transition:
    transform 0.24s var(--ease-spring),
    background-color 0.18s ease,
    color 0.18s ease;
}
.lib-card:hover {
  border-color: rgba(255, 255, 255, 0.5);
}
.lib-card.active {
  border-color: var(--accent, #f5c518);
}
.lib-card[data-spatial-focus],
.lib-card:focus-visible {
  transform: scale(1.012);
}
.lib-poster {
  position: relative;
  display: block;
  flex: none;
  height: 100%;
  width: auto;
  aspect-ratio: 2 / 3;
  overflow: hidden;
}
.lib-poster img {
  width: 100%;
  height: 100%;
  display: block;
  object-fit: cover;
}
.lib-poster-fallback {
  display: grid;
  place-items: center;
  width: 100%;
  height: 100%;
  color: var(--muted);
  background: #171b27;
}
.lib-progress {
  position: absolute;
  left: 10px;
  right: 10px;
  bottom: 10px;
  height: 4px;
  border-radius: 999px;
  background: rgba(255, 255, 255, 0.24);
  overflow: hidden;
}
.lib-progress i {
  display: block;
  height: 100%;
  border-radius: inherit;
  background: var(--accent, #f5c518);
}
.lib-info {
  display: flex;
  flex: 0 0 auto;
  flex-direction: column;
  justify-content: flex-start;
  gap: clamp(6px, calc(var(--bp-vh, 100vh) * 0.016), 14px);
  width: 0;
  min-width: 0;
  padding: 0;
  opacity: 0;
  overflow: hidden;
  white-space: normal;
  color: #fff;
  transition:
    width 0.32s var(--ease-out),
    padding 0.32s var(--ease-out),
    opacity 0.2s ease;
}
.lib-card.active .lib-info {
  width: var(--lib-info-w);
  padding: clamp(14px, calc(var(--bp-vh, 100vh) * 0.026), 26px)
    clamp(16px, calc(var(--bp-vw, 100vw) * 0.013), 28px);
  opacity: 1;
}
.lib-info-top {
  display: flex;
  flex-direction: column;
  gap: 4px;
  min-width: 0;
  flex: none;
}
.lib-info-eyebrow {
  display: block;
  font-size: clamp(10px, calc(var(--bp-vh, 100vh) * 0.015), 12px);
  font-weight: 700;
  letter-spacing: 0.12em;
  text-transform: uppercase;
  color: var(--accent, #f5c518);
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}
.lib-info-title {
  display: -webkit-box;
  -webkit-box-orient: vertical;
  -webkit-line-clamp: 2;
  overflow: hidden;
  font-size: clamp(17px, calc(var(--bp-vh, 100vh) * 0.032), 32px);
  line-height: 1.08;
  font-weight: 800;
  letter-spacing: -0.015em;
  text-transform: uppercase;
  color: #fff;
}
.lib-info-genres {
  display: block;
  font-size: clamp(11px, calc(var(--bp-vh, 100vh) * 0.018), 14px);
  color: rgba(255, 255, 255, 0.55);
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}
.lib-info-desc {
  display: flex;
  flex: 1 1 0;
  min-height: 0;
  overflow: hidden;
}
.lib-info-overview {
  display: -webkit-box;
  -webkit-box-orient: vertical;
  -webkit-line-clamp: var(--lib-desc-lines, 4);
  line-clamp: var(--lib-desc-lines, 4);
  overflow: hidden;
  align-self: flex-start;
  width: 100%;
  min-height: 0;
  font-size: clamp(11.5px, calc(var(--bp-vh, 100vh) * 0.019), 15px);
  line-height: 1.42;
  color: rgba(255, 255, 255, 0.72);
}
.lib-info-stats {
  display: grid;
  grid-template-columns: repeat(2, minmax(0, 1fr));
  gap: clamp(5px, calc(var(--bp-vh, 100vh) * 0.012), 12px)
    clamp(10px, calc(var(--bp-vw, 100vw) * 0.012), 22px);
  flex: none;
  min-width: 0;
}
.lib-info-stat {
  display: flex;
  flex-direction: column;
  gap: 1px;
  min-width: 0;
}
.lib-info-stat-label {
  font-size: clamp(9px, calc(var(--bp-vh, 100vh) * 0.013), 11px);
  font-weight: 700;
  letter-spacing: 0.1em;
  text-transform: uppercase;
  color: rgba(255, 255, 255, 0.42);
  white-space: nowrap;
}
.lib-info-stat-value {
  font-size: clamp(12px, calc(var(--bp-vh, 100vh) * 0.02), 16px);
  font-weight: 600;
  color: rgba(255, 255, 255, 0.92);
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}
.lib-info-foot {
  display: flex;
  align-items: center;
  gap: 10px;
  flex: none;
  margin-top: 0;
  min-width: 0;
}
.lib-info.no-desc .lib-info-foot {
  margin-top: auto;
}
.lib-info-cta {
  display: inline-flex;
  align-items: center;
  gap: 8px;
  height: clamp(34px, calc(var(--bp-vh, 100vh) * 0.052), 48px);
  padding: 0 clamp(14px, calc(var(--bp-vw, 100vw) * 0.013), 24px);
  border-radius: 999px;
  background: rgba(255, 255, 255, 0.14);
  border: 1px solid rgba(255, 255, 255, 0.18);
  font-size: clamp(12.5px, calc(var(--bp-vh, 100vh) * 0.021), 16px);
  font-weight: 700;
  color: #fff;
  white-space: nowrap;
}
.lib-info-cta svg {
  color: var(--accent, #f5c518);
  flex: none;
}
.lib-info-fav {
  display: inline-grid;
  place-items: center;
  width: clamp(28px, calc(var(--bp-vh, 100vh) * 0.042), 38px);
  height: clamp(28px, calc(var(--bp-vh, 100vh) * 0.042), 38px);
  flex: none;
  border-radius: 50%;
  background: rgba(245, 197, 24, 0.16);
  color: var(--accent, #f5c518);
}

/* Focused plate = yellow button (colors from the global Big Picture focus
   rule); the CTA flips to dark ink with yellow text like on Home. */
.lib-card[data-spatial-focus] .lib-info-cta,
.lib-card:focus-visible .lib-info-cta {
  background: #151105 !important;
  border-color: #151105 !important;
  color: #f5c518 !important;
}
.lib-card[data-spatial-focus] .lib-info-cta *,
.lib-card:focus-visible .lib-info-cta * {
  color: #f5c518 !important;
}
.lib-card[data-spatial-focus] .lib-info-overview,
.lib-card:focus-visible .lib-info-overview {
  color: rgba(21, 17, 5, 0.82) !important;
}
.lib-card[data-spatial-focus] .lib-info-eyebrow,
.lib-card:focus-visible .lib-info-eyebrow {
  color: rgba(21, 17, 5, 0.72) !important;
}
.lib-card[data-spatial-focus] .lib-info-genres,
.lib-card:focus-visible .lib-info-genres {
  color: rgba(21, 17, 5, 0.66) !important;
}
.lib-card[data-spatial-focus] .lib-info-stat-label,
.lib-card:focus-visible .lib-info-stat-label {
  color: rgba(21, 17, 5, 0.6) !important;
}
.lib-card[data-spatial-focus] .lib-info-fav,
.lib-card:focus-visible .lib-info-fav {
  background: #151105 !important;
  color: #f5c518 !important;
}
.lib-card[data-spatial-focus] .lib-info-fav *,
.lib-card:focus-visible .lib-info-fav * {
  color: #f5c518 !important;
}
.lib-card[data-spatial-focus] .lib-progress,
.lib-card:focus-visible .lib-progress {
  background: rgba(255, 255, 255, 0.35) !important;
}
.lib-card[data-spatial-focus] .lib-progress i,
.lib-card:focus-visible .lib-progress i {
  background: #151105 !important;
}

:global(html.bp-compact .lib-rail) {
  --lib-info-w: clamp(220px, calc(var(--bp-vw, 100vw) * 0.28), 340px);
}
:global(html.bp-compact .lib-info-overview) {
  -webkit-line-clamp: 2;
}
:global(html.bp-compact .lib-info-stats) {
  display: none;
}
</style>
