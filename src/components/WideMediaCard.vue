<script setup lang="ts">
import { computed, ref, watch } from 'vue';
import { useRouter } from 'vue-router';
import Icon from '@/components/Icon.vue';
import { itemSubtitle, landscapeUrl, posterUrl } from '@/lib/format';
import { itemQualityInfo, loadSeriesQuality, type QualityInfo } from '@/lib/quality';
import type { BaseItem } from '@/lib/types';

const props = withDefaults(
  defineProps<{
    item: BaseItem;
    width?: number;
    progress?: boolean;
  }>(),
  { width: 320, progress: true },
);

const router = useRouter();

const wideArt = computed(() => landscapeUrl(props.item, 720));

const posterArt = computed(() => posterUrl(props.item, 480));

const art = computed(() => wideArt.value || posterArt.value);
const isFallback = computed(() => !wideArt.value && Boolean(posterArt.value));

const displayTitle = computed(() => {
  const item = props.item;
  if (item.Type === 'Episode' && item.SeriesName) return item.SeriesName;
  return item.Name ?? 'Без названия';
});

const subtitle = computed(() => {
  const item = props.item;
  if (item.Type === 'Episode') {
    if (item.ParentIndexNumber != null && item.IndexNumber != null) {
      return `S${item.ParentIndexNumber}:E${item.IndexNumber}`;
    }
    return item.SeriesName ?? itemSubtitle(item);
  }
  return itemSubtitle(item);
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
const qualityLabel = computed(() => directQuality.value?.label || seriesQuality.value?.label || '');

watch(
  () => [props.item.Id, props.item.Type] as const,
  async ([id, type]) => {
    seriesQuality.value = null;
    if (type !== 'Series' || directQuality.value) return;
    const quality = await loadSeriesQuality(id);
    if (props.item.Id === id) seriesQuality.value = quality;
  },
  { immediate: true },
);

function open(): void {
  void router.push({ name: 'item', params: { id: props.item.Id } });
}
</script>

<template>
  <button
    class="wide-card"
    :class="{ 'poster-fallback': isFallback }"
    type="button"
    :style="{ width: `${width}px` }"
    :title="displayTitle"
    :data-focus-key="`wide-${item.Id}`"
    @click="open"
  >
    <img v-if="art" class="wide-img" :src="art" alt="" loading="lazy" decoding="async" />
    <span v-if="isFallback && art" class="wide-pin">
      <img :src="art" alt="" loading="lazy" decoding="async" />
    </span>
    <span v-else-if="!art" class="wide-placeholder">
      <Icon :name="item.Type === 'Audio' ? 'music' : 'film'" :size="26" />
    </span>

    <span class="wide-shade" aria-hidden="true" />
    <span v-if="qualityLabel" class="wide-quality">{{ qualityLabel }}</span>

    <span class="wide-hover-play" aria-hidden="true">
      <Icon name="play" :size="20" />
    </span>

    <span class="wide-info">
      <span class="wide-title">{{ displayTitle }}</span>
      <span v-if="subtitle" class="wide-sub">{{ subtitle }}</span>
    </span>

    <span
      v-if="progress && playedFraction > 0.02 && playedFraction < 0.995"
      class="wide-progress"
      aria-hidden="true"
    >
      <i :style="{ width: `${playedFraction * 100}%` }" />
    </span>
  </button>
</template>

<style scoped lang="scss">
.wide-card {
  position: relative;
  flex: none;
  aspect-ratio: 16 / 9;
  padding: 0;
  border-radius: 16px;
  overflow: hidden;
  border: 1px solid rgba(255, 255, 255, 0.1);
  background: #10131c;
  text-align: left;
  color: #fff;
  isolation: isolate;
  transition: border-color 0.18s ease;
}
.wide-card:hover {
  border-color: var(--accent);
}
.wide-card:active {
  border-color: var(--accent-strong);
}
.wide-img {
  position: absolute;
  inset: 0;
  width: 100%;
  height: 100%;
  object-fit: cover;
  display: block;
  transition:
    transform 0.55s var(--ease-out),
    filter 0.35s ease;
}
.wide-card.poster-fallback .wide-img {
  object-fit: cover;
}
.wide-card:hover .wide-img {
  transform: scale(1.055);
}
.wide-card.poster-fallback:hover .wide-img {
  transform: scale(1.24);
}
.wide-placeholder {
  position: absolute;
  inset: 0;
  display: grid;
  place-items: center;
  color: rgba(255, 255, 255, 0.35);
  background: var(--bg-elev-2);
}
.wide-pin {
  position: absolute;
  left: 14px;
  top: 14px;
  width: 30%;
  max-width: 82px;
  aspect-ratio: 2 / 3;
  border-radius: 9px;
  overflow: hidden;
  border: 1px solid rgba(255, 255, 255, 0.16);
  z-index: 2;
}
.wide-pin img {
  width: 100%;
  height: 100%;
  object-fit: cover;
  display: block;
}
.wide-shade {
  position: absolute;
  inset: 0;
  z-index: 1;
  pointer-events: none;
  background: rgba(4, 6, 11, 0.42);
}
.wide-quality {
  position: absolute;
  top: 12px;
  right: 12px;
  z-index: 3;
  padding: 3px 7px;
  border-radius: 7px;
  border: 1px solid rgba(255, 255, 255, 0.16);
  background: #10131c;
  color: #fff;
  font-size: 10px;
  font-weight: 800;
  line-height: 1.35;
  letter-spacing: 0.03em;
  white-space: nowrap;
}
.wide-hover-play {
  position: absolute;
  left: 50%;
  top: 44%;
  z-index: 3;
  display: grid;
  place-items: center;
  width: 48px;
  height: 48px;
  margin: -24px 0 0 -24px;
  padding-left: 2px;
  border-radius: 50%;
  border: 1px solid rgba(255, 255, 255, 0.26);
  background: #10131c;
  color: #fff;
  opacity: 0;
  transition:
    opacity 0.16s ease,
    background-color 0.16s ease,
    color 0.16s ease;
  pointer-events: none;
}
.wide-card:hover .wide-hover-play {
  opacity: 1;
}
.wide-card:hover .wide-hover-play {
  background: rgba(245, 197, 24, 0.92);
  border-color: transparent;
  color: #0a0b0f;
}
.wide-info {
  position: absolute;
  left: 14px;
  right: 14px;
  bottom: 12px;
  z-index: 2;
  display: flex;
  flex-direction: column;
  gap: 1px;
  min-width: 0;
}
.wide-card.poster-fallback .wide-info {
  left: calc(30% + 26px);
}
.wide-title {
  font-size: 15px;
  font-weight: 650;
  line-height: 1.3;
  color: #fff;
  overflow: hidden;
  display: -webkit-box;
  -webkit-line-clamp: 2;
  -webkit-box-orient: vertical;
}
.wide-sub {
  font-size: 12px;
  color: rgba(255, 255, 255, 0.62);
  overflow: hidden;
  white-space: nowrap;
  text-overflow: ellipsis;
}
.wide-progress {
  position: absolute;
  left: 0;
  right: 0;
  bottom: 0;
  height: 3px;
  z-index: 3;
  background: rgba(255, 255, 255, 0.18);
  overflow: hidden;
}
.wide-progress i {
  display: block;
  height: 100%;
  border-radius: 0 999px 999px 0;
  background: #f5c518;
}
</style>
