// Types mirroring the Rust DTOs. Jellyfin DTOs are PascalCase on the wire;
// Vesper's own DTOs use camelCase.

export interface UserItemData {
  PlaybackPositionTicks?: number | null;
  PlayCount?: number | null;
  IsFavorite?: boolean | null;
  Played?: boolean | null;
  UnplayedItemCount?: number | null;
  PlayedPercentage?: number | null;
  LastPlayedDate?: string | null;
}

export interface MediaStream {
  Index: number;
  Type?: string | null;
  Codec?: string | null;
  Language?: string | null;
  Title?: string | null;
  DisplayTitle?: string | null;
  IsDefault?: boolean | null;
  IsForced?: boolean | null;
  Channels?: number | null;
  ChannelLayout?: string | null;
  Profile?: string | null;
  BitRate?: number | null;
  Width?: number | null;
  Height?: number | null;
}

export interface MediaSource {
  Id?: string | null;
  Name?: string | null;
  Container?: string | null;
  Size?: number | null;
  RunTimeTicks?: number | null;
  SupportsDirectPlay?: boolean | null;
  SupportsDirectStream?: boolean | null;
  MediaStreams?: MediaStream[];
}

export interface Person {
  Id?: string | null;
  Name?: string | null;
  Role?: string | null;
  Type?: string | null;
  PrimaryImageTag?: string | null;
}

export interface BaseItem {
  Id: string;
  Name?: string | null;
  OriginalTitle?: string | null;
  Type?: string | null;
  Overview?: string | null;
  OfficialRating?: string | null;
  Taglines?: string[] | null;
  People?: Person[] | null;
  CriticRating?: number | null;
  ProductionYear?: number | null;
  IndexNumber?: number | null;
  ParentIndexNumber?: number | null;
  RunTimeTicks?: number | null;
  UserData?: UserItemData | null;
  ImageTags?: Record<string, string>;
  BackdropImageTags?: string[];
  ParentBackdropImageTags?: string[];
  ParentBackdropItemId?: string | null;
  PrimaryImageAspectRatio?: number | null;
  SeriesName?: string | null;
  SeriesId?: string | null;
  SeriesPrimaryImageTag?: string | null;
  SeasonId?: string | null;
  SeasonName?: string | null;
  Album?: string | null;
  AlbumId?: string | null;
  AlbumArtist?: string | null;
  Artists?: string[];
  AlbumArtistNames?: string[];
  Genres?: string[];
  CommunityRating?: number | null;
  MediaSources?: MediaSource[];
  CollectionType?: string | null;
  IsFolder?: boolean | null;
  PlaylistItemId?: string | null;
  PremiereDate?: string | null;
}

export interface ItemsResult {
  Items: BaseItem[];
  TotalRecordCount: number;
  StartIndex?: number | null;
}

export interface AppInfo {
  version: string;
  platform: string;
  deviceId: string;
  deviceName: string;
  mpvAvailable: boolean;
  mpvSource?: string | null;
  dataDir: string;
  cacheDir: string;
}

export interface ServerProbe {
  url: string;
  name: string;
  version?: string | null;
  serverId?: string | null;
  startupComplete: boolean;
}

export interface DiscoveredServer {
  url: string;
  name: string;
  version?: string | null;
  serverId?: string | null;
  startupComplete: boolean;
  verified: boolean;
}

export interface DiscoveryInterfaceReport {
  name: string;
  address: string;
  broadcast?: string | null;
  bound: boolean;
  packetsSent: number;
  errors: string[];
}

export interface DiscoveryDiagnostics {
  elapsedMs: number;
  interfaces: DiscoveryInterfaceReport[];
  limitedBroadcastSent: boolean;
  packetsSent: number;
  responsesReceived: number;
  serversFound: number;
  notes: string[];
}

export interface DiscoveryResult {
  servers: DiscoveredServer[];
  diagnostics: DiscoveryDiagnostics;
}

export interface ServerView {
  id: string;
  name: string;
  url: string;
  userId: string;
  userName: string;
  userImageTag?: string | null;
  serverVersion?: string | null;
  active: boolean;
}

