import { describe, expect, it } from 'vitest';
import { createPosterQuality, wantsQualityBadge } from './posterQuality';
import { itemQualityInfo, qualityFromResolution } from './quality';
import type { BaseItem } from './types';

describe('video quality badges', () => {
  it('classifies resolutions into compact labels', () => {
    expect(qualityFromResolution(7680, 4320)?.label).toBe('8K');
    expect(qualityFromResolution(3840, 2160)?.label).toBe('4K');
    expect(qualityFromResolution(3840, 1608)?.label).toBe('4K'); // scope 4K
    expect(qualityFromResolution(3440, 1440)?.label).toBe('2K');
    expect(qualityFromResolution(2560, 1440)?.label).toBe('2K');
    expect(qualityFromResolution(1920, 1080)?.label).toBe('Full HD');
    expect(qualityFromResolution(1920, 800)?.label).toBe('Full HD'); // scope 1080p
    expect(qualityFromResolution(1424, 1072)?.label).toBe('Full HD'); // 4:3 1080-class
    expect(qualityFromResolution(1280, 720)?.label).toBe('HD');
    expect(qualityFromResolution(1280, 544)?.label).toBe('HD');
    expect(qualityFromResolution(720, 480)?.label).toBe('SD');
    expect(qualityFromResolution(640, 360)?.label).toBe('SD');
    expect(qualityFromResolution(null, 1080)).toBeNull();
    expect(qualityFromResolution(0, 1080)).toBeNull();
  });

  it('picks the best video stream of an item', () => {
    const item: BaseItem = {
      Id: 'movie',
      Type: 'Movie',
      MediaSources: [
        {
          Id: 'sd',
          MediaStreams: [
            { Index: 0, Type: 'Audio' },
            { Index: 1, Type: 'Video', Width: 720, Height: 480 },
          ],
        },
        {
          Id: 'uhd',
          MediaStreams: [{ Index: 1, Type: 'Video', Width: 3840, Height: 1608 }],
        },
      ],
    };
    expect(itemQualityInfo(item)?.label).toBe('4K');
    expect(itemQualityInfo({ Id: 'series', Type: 'Series' })).toBeNull();
  });

  it('labels every video poster and skips music artwork', async () => {
    expect(wantsQualityBadge({ Id: 'm', Type: 'Movie' })).toBe(true);
    expect(wantsQualityBadge({ Id: 's', Type: 'Series' })).toBe(true);
    expect(wantsQualityBadge({ Id: 'a', Type: 'MusicAlbum' })).toBe(false);
    expect(wantsQualityBadge({ Id: 't', Type: 'Audio' })).toBe(false);

    const quality = createPosterQuality();
    expect(
      quality.label({
        Id: 'movie-4k',
        Type: 'Movie',
        MediaSources: [
          {
            Id: 'src',
            MediaStreams: [{ Index: 1, Type: 'Video', Width: 3840, Height: 2160 }],
          },
        ],
      }),
    ).toBe('4K');
    // Video-type items without a known resolution still get a badge.
    expect(quality.label({ Id: 'movie-empty', Type: 'Movie' })).toBe('SD');
    expect(quality.label({ Id: 'album', Type: 'MusicAlbum' })).toBe('');

    // A series has no MediaSources in list responses; until the episode
    // resolution resolves it stays blank (no SD flicker), then falls back.
    expect(quality.label({ Id: 'series-unknown', Type: 'Series' })).toBe('');
    await new Promise((resolve) => setTimeout(resolve, 0));
    expect(quality.label({ Id: 'series-unknown', Type: 'Series' })).toBe('SD');
  });
});
