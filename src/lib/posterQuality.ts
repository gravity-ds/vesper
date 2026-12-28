/**
 * Poster quality badges (4K / Full HD / HD / SD) for lists that render cards
 * outside MediaCard (Home catalog, the library carousel, «Похожие»).
 *
 * Movies/episodes carry their own MediaSources; series (and seasons) have none
 * in list responses, so their best episode resolution is fetched once and
 * cached in quality.ts. A reactive revision counter re-renders the list when a
 * background lookup lands. Every video poster gets a badge: when the
 * resolution is unknown (e.g. an empty series folder) it falls back to SD.
 */
import { reactive } from 'vue';
import { cachedSeriesQuality, itemQualityInfo, loadSeriesQuality } from './quality';
import type { BaseItem } from './types';

const VIDEO_TYPES = new Set([
  'Movie',
  'Series',
  'Season',
  'Episode',
  'Video',
  'MusicVideo',
  'Clip',
  'Trailer',
]);

/** Only video posters carry a resolution badge; albums/artists/playlists don't. */
export function wantsQualityBadge(item: BaseItem | null | undefined): boolean {
  return !!item && VIDEO_TYPES.has(item.Type ?? '');
}

function seriesLookupId(item: BaseItem): string | null {
  if (item.Type === 'Series') return item.Id || null;
  if (item.Type === 'Season' || item.Type === 'Episode') return item.SeriesId ?? null;
  return null;
}

export function createPosterQuality(options: { deferMs?: number; fallbackSd?: boolean } = {}): {
  label: (item: BaseItem | null | undefined) => string;
} {
  const state = reactive({ rev: 0 });
  const pending = new Set<string>();
  const unknown = new Set<string>();
  const deferMs = Math.max(0, options.deferMs ?? 0);
  const fallbackSd = options.fallbackSd !== false;

  function lookup(seriesId: string): void {
    pending.add(seriesId);
    void loadSeriesQuality(seriesId)
      .then((quality) => {
        if (!quality) unknown.add(seriesId);
        state.rev += 1;
      })
      .catch(() => {
        unknown.add(seriesId);
        state.rev += 1;
      })
      .finally(() => {
        pending.delete(seriesId);
      });
  }

  function label(item: BaseItem | null | undefined): string {
    void state.rev;
    if (!item || !wantsQualityBadge(item)) return '';
    const direct = itemQualityInfo(item);
    if (direct) return direct.label;
    const seriesId = seriesLookupId(item);
    // Without a series id there is nothing to look up.
    if (!seriesId) return fallbackSd ? 'SD' : '';
    if (unknown.has(seriesId)) return 'SD';
    const cached = cachedSeriesQuality(seriesId);
    if (cached) return cached.label;
    if (!pending.has(seriesId)) {
      pending.add(seriesId);
      if (deferMs > 0) window.setTimeout(() => lookup(seriesId), deferMs);
      else lookup(seriesId);
    }
    return '';
  }

  return { label };
}