export interface HomeData {
  resume: BaseItem[];
  nextUp: BaseItem[];
  latest: BaseItem[];
  /** First entry is the last unfinished title (resume), then unwatched movies/series. */
  catalog: BaseItem[];
  libraries: BaseItem[];
}

export interface LibraryQuery {
  search?: string | null;
  startIndex?: number | null;
  limit?: number | null;
  sortBy?: string | null;
  sortOrder?: string | null;
  includeItemTypes?: string[];
  genres?: string[];
  isFavorite?: boolean | null;
}

export interface CacheInfo {
  entries: number;
  bytes: number;
  maxBytes: number;
  root: string;
  dataDir: string;
}

export type RepeatMode = 'off' | 'all' | 'one';

export interface PlayerStatus {
  loaded: boolean;
  idle: boolean;
  path?: string | null;
  title?: string | null;
  positionTicks: number;
  durationTicks: number;
  bufferedTicks?: number | null;
  paused: boolean;
  buffering: boolean;
  seeking?: boolean;
  stalled?: boolean;
  volume: number;
  muted: boolean;
  fullscreen: boolean;
  speed: number;
  audioTrack?: number | null;
  subtitleTrack?: number | null;
  ended: boolean;
}

export interface QueueItem {
  uid: string;
  itemId: string;
  mediaSourceId?: string | null;
  playSessionId?: string | null;
  title: string;
  subtitle?: string | null;
  itemType: string;
  durationTicks: number;
  isAudio: boolean;
  streamUrl?: string | null;
  imageItemId?: string | null;
  imageTag?: string | null;
  album?: string | null;
  artists?: string | null;
}

export type VideoScalingMode = 'fit' | 'fill' | 'auto';
export type AudioLevelingMode = 'off' | 'comfort' | 'night';

export interface VideoResolution {
  width: number;
  height: number;
}

export interface AudioTrackInfo {
  aid: number;
  streamIndex: number;
  title?: string | null;
  displayTitle?: string | null;
  language?: string | null;
  codec?: string | null;
  profile?: string | null;
  channels?: number | null;
  channelLayout?: string | null;
  bitRate?: number | null;
  isDefault: boolean;
}

export interface SubtitleTrackInfo {
  sid: number;
  streamIndex: number;
  title?: string | null;
  displayTitle?: string | null;
  language?: string | null;
  codec?: string | null;
  isDefault: boolean;
  isForced: boolean;
  isExternal: boolean;
  isText: boolean;
}

export interface PlayerMetrics {
  active: boolean;
  itemId?: string | null;
  title?: string | null;
  playMethod?: string | null;
  mediaSourceId?: string | null;
  playToInfoMs?: number | null;
  infoToLoadMs?: number | null;
  loadCallMs?: number | null;
  playToFirstFrameMs?: number | null;
  playToAudioMs?: number | null;
  totalStartupMs?: number | null;
  resolution?: string | null;
  videoCodec?: string | null;
  audioCodec?: string | null;
  error?: string | null;
  failed: boolean;
  lastPlayMethod?: string | null;
  lastStartupMs?: number | null;
}

export type TimelineMarkerKind = 'intro' | 'outro' | 'recap' | 'preview' | 'commercial';

export interface TimelineMarker {
  kind: TimelineMarkerKind;
  startTicks: number;
  endTicks: number;
  label?: string | null;
}

export interface PlayerSnapshot {
  status: PlayerStatus;
  queue: QueueItem[];
  index: number | null;
  repeat: RepeatMode;
  mpvAvailable: boolean;
  videoScaling: VideoScalingMode;
  audioLeveling: AudioLevelingMode;
  audioTracks: AudioTrackInfo[];
  subtitleTracks: SubtitleTrackInfo[];
  timelineMarkers: TimelineMarker[];
  metrics: PlayerMetrics;
}

// --- remote control --------------------------------------------------------

export interface NowPlaying {
  itemId: string;
  title: string;
  subtitle?: string | null;
  itemType?: string | null;
  positionTicks: number;
  durationTicks: number;
  paused: boolean;
}

