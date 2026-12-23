import type { BaseItem } from './types';

export const TICKS_PER_SECOND = 10_000_000;

let windowsOrAndroid = false;

export function setImagePlatform(platform: string): void {
  windowsOrAndroid = platform === 'windows' || platform === 'android';
}

interface ImageUrlOptions {
  tag?: string | null;
  max?: number;
  index?: number;
  quality?: number;
}

function imageProtocolUrl(path: string): string {
  return windowsOrAndroid
    ? `http://vesperimg.localhost/${path}`
    : `vesperimg://localhost/${path}`;
}

function imageQuery(options: ImageUrlOptions): string {
  const params = new URLSearchParams();
  if (options.tag) params.set('tag', options.tag);
  if (options.max) params.set('max', String(options.max));
  if (options.index) params.set('index', String(options.index));
  if (options.quality) params.set('quality', String(options.quality));
  const query = params.toString();
  return query ? `?${query}` : '';
}

/** URL of an image served by the Rust `vesperimg` protocol (auth + disk cache). */
export function imageUrl(
  itemId: string | null | undefined,
  imageType: string,
  options: ImageUrlOptions = {},
): string {
  if (!itemId) return '';
  const path = `image/${encodeURIComponent(itemId)}/${encodeURIComponent(imageType)}${imageQuery(options)}`;
  return imageProtocolUrl(path);
}

/** URL of a Jellyfin user avatar (`/Users/{userId}/Images/Primary`). */
export function userImageUrl(
  userId: string | null | undefined,
  options: ImageUrlOptions = {},
  imageType = 'Primary',
): string {
  if (!userId) return '';
  const path = `image/user/${encodeURIComponent(userId)}/${encodeURIComponent(imageType)}${imageQuery(options)}`;
  return imageProtocolUrl(path);
}

/**
 * Portrait poster for cards. Episodes and seasons stand for their series and
 * use the series poster instead of their own landscape still.
 */
export function posterUrl(item: BaseItem | null | undefined, max = 400): string {
  if (!item) return '';
  if (
    (item.Type === 'Episode' || item.Type === 'Season') &&
    item.SeriesId &&
    item.SeriesPrimaryImageTag
  ) {
    return imageUrl(item.SeriesId, 'Primary', { tag: item.SeriesPrimaryImageTag, max });
  }
  const tag = item.ImageTags?.Primary;
  if (!tag) return '';
  return imageUrl(item.Id, 'Primary', { tag, max });
}

/** Real backdrop artwork only (no poster/still fallback). */
export function backdropUrl(item: BaseItem | null | undefined, max = 1600): string {
  if (!item) return '';
  const tag = item.BackdropImageTags?.[0];
  if (tag) return imageUrl(item.Id, 'Backdrop', { tag, max, index: 0 });
  const parentTag = item.ParentBackdropImageTags?.[0];
  if (parentTag && item.ParentBackdropItemId) {
    return imageUrl(item.ParentBackdropItemId, 'Backdrop', { tag: parentTag, max, index: 0 });
  }
  return '';
}

/**
 * Landscape artwork for 16:9 surfaces: backdrop (own or parent series),
 * then a Jellyfin thumbnail. Never a portrait poster.
 */
export function landscapeUrl(item: BaseItem | null | undefined, max = 1600): string {
  const backdrop = backdropUrl(item, max);
  if (backdrop) return backdrop;
  const thumb = item?.ImageTags?.Thumb;
  if (thumb && item) return imageUrl(item.Id, 'Thumb', { tag: thumb, max });
  return '';
}

function primaryIsLandscape(item: BaseItem): boolean {
  const ratio = item.PrimaryImageAspectRatio;
  if (typeof ratio === 'number' && Number.isFinite(ratio) && ratio > 0) return ratio >= 1.2;
  // Without dimensions: episode stills are landscape, movie/series artwork is a poster.
  return item.Type === 'Episode' || item.Type === 'Video' || item.Type === 'MusicVideo';
}

export interface HeroArtwork {
  url: string;
  /** The URL is a portrait poster with no landscape artwork available. */
  portrait: boolean;
}

/**
 * Picks full-bleed hero artwork. `seriesStandIn` is for surfaces where an
 * episode represents its series (home hero): series artwork wins over an
 * episode's auto-generated still.
 */
export function heroArtwork(
  item: BaseItem | null | undefined,
  max = 1800,
  options: { seriesStandIn?: boolean } = {},
): HeroArtwork {
  if (!item) return { url: '', portrait: false };
  const ownBackdrop = item.BackdropImageTags?.[0];
  if (ownBackdrop) {
    return { url: imageUrl(item.Id, 'Backdrop', { tag: ownBackdrop, max, index: 0 }), portrait: false };
  }
  const parentBackdrop = item.ParentBackdropImageTags?.[0];
  if (parentBackdrop && item.ParentBackdropItemId) {
    return {
      url: imageUrl(item.ParentBackdropItemId, 'Backdrop', { tag: parentBackdrop, max, index: 0 }),
      portrait: false,
    };
  }
  if (options.seriesStandIn && (item.Type === 'Episode' || item.Type === 'Season')) {
    const seriesPoster = posterUrl(item, max);
    if (seriesPoster) return { url: seriesPoster, portrait: true };
  }
  const thumb = item.ImageTags?.Thumb;
  if (thumb) return { url: imageUrl(item.Id, 'Thumb', { tag: thumb, max }), portrait: false };
  const primary = item.ImageTags?.Primary;
  if (primary && primaryIsLandscape(item)) {
    return { url: imageUrl(item.Id, 'Primary', { tag: primary, max }), portrait: false };
  }
  const poster = posterUrl(item, max);
  if (poster) return { url: poster, portrait: true };
  if (primary) return { url: imageUrl(item.Id, 'Primary', { tag: primary, max }), portrait: true };
  return { url: '', portrait: false };
}

