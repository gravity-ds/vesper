/**
 * Catalog (library) presentation preference for Big Picture: a classic
 * multi-row poster grid or a single-row carousel of large posters with the
 * Steam-style sliding info panel. Persisted per device in localStorage.
 */
import { reactive } from 'vue';

export type CatalogLayout = 'grid' | 'carousel';

const STORAGE_KEY = 'vesper.catalog.v1';

function loadLayout(): CatalogLayout {
  try {
    const raw = localStorage.getItem(STORAGE_KEY);
    if (raw === 'grid' || raw === 'carousel') return raw;
  } catch {
    /* ignore storage errors */
  }
  return 'carousel';
}

export const catalogPrefs = reactive<{ layout: CatalogLayout }>({
  layout: loadLayout(),
});

export function setCatalogLayout(layout: CatalogLayout): void {
  catalogPrefs.layout = layout;
  try {
    localStorage.setItem(STORAGE_KEY, layout);
  } catch {
    /* ignore */
  }
}
