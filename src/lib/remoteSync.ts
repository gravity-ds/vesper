import type { BaseItem, QueueItem } from './types';

/** Jellyfin item types that should not be treated as video for remote sync. */
export function isAudioItemType(type?: string | null): boolean {
  return type === 'Audio' || type === 'MusicAlbum' || type === 'Book';
}

export type VideoSyncMode = 'seek-remote' | 'play-remote' | 'play-local' | 'unavailable';

/**
 * Decides how to synchronize video playback between the local player and a
 * selected remote session:
 * - `seek-remote`: both play the same item — align the remote position/state.
 * - `play-remote`: local video is playing something else — start it on the remote.
 * - `play-local`: remote has video, local does not — start it locally at the same position.
 */
export function resolveVideoSyncMode(input: {
  localVideo: Pick<QueueItem, 'itemId'> | null;
  remoteVideo: Pick<BaseItem, 'Id'> | null;
  isSelf: boolean;
}): VideoSyncMode {
  if (input.isSelf) return 'unavailable';
  if (input.localVideo) {
    if (input.remoteVideo && input.remoteVideo.Id === input.localVideo.itemId) {
      return 'seek-remote';
    }
    return 'play-remote';
  }
  if (input.remoteVideo) return 'play-local';
  return 'unavailable';
}
