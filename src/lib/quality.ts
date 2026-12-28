import { api } from './api';
import type { BaseItem, MediaSource, MediaStream, VideoResolution } from './types';

export interface QualityInfo {
  /** Short badge label: 8K, 4K, 2K, Full HD, HD, SD. */
  label: string;
  /** 1 = SD … 6 = 8K, used to pick the best stream among several. */
  rank: number;
  width: number;
  height: number;
}

/**
 * Maps a video stream resolution to a compact quality badge. Works from
 * width/long edge so letterboxed transfers (e.g. 3840×1608 or 1920×800)
 * still get the resolution class of their source.
 */
export function qualityFromResolution(
  width?: number | null,
  height?: number | null,
): QualityInfo | null {
  if (!width || !height || width <= 0 || height <= 0) return null;
  const long = Math.max(width, height);
  const short = Math.min(width, height);
  let label = 'SD';
  let rank = 1;
  if (long >= 7000) {
    label = '8K';
    rank = 6;
  } else if (long >= 3600 || short >= 1800) {
    label = '4K';
    rank = 5;
  } else if (long >= 2400 || short >= 1300) {
    label = '2K';
    rank = 4;
  } else if (long >= 1800 || short >= 1000) {
    label = 'Full HD';
    rank = 3;
  } else if (long >= 1200 || short >= 700) {
    label = 'HD';
    rank = 2;
  }
  return { label, rank, width, height };
}

function streamQuality(stream: MediaStream): QualityInfo | null {
  if (stream.Type && stream.Type !== 'Video') return null;
  return qualityFromResolution(stream.Width, stream.Height);
}

function bestQualityFromSources(sources?: MediaSource[] | null): QualityInfo | null {
  let best: QualityInfo | null = null;
  for (const source of sources ?? []) {
    for (const stream of source.MediaStreams ?? []) {
      const q = streamQuality(stream);
      if (!q) continue;
      if (
        !best ||
        q.rank > best.rank ||
        (q.rank === best.rank && q.width * q.height > best.width * best.height)
      ) {
        best = q;
      }
    }
  }
  return best;
}

/** Synchronous quality from the item's own MediaSources (movies/episodes). */
export function itemQualityInfo(item: BaseItem | null | undefined): QualityInfo | null {
  if (!item) return null;
  return bestQualityFromSources(item.MediaSources);
}

const seriesCache = new Map<string, QualityInfo | null>();
const seriesPending = new Map<string, Promise<QualityInfo | null>>();

/** Synchronous peek at the series-quality cache (null when not fetched yet). */
export function cachedSeriesQuality(seriesId: string | null | undefined): QualityInfo | null {
  if (!seriesId) return null;
  return seriesCache.get(seriesId) ?? null;
}

/**
 * Series items carry no MediaSources in Jellyfin; ask the backend to inspect
 * the first playable episodes and cache the result per series id.
 */
export function loadSeriesQuality(seriesId: string): Promise<QualityInfo | null> {
  if (seriesCache.has(seriesId)) return Promise.resolve(seriesCache.get(seriesId) ?? null);
  const pending = seriesPending.get(seriesId);
  if (pending) return pending;
  const request = api
    .seriesQuality(seriesId)
    .then((res: VideoResolution | null) => {
      const q = res ? qualityFromResolution(res.width, res.height) : null;
      seriesCache.set(seriesId, q);
      return q;
    })
    .catch(() => null)
    .finally(() => {
      seriesPending.delete(seriesId);
    });
  seriesPending.set(seriesId, request);
  return request;
}
