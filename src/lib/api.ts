import { invoke } from '@tauri-apps/api/core';
import type {
  AppInfo,
  AudioLevelingMode,
  BaseItem,
  CacheInfo,
  DiscoveryResult,
  HomeData,
  ItemsResult,
  LibraryQuery,
  PlayerMetrics,
  PlayerSnapshot,
  QbAddResult,
  QbCategory,
  QbConfig,
  QbConfigView,
  QbConnectionInfo,
  QbTorrent,
  RelayStatus,
  RemoteCommand,
  RemoteOverview,
  RepeatMode,
  RutrackerConfig,
  RutrackerConfigView,
  RutrackerGrabResult,
  RutrackerRelease,
  RutrackerSearchResponse,
  RutrackerStatus,
  RutrackerTrackingAddOptions,
  RutrackerTrackingCheckResult,
  RutrackerTrackingGrabResult,
  RutrackerTrackingSnapshot,
  ServerProbe,
  ServerView,
  SyncPlaySnapshot,
  VideoResolution,
  VideoScalingMode,
} from './types';

export function invokeApi<T>(command: string, args?: Record<string, unknown>): Promise<T> {
  return invoke<T>(command, args);
}

export const api = {
  appInfo: () => invokeApi<AppInfo>('app_info'),
  setDeviceName: (name: string) => invokeApi<AppInfo>('set_device_name', { name }),

  probeServer: (url: string) => invokeApi<ServerProbe>('probe_server', { url }),
  discoverServers: () => invokeApi<DiscoveryResult>('discover_servers'),
  listServers: () => invokeApi<ServerView[]>('list_servers'),
  loginServer: (url: string, username: string, password: string) =>
    invokeApi<ServerView>('login_server', { url, username, password }),
  selectServer: (id: string) => invokeApi<ServerView>('select_server', { id }),
  removeServer: (id: string) => invokeApi<ServerView[]>('remove_server', { id }),

  homeData: () => invokeApi<HomeData>('home_data'),
  cachedHomeData: () => invokeApi<HomeData | null>('cached_home_data'),
  libraryItems: (libraryId: string, collectionType: string | null | undefined, query: LibraryQuery) =>
    invokeApi<ItemsResult>('library_items', { libraryId, collectionType: collectionType ?? null, query }),
  getItem: (itemId: string) => invokeApi<BaseItem>('get_item', { itemId }),
  getSimilar: (itemId: string, limit = 12) => invokeApi<BaseItem[]>('get_similar', { itemId, limit }),
  getSeasons: (seriesId: string) => invokeApi<BaseItem[]>('get_seasons', { seriesId }),
  getEpisodes: (seriesId: string, seasonId?: string | null) =>
    invokeApi<BaseItem[]>('get_episodes', { seriesId, seasonId: seasonId ?? null }),
  seriesQuality: (seriesId: string) =>
    invokeApi<VideoResolution | null>('series_quality', { seriesId }),
  searchItems: (term: string) => invokeApi<ItemsResult>('search_items', { term }),
  setPlayed: (itemId: string, played: boolean) => invokeApi<void>('set_played', { itemId, played }),
  setFavorite: (itemId: string, favorite: boolean) => invokeApi<void>('set_favorite', { itemId, favorite }),
  refreshLibrary: () => invokeApi<void>('refresh_library'),
  cacheStats: () => invokeApi<CacheInfo>('cache_stats'),
  clearCache: () => invokeApi<CacheInfo>('clear_cache'),
  appExit: () => invokeApi<void>('app_exit'),
  androidSetImmersive: (hidden: boolean) =>
    invokeApi<void>('android_set_immersive', { hidden }),
  setStatusBarStyle: (color: string | null, darkIcons: boolean) =>
    invokeApi<void>('set_status_bar_style', { color, darkIcons }),

  playerPlayItems: (
    itemIds: string[],
    startIndex = 0,
    shuffle = false,
    startPositionTicks: number | null = null,
  ) =>
    invokeApi<PlayerSnapshot>('player_play_items', {
      itemIds,
      startIndex,
      shuffle,
      startPositionTicks,
    }),
  playerSnapshot: () => invokeApi<PlayerSnapshot>('player_snapshot'),
  playerMetrics: () => invokeApi<PlayerMetrics>('player_metrics'),
  playerLivePosition: () => invokeApi<number>('player_live_position'),
  playerToggle: () => invokeApi<PlayerSnapshot>('player_toggle'),
  playerPlay: () => invokeApi<PlayerSnapshot>('player_play'),
  playerPause: () => invokeApi<PlayerSnapshot>('player_pause'),
  playerSeek: (positionTicks: number) => invokeApi<PlayerSnapshot>('player_seek', { positionTicks }),
  playerNext: () => invokeApi<PlayerSnapshot>('player_next'),
  playerPrevious: () => invokeApi<PlayerSnapshot>('player_previous'),
  playerStop: () => invokeApi<PlayerSnapshot>('player_stop'),
  playerSetVolume: (volume: number) => invokeApi<PlayerSnapshot>('player_set_volume', { volume }),
  playerSetMuted: (muted: boolean) => invokeApi<PlayerSnapshot>('player_set_muted', { muted }),
  playerSetAudioTrack: (index: number | null) =>
    invokeApi<PlayerSnapshot>('player_set_audio_track', { index }),
  playerSetSubtitleTrack: (index: number | null) =>
    invokeApi<PlayerSnapshot>('player_set_subtitle_track', { index }),
  playerSetSubtitleStreamIndex: (index: number) =>
    invokeApi<PlayerSnapshot>('player_set_subtitle_stream_index', { index }),
  playerSetAudioStreamIndex: (index: number) =>
    invokeApi<PlayerSnapshot>('player_set_audio_stream_index', { index }),
  playerSetFullscreen: (enabled: boolean) =>
    invokeApi<PlayerSnapshot>('player_set_fullscreen', { enabled }),
  playerSetSpeed: (speed: number) => invokeApi<PlayerSnapshot>('player_set_speed', { speed }),
  playerSetVideoScaling: (mode: VideoScalingMode) =>
    invokeApi<PlayerSnapshot>('player_set_video_scaling', { mode }),
  playerSetAudioLeveling: (mode: AudioLevelingMode) =>
    invokeApi<PlayerSnapshot>('player_set_audio_leveling', { mode }),
  playerRefreshScaling: () => invokeApi<void>('player_refresh_scaling'),
  playerSetVideoSurfaceVisible: (visible: boolean) =>
    invokeApi<void>('player_set_video_surface_visible', { visible }),
  playerSetVideoBlur: (strength: number, durationMs = 0) =>
    invokeApi<void>('player_set_video_blur', { strength, durationMs }),
  playerSetRepeat: (mode: RepeatMode) => invokeApi<PlayerSnapshot>('player_set_repeat', { mode }),
  playerPlayIndex: (index: number) => invokeApi<PlayerSnapshot>('player_play_index', { index }),
  playerAppendItems: (itemIds: string[], next: boolean) =>
    invokeApi<PlayerSnapshot>('player_append_items', { itemIds, next }),
  playerRemoveItem: (uid: string) => invokeApi<PlayerSnapshot>('player_remove_item', { uid }),

  remoteStatus: () => invokeApi<RelayStatus>('remote_status'),
  remoteConnect: (relayUrl?: string | null) =>
    invokeApi<RelayStatus>('remote_connect', { relayUrl: relayUrl ?? null }),
  remoteDisconnect: () => invokeApi<RelayStatus>('remote_disconnect'),
  remoteSendCommand: (peerId: string, command: RemoteCommand) =>
    invokeApi<string>('remote_send_command', { peerId, command }),
  remoteCommandOnSession: (
    sessionId: string,
    command: string,
    args: Record<string, string> = {},
  ) => invokeApi<void>('remote_command_on_session', { sessionId, command, arguments: args }),
  remoteSessions: () => invokeApi<RemoteOverview>('remote_sessions'),
  handoffStart: (targetSessionId: string) =>
    invokeApi<void>('handoff_start', { targetSessionId }),
  remotePlayOnSession: (
    sessionId: string,
    itemIds: string[],
    startPositionTicks: number | null,
    playCommand: string,
    mediaSourceId?: string | null,
    startIndex?: number | null,
  ) =>
    invokeApi<void>('remote_play_on_session', {
      sessionId,
      itemIds,
      startPositionTicks,
      playCommand,
      mediaSourceId: mediaSourceId ?? null,
      startIndex: startIndex ?? null,
    }),
  remotePlaystateOnSession: (sessionId: string, command: string, seekPositionTicks?: number | null) =>
    invokeApi<void>('remote_playstate_on_session', {
      sessionId,
      command,
      seekPositionTicks: seekPositionTicks ?? null,
    }),

  syncplayStatus: () => invokeApi<SyncPlaySnapshot>('syncplay_status'),
  syncplayCreateGroup: (name: string) => invokeApi<SyncPlaySnapshot>('syncplay_create_group', { name }),
  syncplayJoinGroup: (groupId: string) => invokeApi<SyncPlaySnapshot>('syncplay_join_group', { groupId }),
  syncplayLeaveGroup: () => invokeApi<SyncPlaySnapshot>('syncplay_leave_group'),
  syncplayRefreshGroups: () => invokeApi<SyncPlaySnapshot>('syncplay_refresh_groups'),
  syncplayPause: () => invokeApi<void>('syncplay_pause'),
  syncplayUnpause: () => invokeApi<void>('syncplay_unpause'),
  syncplayStop: () => invokeApi<void>('syncplay_stop'),
  syncplaySeek: (positionTicks: number) => invokeApi<void>('syncplay_seek', { positionTicks }),
  syncplaySetPlaylistItem: (playlistItemId: string) =>
    invokeApi<void>('syncplay_set_playlist_item', { playlistItemId }),
  syncplaySetNewQueue: (itemIds: string[], playingItemPosition = 0, startPositionTicks = 0) =>
    invokeApi<void>('syncplay_set_new_queue', {
      itemIds,
      playingItemPosition,
      startPositionTicks,
    }),

  qbGetConfig: () => invokeApi<QbConfigView>('qb_get_config'),
  qbSaveConfig: (
    config: QbConfig,
    password: string | null,
    apiKey: string | null,
    clearSecret: boolean,
  ) => invokeApi<QbConfigView>('qb_save_config', { config, password, apiKey, clearSecret }),
  qbTestConnection: () => invokeApi<QbConnectionInfo>('qb_test_connection'),
  qbCategories: () => invokeApi<QbCategory[]>('qb_categories'),
  qbCreateCategory: (name: string, savePath: string) =>
    invokeApi<void>('qb_create_category', { name, savePath }),
  qbTorrents: () => invokeApi<QbTorrent[]>('qb_torrents'),
  qbAddMagnet: (magnet: string, category?: string | null, paused?: boolean | null, autoTmm?: boolean | null) =>
    invokeApi<QbAddResult>('qb_add_magnet', {
      magnet,
      category: category ?? null,
      paused: paused ?? null,
      autoTmm: autoTmm ?? null,
    }),
  qbAddTorrentFile: (
    fileName: string,
    bytesBase64: string,
    category?: string | null,
    paused?: boolean | null,
    autoTmm?: boolean | null,
  ) =>
    invokeApi<QbAddResult>('qb_add_torrent_file', {
      fileName,
      bytesBase64,
      category: category ?? null,
      paused: paused ?? null,
      autoTmm: autoTmm ?? null,
    }),
  qbPause: (hashes: string[]) => invokeApi<void>('qb_pause', { hashes }),
  qbResume: (hashes: string[]) => invokeApi<void>('qb_resume', { hashes }),
  qbDelete: (hashes: string[], deleteFiles: boolean) =>
    invokeApi<void>('qb_delete', { hashes, deleteFiles }),
  qbSetCategory: (hashes: string[], category: string) =>
    invokeApi<void>('qb_set_category', { hashes, category }),

  rutrackerGetConfig: () => invokeApi<RutrackerConfigView>('rutracker_get_config'),
  rutrackerSaveConfig: (config: RutrackerConfig, password: string | null, clearSecret: boolean) =>
    invokeApi<RutrackerConfigView>('rutracker_save_config', { config, password, clearSecret }),
  rutrackerLogin: (username?: string | null, password?: string | null) =>
    invokeApi<RutrackerStatus>('rutracker_login', {
      username: username ?? null,
      password: password ?? null,
    }),
  rutrackerLogout: () => invokeApi<RutrackerStatus>('rutracker_logout'),
  rutrackerStatus: (verify = false) =>
    invokeApi<RutrackerStatus>('rutracker_status', { verify }),
  rutrackerSearch: (
    query: string,
    category?: string | null,
    page?: number | null,
    mode?: string | null,
    quality?: string | null,
  ) =>
    invokeApi<RutrackerSearchResponse>('rutracker_search', {
      query,
      category: category ?? null,
      page: page ?? null,
      mode: mode ?? null,
      quality: quality ?? null,
    }),
  rutrackerDownload: (
    topicId: string,
    title?: string | null,
    category?: string | null,
    paused?: boolean | null,
    autoTmm?: boolean | null,
  ) =>
    invokeApi<RutrackerGrabResult>('rutracker_download', {
      topicId,
      title: title ?? null,
      category: category ?? null,
      paused: paused ?? null,
      autoTmm: autoTmm ?? null,
    }),
  rutrackerTrackingList: () =>
    invokeApi<RutrackerTrackingSnapshot>('rutracker_tracking_list'),
  rutrackerTrackingAdd: (release: RutrackerRelease, options?: RutrackerTrackingAddOptions | null) =>
    invokeApi<RutrackerTrackingCheckResult>('rutracker_tracking_add', {
      release,
      options: options ?? null,
    }),
  rutrackerTrackingUpdate: (
    id: string,
    patch: {
      query?: string | null;
      seasons?: number[] | null;
      quality?: string | null;
      translation?: string | null;
      autoDownload?: boolean | null;
    },
  ) =>
    invokeApi<RutrackerTrackingSnapshot>('rutracker_tracking_update', {
      id,
      query: patch.query ?? null,
      seasons: patch.seasons ?? null,
      quality: patch.quality ?? null,
      translation: patch.translation ?? null,
      autoDownload: patch.autoDownload ?? null,
    }),
  rutrackerTrackingRemove: (id: string) =>
    invokeApi<RutrackerTrackingSnapshot>('rutracker_tracking_remove', { id }),
  rutrackerTrackingCheck: (id?: string | null) =>
    invokeApi<RutrackerTrackingCheckResult>('rutracker_tracking_check', { id: id ?? null }),
  rutrackerTrackingGrab: (trackingId: string, topicId: string) =>
    invokeApi<RutrackerTrackingGrabResult>('rutracker_tracking_grab', { trackingId, topicId }),
};