export interface PeerState {
  peerId: string;
  deviceName: string;
  platform: string;
  nowPlaying?: NowPlaying | null;
  paused: boolean;
  positionTicks: number;
  volume: number;
  muted: boolean;
  fullscreen: boolean;
  queueLen: number;
  updatedAtMs: number;
}

export interface RemotePeerView {
  peerId: string;
  deviceName: string;
  platform: string;
  state?: PeerState | null;
}

export interface RelayStatus {
  configured: boolean;
  connected: boolean;
  relayUrl?: string | null;
  room?: string | null;
  selfPeerId?: string | null;
  peers: RemotePeerView[];
  error?: string | null;
}

export type RemoteCommand =
  | { action: 'play' }
  | { action: 'pause' }
  | { action: 'toggle_pause' }
  | { action: 'stop' }
  | { action: 'seek'; position_ticks: number }
  | { action: 'seek_relative'; delta_ticks: number }
  | { action: 'next' }
  | { action: 'previous' }
  | { action: 'set_volume'; volume: number }
  | { action: 'volume_up' }
  | { action: 'volume_down' }
  | { action: 'set_mute'; muted: boolean }
  | { action: 'toggle_mute' }
  | { action: 'set_audio_track'; index: number | null }
  | { action: 'set_subtitle_track'; index: number | null }
  | { action: 'set_fullscreen'; enabled: boolean }
  | { action: 'toggle_fullscreen' }
  | { action: 'set_playback_rate'; rate: number }
  | { action: 'set_repeat_mode'; mode: string }
  | { action: 'open_item'; item_id: string; play: boolean }
  | { action: 'request_state' };

export interface SessionView {
  id: string;
  deviceName: string;
  client: string;
  userName: string;
  isSelf: boolean;
  supportsRemoteControl: boolean;
  nowPlaying?: BaseItem | null;
  isPaused: boolean;
  positionTicks: number;
  volumeLevel?: number | null;
  isMuted: boolean;
}

export interface RemoteOverview {
  sessions: SessionView[];
  relay: RelayStatus;
}

export interface HandoffStatusEvent {
  id: string;
  phase: 'preparing' | 'syncing' | 'switching' | 'cutting' | 'done' | 'failed';
  targetSessionId: string;
  targetDevice: string;
  title: string;
  stage: string;
  progress?: number;
  positionTicks?: number;
  durationTicks?: number;
  error?: string | null;
}

export interface HandoffIncomingEvent {
  id: string;
  phase: 'preparing' | 'syncing' | 'ready' | 'playing' | 'done' | 'cancelled' | 'failed';
  title?: string | null;
  audioOnly?: boolean;
  artItemId?: string | null;
  artTag?: string | null;
  stage?: string | null;
  progress?: number | null;
  positionTicks?: number | null;
  durationTicks?: number | null;
  error?: string | null;
}

export interface RemoteAck {
  id: string;
  to: string;
  ok: boolean;
  error?: string | null;
}

// --- SyncPlay --------------------------------------------------------------

export interface SyncGroupView {
  groupId: string;
  groupName: string;
  state?: string | null;
  participants: string[];
}

export interface SyncPlaySnapshot {
  group?: SyncGroupView | null;
  groups: SyncGroupView[];
  pingMs: number;
  error?: string | null;
  lastCommand?: string | null;
}

// --- qBittorrent -----------------------------------------------------------

export type QbAuthMode = 'password' | 'api_key';

export interface QbConfig {
  baseUrl: string;
  authMode: QbAuthMode;
  username?: string | null;
  defaultCategory?: string | null;
  defaultPaused: boolean;
  defaultAutoTmm: boolean;
  allowInvalidCerts: boolean;
  refreshJellyfin: boolean;
  pollIntervalMs: number;
}

export interface QbConfigView {
  config: QbConfig;
  hasPassword: boolean;
  hasApiKey: boolean;
  secretInKeyring: boolean;
}

export interface QbCategory {
  name: string;
  savePath: string;
}

export interface QbConnectionInfo {
  appVersion: string;
  apiVersion: string;
  defaultSavePath: string;
}

