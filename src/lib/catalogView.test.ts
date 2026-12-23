import { beforeEach, describe, expect, it, vi } from 'vitest';

describe('catalog layout preference', () => {
  beforeEach(() => {
    localStorage.clear();
    vi.resetModules();
  });

  it('defaults to the one-row carousel and persists a switch to grid', async () => {
    const mod = await import('./catalogView');
    expect(mod.catalogPrefs.layout).toBe('carousel');

    mod.setCatalogLayout('grid');
    expect(mod.catalogPrefs.layout).toBe('grid');
    expect(localStorage.getItem('vesper.catalog.v1')).toBe('grid');

    vi.resetModules();
    const reloaded = await import('./catalogView');
    expect(reloaded.catalogPrefs.layout).toBe('grid');
  });

  it('falls back to the carousel for unknown stored values', async () => {
    localStorage.setItem('vesper.catalog.v1', 'bogus');
    vi.resetModules();
    const mod = await import('./catalogView');
    expect(mod.catalogPrefs.layout).toBe('carousel');
  });
});
