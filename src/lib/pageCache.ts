/**
 * In-memory page caches so returning to a screen paints instantly from the
 * last visit (cached artwork + data) and revalidates quietly in background.
 * Big Picture should never flash a skeleton for a page that was just seen.
 */
import type { BaseItem, HomeData } from './types';

export const homeCache: { data: HomeData | null } = { data: null };

export interface LibraryCacheEntry {
  items: BaseItem[];
  total: number;
  scrollTop: number;
  /** Expanded card of the carousel, restored when coming back to the shelf. */
  activeId?: string | null;
  /** Vertical scroll of the poster grid (separate from the carousel offset). */
  gridScrollTop?: number;
}

const MAX_LIBRARY_ENTRIES = 16;
export const libraryCache = new Map<string, LibraryCacheEntry>();

export function saveLibraryCache(key: string, items: BaseItem[], total: number): void {
  const prev = libraryCache.get(key);
  libraryCache.delete(key);
  libraryCache.set(key, {
    items,
    total,
    scrollTop: prev?.scrollTop ?? 0,
    activeId: prev?.activeId ?? items[0]?.Id ?? null,
    gridScrollTop: prev?.gridScrollTop ?? 0,
  });
  while (libraryCache.size > MAX_LIBRARY_ENTRIES) {
    const oldest = libraryCache.keys().next().value;
    if (oldest === undefined) break;
    libraryCache.delete(oldest);
  }
}

export interface SearchCacheEntry {
  term: string;
  items: BaseItem[];
  total: number;
  searched: boolean;
  scrollTop: number;
}
export const searchCache: SearchCacheEntry = {
  term: '',
  items: [],
  total: 0,
  searched: false,
  scrollTop: 0,
};

export interface ItemCacheEntry {
  item: BaseItem;
  seasons: BaseItem[];
  episodes: BaseItem[];
  tracks: BaseItem[];
  similar: BaseItem[];
  similarLoaded: boolean;
  selectedSeasonId: string | null;
  tvTab: string;
}

const MAX_ITEM_ENTRIES = 10;
export const itemCache = new Map<string, ItemCacheEntry>();

export function saveItemCache(id: string, entry: ItemCacheEntry): void {
  itemCache.delete(id);
  itemCache.set(id, entry);
  while (itemCache.size > MAX_ITEM_ENTRIES) {
    const oldest = itemCache.keys().next().value;
    if (oldest === undefined) break;
    itemCache.delete(oldest);
  }
}