export interface QbTorrent {
  hash: string;
  name: string;
  category: string;
  size: number;
  completed: number;
  progress: number;
  dlspeed: number;
  upspeed: number;
  eta: number;
  state: string;
  save_path: string;
  added_on: number;
  ratio: number;
  num_seeds: number;
  num_leechs: number;
  amount_left: number;
  uploaded?: number;
  downloaded?: number;
  time_active?: number;
  tracker?: string | null;
}

export interface QbAddResult {
  status: 'added' | 'duplicate' | 'rejected';
  addedHashes: string[];
  message?: string | null;
}

// --- RuTracker --------------------------------------------------------------

export interface RutrackerConfig {
  baseUrl: string;
  username?: string | null;
  autoCheck: boolean;
  checkIntervalMin: number;
  defaultAutoDownload: boolean;
  defaultCategory?: string | null;
}

export interface RutrackerConfigView {
  config: RutrackerConfig;
  hasPassword: boolean;
  secretInKeyring: boolean;
}

export interface RutrackerStatus {
  configured: boolean;
  hasPassword: boolean;
  loggedIn: boolean;
  username?: string | null;
  checking: boolean;
  error?: string | null;
}

export interface EpisodeRange {
  start: number;
  end: number;
}

export interface ParsedTitle {
  raw: string;
  names: string[];
  primaryName: string;
  year?: number | null;
  seasons: number[];
  episodes: EpisodeRange[];
  totalEpisodes?: number | null;
  isComplete: boolean;
  seasonPack: boolean;
  isSeries: boolean;
  quality?: string | null;
  resolution?: string | null;
  source?: string | null;
  codec?: string | null;
  hdr?: string | null;
  translations: string[];
  studios: string[];
  translationText: string;
  country?: string | null;
  genres: string[];
  director?: string | null;
  tags: string[];
}

export interface RutrackerRelease {
  topicId: string;
  title: string;
  topicUrl: string;
  downloadUrl: string;
  forumId?: number | null;
  forumName: string;
  videoKind: 'movie' | 'series' | 'cartoon' | 'anime' | 'tv' | 'other' | string;
  author: string;
  sizeBytes: number;
  sizeText: string;
  seeds: number;
  leechers: number;
  downloads: number;
  registeredText: string;
  registeredAt?: number | null;
  approved: boolean;
  parsed: ParsedTitle;
}

export interface RutrackerSearchResponse {
  items: RutrackerRelease[];
  total: number;
  page: number;
  hasNext: boolean;
  query: string;
  category: string;
}

export interface RutrackerTrackingAddOptions {
  query?: string | null;
  seasons?: number[] | null;
  quality?: string | null;
  translation?: string | null;
  autoDownload?: boolean | null;
}

export interface RutrackerSeasonProgress {
  season: number;
  episodes: number[];
  grabbedEpisodes: number[];
  newEpisodes: number[];
  total?: number | null;
  complete: boolean;
}

export interface RutrackerTrackedRelease {
  topicId: string;
  title: string;
  forumName: string;
  sizeBytes: number;
  sizeText: string;
  seeds: number;
  leechers: number;
  registeredText: string;
  parsed: ParsedTitle;
  firstSeenAt: number;
  isNew: boolean;
  grabbed: boolean;
}

export interface RutrackerTrackedSeries {
  id: string;
  title: string;
  query: string;
  aliases: string[];
  year?: number | null;
  seasons: number[];
  quality?: string | null;
  translation?: string | null;
  autoDownload: boolean;
  createdAt: number;
  updatedAt: number;
  lastCheckedAt?: number | null;
  lastError?: string | null;
  baselineDone: boolean;
  releases: RutrackerTrackedRelease[];
  progress: RutrackerSeasonProgress[];
}

export interface RutrackerTrackingSnapshot {
  items: RutrackerTrackedSeries[];
}

export interface RutrackerTrackingCheckResult {
  snapshot: RutrackerTrackingSnapshot;
  checked: number;
  newEpisodes: number;
  grabbed: number;
  errors: string[];
}

export interface RutrackerGrabResult {
  topicId: string;
  title: string;
  added: QbAddResult;
}

export interface RutrackerTrackingGrabResult {
  snapshot: RutrackerTrackingSnapshot;
  added: QbAddResult;
}
