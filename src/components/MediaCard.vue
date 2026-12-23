<script setup lang="ts">
import { computed, ref, watch } from 'vue';
import { useRouter } from 'vue-router';
import Icon from '@/components/Icon.vue';
import { itemSubtitle, landscapeUrl, posterUrl } from '@/lib/format';
import { wantsQualityBadge } from '@/lib/posterQuality';
import { itemQualityInfo, loadSeriesQuality, type QualityInfo } from '@/lib/quality';
import type { BaseItem } from '@/lib/types';

const props = withDefaults(
  defineProps<{
    item: BaseItem;
    width?: number;
    poster?: boolean;
    progress?: boolean;
    subtitleOverride?: string;
  }>(),
  { width: 172, poster: true, progress: true, subtitleOverride: '' },
);

const router = useRouter();

const art = computed(() => {
  const item = props.item;
  if (props.poster) {
    const max = Math.max(300, props.width * 2);
    return posterUrl(item, max) || landscapeUrl(item, max);
  }
  return landscapeUrl(item, 720) || posterUrl(item, 720);
});

const playedFraction = computed(() => {
  const ud = props.item.UserData;
  if (!ud) return 0;
  if (ud.PlayedPercentage != null) return Math.min(1, Math.max(0, ud.PlayedPercentage / 100));
  const runtime = props.item.RunTimeTicks ?? 0;
  const pos = ud.PlaybackPositionTicks ?? 0;
  if (runtime > 0 && pos > 0) return Math.min(1, pos / runtime);
  return 0;
});

const directQuality = computed(() => itemQualityInfo(props.item));
const seriesQuality = ref<QualityInfo | null>(null);
const seriesChecked = ref(false);

function seriesLookupId(item: BaseItem): string | null {
  if (item.Type === 'Series') return item.Id || null;
  if (item.Type === 'Season' || item.Type === 'Episode') return item.SeriesId ?? null;
  return null;
}

const qualityLabel = computed(() => {
  if (!wantsQualityBadge(props.item)) return '';
  if (directQuality.value) return directQuality.value.label;
  if (seriesQuality.value) return seriesQuality.value.label;
  // Series resolution arrives asynchronously; avoid flashing SD before it
  // lands. Anything else video-like with unknown resolution is SD.
  const lookupId = seriesLookupId(props.item);
  if (lookupId && !seriesChecked.value) return '';
  return 'SD';
});

watch(
  () => [props.item.Id, props.item.Type, props.item.SeriesId] as const,
  async ([id, type]) => {
    seriesQuality.value = null;
    seriesChecked.value = false;
    if (directQuality.value) {
      seriesChecked.value = true;
      return;
    }
    const lookupId = type === 'Series' ? id : props.item.SeriesId ?? null;
    if (!lookupId) {
      seriesChecked.value = true;
      return;
    }
    const quality = await loadSeriesQuality(lookupId);
    if (props.item.Id === id) {
      seriesQuality.value = quality;
      seriesChecked.value = true;
    }
  },
  { immediate: true },
);

const subtitle = computed(() => props.subtitleOverride || itemSubtitle(props.item));

function open() {
  void router.push({ name: 'item', params: { id: props.item.Id } });
}
</script>

<template>
  <button
    class="media-card"
    type="button"
    :style="{ width: `${width}px` }"
    :title="item.Name ?? ''"
    :data-focus-key="`media-${item.Id}`"
    @click="open"
  >
    <div class="art" :class="{ wide: !poster }">
      <img v-if="art" :src="art" :alt="item.Name ?? ''" loading="lazy" decoding="async" />
      <div v-else class="placeholder">
        <Icon :name="item.Type === 'Audio' || item.Type === 'MusicAlbum' ? 'music' : item.Type === 'Series' ? 'tv' : 'film'" :size="28" />
      </div>
      <span v-if="qualityLabel" class="quality-badge">{{ qualityLabel }}</span>
      <span class="hover-play" aria-hidden="true" />
      <div v-if="progress && playedFraction > 0.02 && playedFraction < 0.995" class="resume">
        <div class="progress-track">
          <div class="progress-fill" :style="{ width: `${playedFraction * 100}%` }" />
        </div>
      </div>
    </div>
    <div class="caption">
      <span class="name">{{ item.Name ?? 'Без названия' }}</span>
      <span v-if="subtitle" class="sub">{{ subtitle }}</span>
    </div>
  </button>
</template>

