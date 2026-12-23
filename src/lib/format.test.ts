import { describe, expect, it } from 'vitest';
import {
  artistLine,
  backdropUrl,
  canPlayDirectly,
  formatBytes,
  formatEta,
  formatSpeed,
  formatTicks,
  heroArtwork,
  imageUrl,
  itemSubtitle,
  landscapeUrl,
  posterUrl,
  setImagePlatform,
  userImageUrl,
} from './format';
import type { BaseItem } from './types';

describe('format helpers', () => {
  it('formats Jellyfin ticks', () => {
    expect(formatTicks(0)).toBe('0:00');
    expect(formatTicks(65 * 10_000_000)).toBe('1:05');
    expect(formatTicks(3_723 * 10_000_000)).toBe('1:02:03');
  });

  it('builds vesperimg URLs per platform', () => {
    setImagePlatform('macos');
    expect(imageUrl('abc', 'Primary', { tag: 'T1', max: 300 })).toBe(
      'vesperimg://localhost/image/abc/Primary?tag=T1&max=300',
    );
    expect(userImageUrl('u1', { tag: 'U1', max: 160 })).toBe(
      'vesperimg://localhost/image/user/u1/Primary?tag=U1&max=160',
    );
    setImagePlatform('android');
    expect(imageUrl('abc', 'Backdrop', { index: 1 })).toBe(
      'http://vesperimg.localhost/image/abc/Backdrop?index=1',
    );
    expect(userImageUrl('u1')).toBe('http://vesperimg.localhost/image/user/u1/Primary');
    expect(imageUrl(null, 'Primary')).toBe('');
    expect(userImageUrl(null)).toBe('');
    setImagePlatform('macos');
  });

  it('formats sizes, speeds and ETA', () => {
    expect(formatBytes(0)).toBe('0 Б');
    expect(formatBytes(1536)).toBe('1.5 КБ');
    expect(formatSpeed(2 * 1024 * 1024)).toBe('2.0 МБ/с');
    expect(formatEta(3725)).toBe('1 ч 2 мин');
    expect(formatEta(-1)).toBe('—');
  });

  it('picks poster, landscape and hero artwork by item shape', () => {
    setImagePlatform('macos');
    const episode: BaseItem = {
      Id: 'ep1',
      Type: 'Episode',
      SeriesId: 's1',
      SeriesPrimaryImageTag: 'SP',
      PrimaryImageAspectRatio: 2.4,
      ImageTags: { Primary: 'EP' },
      ParentBackdropImageTags: ['PB'],
      ParentBackdropItemId: 's1',
    };
    expect(posterUrl(episode, 420)).toBe('vesperimg://localhost/image/s1/Primary?tag=SP&max=420');
    expect(backdropUrl(episode, 1800)).toBe(
      'vesperimg://localhost/image/s1/Backdrop?tag=PB&max=1800',
    );
    expect(heroArtwork(episode, 2200, { seriesStandIn: true })).toEqual({
      url: 'vesperimg://localhost/image/s1/Backdrop?tag=PB&max=2200',
      portrait: false,
    });

    const bareEpisode: BaseItem = {
      Id: 'ep2',
      Type: 'Episode',
      SeriesId: 's2',
      SeriesPrimaryImageTag: 'SP2',
      PrimaryImageAspectRatio: 2.4,
      ImageTags: { Primary: 'EP2' },
    };
    // Home hero (resume stands for series) prefers the series poster over the episode still.
    expect(heroArtwork(bareEpisode, 2200, { seriesStandIn: true })).toEqual({
      url: 'vesperimg://localhost/image/s2/Primary?tag=SP2&max=2200',
      portrait: true,
    });
    // The episode page itself can still use its own landscape still.
    expect(heroArtwork(bareEpisode, 1800)).toEqual({
      url: 'vesperimg://localhost/image/ep2/Primary?tag=EP2&max=1800',
      portrait: false,
    });

    const posterOnly: BaseItem = {
      Id: 'm1',
      Type: 'Movie',
      PrimaryImageAspectRatio: 0.67,
      ImageTags: { Primary: 'P1' },
    };
    expect(heroArtwork(posterOnly, 1800)).toEqual({
      url: 'vesperimg://localhost/image/m1/Primary?tag=P1&max=1800',
      portrait: true,
    });
    expect(landscapeUrl(posterOnly, 720)).toBe('');

    const withThumb: BaseItem = {
      Id: 's3',
      Type: 'Series',
      PrimaryImageAspectRatio: 0.67,
      ImageTags: { Primary: 'P3', Thumb: 'T3' },
    };
    expect(landscapeUrl(withThumb, 720)).toBe(
      'vesperimg://localhost/image/s3/Thumb?tag=T3&max=720',
    );
    expect(heroArtwork(withThumb, 1800)).toEqual({
      url: 'vesperimg://localhost/image/s3/Thumb?tag=T3&max=1800',
      portrait: false,
    });
  });

  it('derives artist lines and subtitles', () => {
    const audio: BaseItem = {
      Id: '1',
      Type: 'Audio',
      Name: 'Track',
      Artists: ['Artist A', 'Artist B'],
      RunTimeTicks: 180 * 10_000_000,
    };
    expect(artistLine(audio)).toBe('Artist A, Artist B');
    expect(itemSubtitle(audio)).toBe('Artist A, Artist B');

    const episode: BaseItem = {
      Id: '2',
      Type: 'Episode',
      Name: 'Pilot',
      SeriesName: 'Show',
      ParentIndexNumber: 1,
      IndexNumber: 2,
    };
    expect(itemSubtitle(episode)).toBe('Show · S1:E2');

    expect(canPlayDirectly(audio)).toBe(true);
    expect(canPlayDirectly(episode)).toBe(true);
    expect(canPlayDirectly({ Id: '3', Type: 'Series' })).toBe(false);
    expect(canPlayDirectly(null)).toBe(false);
  });
});