export function formatTicks(ticks: number | null | undefined): string {
  if (!ticks || ticks <= 0) return '0:00';
  const total = Math.floor(ticks / TICKS_PER_SECOND);
  const h = Math.floor(total / 3600);
  const m = Math.floor((total % 3600) / 60);
  const s = total % 60;
  if (h > 0) return `${h}:${String(m).padStart(2, '0')}:${String(s).padStart(2, '0')}`;
  return `${m}:${String(s).padStart(2, '0')}`;
}

export function formatRuntime(ticks: number | null | undefined): string {
  if (!ticks || ticks <= 0) return '';
  const minutes = Math.round(ticks / TICKS_PER_SECOND / 60);
  if (minutes < 60) return `${minutes} мин`;
  const h = Math.floor(minutes / 60);
  const m = minutes % 60;
  return m > 0 ? `${h} ч ${m} мин` : `${h} ч`;
}

export function formatBytes(bytes: number | null | undefined): string {
  if (!bytes || bytes <= 0) return '0 Б';
  const units = ['Б', 'КБ', 'МБ', 'ГБ', 'ТБ'];
  let value = bytes;
  let unit = 0;
  while (value >= 1024 && unit < units.length - 1) {
    value /= 1024;
    unit += 1;
  }
  return `${value.toFixed(value >= 100 || unit === 0 ? 0 : 1)} ${units[unit]}`;
}

export function formatSpeed(bytesPerSecond: number | null | undefined): string {
  if (!bytesPerSecond || bytesPerSecond <= 0) return '—';
  return `${formatBytes(bytesPerSecond)}/с`;
}

export function formatEta(seconds: number | null | undefined): string {
  if (seconds == null || seconds < 0 || seconds >= 8640000) return '—';
  const total = Math.floor(seconds);
  const h = Math.floor(total / 3600);
  const m = Math.floor((total % 3600) / 60);
  const s = total % 60;
  if (h > 0) return `${h} ч ${m} мин`;
  if (m > 0) return `${m} мин ${s} с`;
  return `${s} с`;
}

export function itemMeta(item: BaseItem): string {
  const parts: string[] = [];
  if (item.Type === 'Episode' || item.Type === 'Season') {
    if (item.SeriesName) parts.push(item.SeriesName);
    if (item.ParentIndexNumber != null && item.IndexNumber != null) {
      parts.push(`S${item.ParentIndexNumber}:E${item.IndexNumber}`);
    }
  } else if (item.Type === 'Audio' || item.Type === 'MusicAlbum') {
    const artist = artistLine(item);
    if (artist) parts.push(artist);
  } else if (item.ProductionYear) {
    parts.push(String(item.ProductionYear));
  }
  if (item.Type === 'Series' && item.ProductionYear) parts.unshift(String(item.ProductionYear));
  return parts.join(' · ');
}

export function artistLine(item: BaseItem): string {
  const artists = (item.Artists ?? []).filter((a) => a && a.trim());
  if (artists.length) return artists.join(', ');
  const albumArtists = (item.AlbumArtistNames ?? []).filter((a) => a && a.trim());
  if (albumArtists.length) return albumArtists.join(', ');
  return item.AlbumArtist ?? '';
}

export function itemSubtitle(item: BaseItem): string {
  if (item.Type === 'Episode' || item.Type === 'Season') {
    const parts: string[] = [];
    if (item.SeriesName) parts.push(item.SeriesName);
    if (item.ParentIndexNumber != null && item.IndexNumber != null) {
      parts.push(`S${item.ParentIndexNumber}:E${item.IndexNumber}`);
    }
    return parts.join(' · ');
  }
  if (item.Type === 'Audio') return artistLine(item) || item.Album || '';
  if (item.Type === 'MusicAlbum') return artistLine(item);
  if (item.ProductionYear) return String(item.ProductionYear);
  return '';
}

export function itemTypeLabel(item: BaseItem): string {
  switch (item.Type) {
    case 'Movie':
      return 'Фильм';
    case 'Series':
      return 'Сериал';
    case 'Episode':
      return 'Эпизод';
    case 'Season':
      return 'Сезон';
    case 'Audio':
      return 'Трек';
    case 'MusicAlbum':
      return 'Альбом';
    case 'MusicArtist':
      return 'Исполнитель';
    case 'BoxSet':
      return 'Коллекция';
    case 'Playlist':
      return 'Плейлист';
    case 'Video':
      return 'Видео';
    default:
      return item.Type ?? '';
  }
}

export function canPlayDirectly(item: BaseItem | null | undefined): boolean {
  if (!item) return false;
  return ['Movie', 'Episode', 'Video', 'MusicVideo', 'Audio', 'MusicAlbum'].includes(item.Type ?? '');
}
