import { describe, expect, it } from 'vitest';
import { isAudioItemType, resolveVideoSyncMode } from './remoteSync';

describe('remote video sync helpers', () => {
  it('classifies audio-only Jellyfin item types', () => {
    expect(isAudioItemType('Audio')).toBe(true);
    expect(isAudioItemType('MusicAlbum')).toBe(true);
    expect(isAudioItemType('Book')).toBe(true);
    expect(isAudioItemType('Movie')).toBe(false);
    expect(isAudioItemType('Episode')).toBe(false);
    expect(isAudioItemType(null)).toBe(false);
  });

  it('aligns the remote when both sides play the same item', () => {
    expect(
      resolveVideoSyncMode({
        localVideo: { itemId: 'movie-1' },
        remoteVideo: { Id: 'movie-1' },
        isSelf: false,
      }),
    ).toBe('seek-remote');
  });

  it('starts the local video on a remote device playing something else', () => {
    expect(
      resolveVideoSyncMode({
        localVideo: { itemId: 'movie-1' },
        remoteVideo: { Id: 'movie-2' },
        isSelf: false,
      }),
    ).toBe('play-remote');
    expect(
      resolveVideoSyncMode({
        localVideo: { itemId: 'movie-1' },
        remoteVideo: null,
        isSelf: false,
      }),
    ).toBe('play-remote');
  });

  it('starts remote video locally when only the remote is playing', () => {
    expect(
      resolveVideoSyncMode({
        localVideo: null,
        remoteVideo: { Id: 'movie-2' },
        isSelf: false,
      }),
    ).toBe('play-local');
  });

  it('never syncs a device with itself or without video', () => {
    expect(
      resolveVideoSyncMode({
        localVideo: { itemId: 'movie-1' },
        remoteVideo: { Id: 'movie-1' },
        isSelf: true,
      }),
    ).toBe('unavailable');
    expect(
      resolveVideoSyncMode({
        localVideo: null,
        remoteVideo: null,
        isSelf: false,
      }),
    ).toBe('unavailable');
  });
});