<style scoped lang="scss">
.media-card {
  display: flex;
  flex-direction: column;
  gap: 8px;
  padding: 0;
  border: none;
  background: none;
  text-align: left;
  border-radius: 14px;
  flex: none;
  position: relative;
  transition: transform 0.28s var(--ease-out);
  animation: card-rise 0.5s var(--ease-out) backwards;
}
.media-card:nth-child(2) {
  animation-delay: 0.025s;
}
.media-card:nth-child(3) {
  animation-delay: 0.05s;
}
.media-card:nth-child(4) {
  animation-delay: 0.075s;
}
.media-card:nth-child(5) {
  animation-delay: 0.1s;
}
.media-card:nth-child(6) {
  animation-delay: 0.125s;
}
.media-card:nth-child(7) {
  animation-delay: 0.15s;
}
.media-card:nth-child(8) {
  animation-delay: 0.175s;
}
.media-card:nth-child(9) {
  animation-delay: 0.2s;
}
.media-card:nth-child(10) {
  animation-delay: 0.225s;
}
.media-card:hover {
  transform: translateY(-4px);
}
.media-card:active {
  transform: translateY(-1px) scale(0.985);
}
.art {
  position: relative;
  width: 100%;
  aspect-ratio: 2 / 3;
  border-radius: 14px;
  overflow: hidden;
  background: var(--bg-elev-2);
  border: 1px solid var(--border);
  transition: border-color 0.18s ease;
  isolation: isolate;
}
.art::before {
  content: '';
  position: absolute;
  inset: 0;
  z-index: 1;
  background: rgba(5, 6, 12, 0.16);
  opacity: 0.55;
  pointer-events: none;
  transition: opacity 0.18s ease;
}
.art::after {
  display: none;
}
.media-card:hover .art {
  border-color: var(--accent);
}
.media-card:hover .art::before {
  opacity: 1;
}
.art.wide {
  aspect-ratio: 16 / 9;
}
.art img {
  width: 100%;
  height: 100%;
  object-fit: cover;
  display: block;
  transition:
    transform 0.55s var(--ease-out),
    filter 0.4s ease;
}
.media-card:hover .art img {
  opacity: 0.92;
}
.placeholder {
  width: 100%;
  height: 100%;
  display: grid;
  place-items: center;
  color: var(--muted);
  background: var(--bg-elev-2);
}
.hover-play {
  position: absolute;
  left: 50%;
  top: 50%;
  z-index: 3;
  display: grid;
  place-items: center;
  width: 46px;
  height: 46px;
  margin: -23px 0 0 -23px;
  border-radius: 50%;
  background: #10131c;
  border: 1px solid rgba(255, 255, 255, 0.24);
  opacity: 0;
  transform: scale(0.68);
  transition:
    opacity 0.22s ease,
    transform 0.34s var(--ease-spring);
  pointer-events: none;
}
.hover-play::before {
  content: '';
  width: 0;
  height: 0;
  margin-left: 3px;
  border-top: 7px solid transparent;
  border-bottom: 7px solid transparent;
  border-left: 11px solid #fff;
}
.media-card:hover .hover-play {
  opacity: 1;
  transform: scale(1);
}
.resume {
  position: absolute;
  left: 8px;
  right: 8px;
  bottom: 8px;
  z-index: 2;
}
.resume .progress-track {
  background: rgba(255, 255, 255, 0.2);
}
.caption {
  display: flex;
  flex-direction: column;
  gap: 1px;
  min-width: 0;
}
.name {
  font-size: 13.5px;
  font-weight: 600;
  color: var(--text);
  overflow: hidden;
  display: -webkit-box;
  -webkit-line-clamp: 2;
  -webkit-box-orient: vertical;
  line-height: 1.3;
  transition: color 0.2s ease;
}
.media-card:hover .name {
  color: var(--accent-strong);
}
.sub {
  font-size: 12px;
  color: var(--muted);
  overflow: hidden;
  white-space: nowrap;
  text-overflow: ellipsis;
}

:global(html.platform-bigpicture .media-card .name) {
  font-size: 14.5px;
}
:global(html.platform-bigpicture .media-card .sub) {
  font-size: 12.5px;
}
:global(html.platform-bigpicture .media-card:focus-visible .art) {
  border-color: var(--accent);
}
:global(html.platform-bigpicture .media-card:focus-visible .hover-play) {
  opacity: 1;
  transform: scale(1);
}
</style>
