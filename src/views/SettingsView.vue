<script setup lang="ts">
import { computed, onMounted, ref, watch } from 'vue';
import { useRouter } from 'vue-router';
import Icon from '@/components/Icon.vue';
import { api } from '@/lib/api';
import { catalogPrefs, setCatalogLayout } from '@/lib/catalogView';
import { feedbackPrefs, setHapticsEnabled, setSoundEnabled } from '@/lib/feedback';
import { formatBytes } from '@/lib/format';
import {
  UI_SCALE_DEFAULT,
  UI_SCALE_MAX,
  UI_SCALE_MIN,
  UI_SCALE_STEP,
  setUiScale,
  uiScalePrefs,
} from '@/lib/uiScale';
import type {
  AudioLevelingMode,
  CacheInfo,
  QbAuthMode,
  QbConfig,
  QbConfigView,
  QbConnectionInfo,
  RutrackerConfig,
  RutrackerConfigView,
  RutrackerStatus,
  VideoScalingMode,
} from '@/lib/types';
import { usePlayerStore } from '@/stores/player';
import { useRemoteStore } from '@/stores/remote';
import { useSessionStore } from '@/stores/session';
import { useUiStore } from '@/stores/ui';

const session = useSessionStore();
const player = usePlayerStore();
const remote = useRemoteStore();
const ui = useUiStore();
const router = useRouter();

const tvSettingsTabs = [
  { key: 'device', label: 'Устройство' },
  { key: 'interface', label: 'Интерфейс' },
  { key: 'video', label: 'Видео' },
  { key: 'audio', label: 'Звук' },
  { key: 'servers', label: 'Серверы' },
  { key: 'relay', label: 'Пульт' },
  { key: 'qb', label: 'qBittorrent' },
  { key: 'rutracker', label: 'RuTracker' },
  { key: 'cache', label: 'Кэш' },
  { key: 'about', label: 'О приложении' },
] as const;
const tvSettingsTab = ref<string>('device');

const videoScalingOptions: { value: VideoScalingMode; label: string; desc: string }[] = [
  { value: 'fit', label: 'Вписать', desc: 'Весь кадр без обрезки, с чёрными полями' },
  { value: 'fill', label: 'Заполнить', desc: 'На весь экран, края кадра обрезаются' },
  { value: 'auto', label: 'Авто', desc: 'Заполняет, если обрезка небольшая; иначе вписывает' },
];
const videoScalingLabel = computed(
  () => videoScalingOptions.find((o) => o.value === player.videoScaling)?.label ?? 'Авто',
);

async function setVideoScaling(mode: VideoScalingMode) {
  if (player.videoScaling === mode) return;
  await player.setVideoScaling(mode);
}

const audioLevelingOptions: { value: AudioLevelingMode; label: string; desc: string }[] = [
  { value: 'off', label: 'Выкл', desc: 'Оригинальный звук без обработки' },
  {
    value: 'comfort',
    label: 'Комфорт',
    desc: 'Мягко сглаживает перепады, сохраняя динамику кино',
  },
  {
    value: 'night',
    label: 'Ночной',
    desc: 'Сильнее приглушает взрывы и музыку, поднимает тихую речь',
  },
];
const audioLevelingLabel = computed(
  () => audioLevelingOptions.find((o) => o.value === player.audioLeveling)?.label ?? 'Выкл',
);

async function setAudioLeveling(mode: AudioLevelingMode) {
  if (player.audioLeveling === mode) return;
  await player.setAudioLeveling(mode);
}

// device
const deviceName = ref('');
const savingDevice = ref(false);

// servers
const switchingId = ref<string | null>(null);

// relay
const relayUrl = ref('');
const connectingRelay = ref(false);

// qbittorrent
const qbLoading = ref(true);
const qbView = ref<QbConfigView | null>(null);
const qbBaseUrl = ref('');
const qbAuthMode = ref<QbAuthMode>('password');
const qbUsername = ref('');
const qbPassword = ref('');
const qbApiKey = ref('');
const qbDefaultCategory = ref('');
const qbDefaultPaused = ref(false);
const qbDefaultAutoTmm = ref(true);
const qbAllowInvalidCerts = ref(false);
const qbRefreshJellyfin = ref(false);
const qbPollInterval = ref(2000);
const qbSaving = ref(false);
const qbTesting = ref(false);
const qbTestResult = ref<QbConnectionInfo | null>(null);
const qbTestError = ref<string | null>(null);

// rutracker
const rtLoading = ref(true);
const rtView = ref<RutrackerConfigView | null>(null);
const rtBaseUrl = ref('https://rutracker.org');
const rtUsername = ref('');
const rtPassword = ref('');
const rtInterval = ref(30);
const rtAutoCheck = ref(true);
const rtAutoDownload = ref(true);
const rtDefaultCategory = ref('');
const rtSaving = ref(false);
const rtConnecting = ref(false);
const rtStatus = ref<RutrackerStatus | null>(null);

// cache
const cacheInfo = ref<CacheInfo | null>(null);
const clearingCache = ref(false);

const hasActiveServer = computed(() => session.hasActiveServer);

function onUiScaleInput(event: Event): void {
  const input = event.target as HTMLInputElement | null;
  if (input) setUiScale(Number(input.value));
}

const mpvLabel = computed(() => {
  const info = session.appInfo;
  if (!info) return '—';
  if (!info.mpvAvailable) return 'не найден';
  const src = info.mpvSource ?? '';
  if (src.startsWith('bundled libmpv')) return 'встроенный libmpv';
  if (src.startsWith('libmpv:')) return `системный ${src}`;
  if (src.startsWith('bundled:')) return 'встроенный mpv';
  return `системный: ${src || 'mpv'}`;
});

function syncDeviceName() {
  deviceName.value = session.appInfo?.deviceName ?? '';
}
watch(() => session.appInfo?.deviceName, syncDeviceName, { immediate: true });

function syncRelayUrl() {
  if (remote.relay.relayUrl && !relayUrl.value) relayUrl.value = remote.relay.relayUrl;
}

onMounted(async () => {
  await remote.init();
  syncRelayUrl();
  await loadQb();
  await loadRt();
  await loadCache();
});

async function saveDeviceName() {
  savingDevice.value = true;
  try {
    await session.setDeviceName(deviceName.value);
    ui.toast('Имя устройства сохранено', 'success');
  } catch (e) {
    ui.toast(e instanceof Error ? e.message : String(e), 'error', 5500);
  } finally {
    savingDevice.value = false;
  }
}

async function switchServer(id: string) {
  switchingId.value = id;
  try {
    await session.selectServer(id);
    ui.toast('Сервер переключён', 'success');
    await router.push({ name: 'home' });
  } catch (e) {
    ui.toast(e instanceof Error ? e.message : String(e), 'error', 5500);
  } finally {
    switchingId.value = null;
  }
}

async function removeServer(id: string) {
  try {
    await session.removeServer(id);
    ui.toast('Сервер удалён', 'success');
    if (!session.hasActiveServer) await router.push({ name: 'setup' });
  } catch (e) {
    ui.toast(e instanceof Error ? e.message : String(e), 'error', 5500);
  }
}

function addServer() {
  void router.push({ name: 'setup', query: { change: '1' } });
}

async function connectRelay() {
  const url = relayUrl.value.trim();
  if (!url) {
    ui.toast('Укажите URL relay, например ws://127.0.0.1:8787/ws', 'info');
    return;
  }
  connectingRelay.value = true;
  try {
    const ok = await remote.connect(url);
    if (ok) ui.toast('Relay подключён', 'success');
  } finally {
    connectingRelay.value = false;
  }
}

async function disconnectRelay() {
  await remote.disconnect();
  ui.toast('Relay отключён', 'info');
}

function fillQbForm(view: QbConfigView) {
  qbView.value = view;
  const c = view.config;
  qbBaseUrl.value = c.baseUrl ?? '';
  qbAuthMode.value = c.authMode ?? 'password';
  qbUsername.value = c.username ?? '';
  qbDefaultCategory.value = c.defaultCategory ?? '';
  qbDefaultPaused.value = !!c.defaultPaused;
  qbDefaultAutoTmm.value = c.defaultAutoTmm ?? true;
  qbAllowInvalidCerts.value = !!c.allowInvalidCerts;
  qbRefreshJellyfin.value = !!c.refreshJellyfin;
  qbPollInterval.value = c.pollIntervalMs || 2000;
}

async function loadQb() {
  qbLoading.value = true;
  try {
    const view = await api.qbGetConfig();
    fillQbForm(view);
  } catch (e) {
    ui.toast(e instanceof Error ? e.message : String(e), 'error', 5500);
  } finally {
    qbLoading.value = false;
  }
}

function buildQbConfig(): QbConfig {
  return {
    baseUrl: qbBaseUrl.value.trim(),
    authMode: qbAuthMode.value,
    username: qbUsername.value.trim() || null,
    defaultCategory: qbDefaultCategory.value.trim() || null,
    defaultPaused: qbDefaultPaused.value,
    defaultAutoTmm: qbDefaultAutoTmm.value,
    allowInvalidCerts: qbAllowInvalidCerts.value,
    refreshJellyfin: qbRefreshJellyfin.value,
    pollIntervalMs: Number(qbPollInterval.value) || 2000,
  };
}

async function saveQb(showToast = true): Promise<boolean> {
  if (qbSaving.value) return false;
  qbSaving.value = true;
  qbTestError.value = null;
  try {
    const view = await api.qbSaveConfig(
      buildQbConfig(),
      qbPassword.value || null,
      qbApiKey.value || null,
      false,
    );
    const savedPassword = qbPassword.value;
    const savedKey = qbApiKey.value;
    fillQbForm(view);
    qbPassword.value = '';
    qbApiKey.value = '';
    if (showToast) {
      const secretNote = savedPassword || savedKey ? ' · секрет сохранён' : '';
      ui.toast(`Настройки qBittorrent сохранены${secretNote}`, 'success');
    }
    return true;
  } catch (e) {
    ui.toast(e instanceof Error ? e.message : String(e), 'error', 5500);
    return false;
  } finally {
    qbSaving.value = false;
  }
}

async function clearQbSecret() {
  try {
    const view = await api.qbSaveConfig(buildQbConfig(), null, null, true);
    fillQbForm(view);
    qbTestResult.value = null;
    ui.toast('Сохранённый пароль/ключ удалён', 'info');
  } catch (e) {
    ui.toast(e instanceof Error ? e.message : String(e), 'error', 5500);
  }
}

async function testQb() {
  if (qbTesting.value) return;
  qbTestError.value = null;
  qbTestResult.value = null;
  const saved = await saveQb(false);
  if (!saved) return;
  qbTesting.value = true;
  try {
    qbTestResult.value = await api.qbTestConnection();
    ui.toast('Соединение с qBittorrent установлено', 'success');
  } catch (e) {
    qbTestError.value = e instanceof Error ? e.message : String(e);
    ui.toast(qbTestError.value, 'error', 6500);
  } finally {
    qbTesting.value = false;
  }
}

async function loadRt() {
  rtLoading.value = true;
  try {
    const view = await api.rutrackerGetConfig();
    rtView.value = view;
    rtBaseUrl.value = view.config.baseUrl || 'https://rutracker.org';
    rtUsername.value = view.config.username ?? '';
    rtInterval.value = view.config.checkIntervalMin || 30;
    rtAutoCheck.value = view.config.autoCheck ?? true;
    rtAutoDownload.value = view.config.defaultAutoDownload ?? true;
    rtDefaultCategory.value = view.config.defaultCategory ?? '';
    rtPassword.value = '';
    rtStatus.value = await api.rutrackerStatus(false);
  } catch (e) {
    ui.toast(e instanceof Error ? e.message : String(e), 'error', 5500);
  } finally {
    rtLoading.value = false;
  }
}

function buildRtConfig(): RutrackerConfig {
  return {
    baseUrl: rtBaseUrl.value.trim() || 'https://rutracker.org',
    username: rtUsername.value.trim() || null,
    autoCheck: rtAutoCheck.value,
    checkIntervalMin: Number(rtInterval.value) || 30,
    defaultAutoDownload: rtAutoDownload.value,
    defaultCategory: rtDefaultCategory.value.trim() || null,
  };
}

async function saveRt(showToast = true): Promise<boolean> {
  if (rtSaving.value) return false;
  rtSaving.value = true;
  try {
    const view = await api.rutrackerSaveConfig(
      buildRtConfig(),
      rtPassword.value || null,
      false,
    );
    const savedPassword = rtPassword.value;
    rtView.value = view;
    rtPassword.value = '';
    rtStatus.value = await api.rutrackerStatus(false);
    if (showToast) {
      ui.toast(
        `Настройки RuTracker сохранены${savedPassword ? ' · пароль сохранён' : ''}`,
        'success',
      );
    }
    return true;
  } catch (e) {
    ui.toast(e instanceof Error ? e.message : String(e), 'error', 6000);
    return false;
  } finally {
    rtSaving.value = false;
  }
}

async function connectRt() {
  if (rtConnecting.value) return;
  if (!rtUsername.value.trim()) {
    ui.toast('Укажите логин RuTracker', 'info');
    return;
  }
  const saved = await saveRt(false);
  if (!saved) return;
  rtConnecting.value = true;
  try {
    rtStatus.value = await api.rutrackerLogin(null, null);
    if (rtStatus.value.loggedIn) {
      ui.toast('Вход в RuTracker выполнен', 'success');
    }
  } catch (e) {
    const msg = e instanceof Error ? e.message : String(e);
    rtStatus.value = await api.rutrackerStatus(false);
    ui.toast(msg, 'error', 7000);
  } finally {
    rtConnecting.value = false;
  }
}

async function logoutRt() {
  try {
    rtStatus.value = await api.rutrackerLogout();
    ui.toast('Выход из RuTracker выполнен', 'info');
  } catch (e) {
    ui.toast(e instanceof Error ? e.message : String(e), 'error', 5500);
  }
}

async function clearRtSecret() {
  try {
    const view = await api.rutrackerSaveConfig(buildRtConfig(), null, true);
    rtView.value = view;
    rtPassword.value = '';
    rtStatus.value = await api.rutrackerStatus(false);
    ui.toast('Сохранённый пароль RuTracker удалён', 'info');
  } catch (e) {
    ui.toast(e instanceof Error ? e.message : String(e), 'error', 5500);
  }
}

async function loadCache() {
  try {
    cacheInfo.value = await api.cacheStats();
  } catch {
    /* ignore outside Tauri */
  }
}

async function clearCache() {
  clearingCache.value = true;
  try {
    const stats = await api.clearCache();
    cacheInfo.value = { ...(cacheInfo.value ?? { dataDir: '', root: '', entries: 0, bytes: 0, maxBytes: 0 }), ...stats };
    ui.toast('Кэш изображений очищен', 'success');
  } catch (e) {
    ui.toast(e instanceof Error ? e.message : String(e), 'error', 5500);
  } finally {
    clearingCache.value = false;
  }
}
</script>

<template>
  <div class="page settings-page">
    <header class="page-header">
      <h1>Настройки</h1>
    </header>

    <div class="tv-settings-tabs" role="tablist" aria-label="Разделы настроек">
      <button
        v-for="tab in tvSettingsTabs"
        :key="tab.key"
        class="tv-settings-tab"
        :class="{ active: tvSettingsTab === tab.key }"
        type="button"
        role="tab"
        :aria-selected="tvSettingsTab === tab.key"
        @click="tvSettingsTab = tab.key"
      >
        {{ tab.label }}
      </button>
    </div>

    <!-- Device -->
    <section class="card block tv-settings-pane" :class="{ 'tv-pane-active': tvSettingsTab === 'device' }">
      <h2><Icon name="tv" :size="18" /> Устройство</h2>
      <div class="grid-2">
        <label class="field">
          <span>Имя устройства в Jellyfin и на пульте</span>
          <div class="row-inline">
            <input v-model="deviceName" class="input" type="text" placeholder="Vesper · macOS · 4F2A" @keydown.enter="saveDeviceName" />
            <button class="btn primary" type="button" :disabled="savingDevice" @click="saveDeviceName">Сохранить</button>
          </div>
          <span class="hint">Пустое значение вернёт имя по умолчанию «Vesper · ОС · XXXX».</span>
        </label>
        <div class="info-stack">
          <div><span class="k">ID устройства</span><code>{{ session.appInfo?.deviceId }}</code></div>
          <div><span class="k">Версия</span> {{ session.appInfo?.version }}</div>
          <div><span class="k">Платформа</span> {{ session.appInfo?.platform }}</div>
          <div><span class="k">Плеер</span> {{ mpvLabel }}</div>
          <div v-if="session.appInfo && !session.appInfo.mpvAvailable" class="mpv-warning">
            <Icon name="info" :size="16" />
            <span>
              <b>mpv не найден.</b> Воспроизведение на desktop идёт через mpv. Установите: <code>brew install mpv</code>
              (macOS) или задайте <code>VESPER_MPV_PATH</code>, затем перезапустите Vesper.
            </span>
          </div>
        </div>
      </div>
    </section>

    <!-- Big Picture interface feedback -->
    <section class="card block tv-settings-pane" :class="{ 'tv-pane-active': tvSettingsTab === 'interface' }">
      <h2><Icon name="tv" :size="18" /> Интерфейс</h2>
      <p class="hint">
        Big Picture управление: звуки и вибрация помогают ориентироваться в навигации с пульта, геймпада и клавиатуры.
        Настройки сохраняются на этом устройстве.
      </p>
      <div class="bp-pref-list">
        <div class="bp-scale-card" data-focus-key="settings-ui-scale">
          <div class="bp-scale-head">
            <span class="bp-toggle-icon"><Icon name="fullscreen" :size="19" /></span>
            <span class="bp-toggle-copy">
              <b>Масштаб интерфейса</b>
              <small>Размер всех элементов Big Picture. По умолчанию 50% — на телевизоре компактнее; 100% — прежний автоматический масштаб.</small>
            </span>
            <span class="bp-scale-value">{{ uiScalePrefs.scale }}%</span>
          </div>
          <input
            class="bp-scale-range"
            type="range"
            :min="UI_SCALE_MIN"
            :max="UI_SCALE_MAX"
            :step="UI_SCALE_STEP"
            :value="uiScalePrefs.scale"
            aria-label="Масштаб интерфейса"
            data-focus-key="settings-ui-scale-range"
            @input="onUiScaleInput"
          />
          <div class="bp-scale-foot">
            <span>Меньше</span>
            <button
              class="bp-scale-reset"
              type="button"
              data-focus-key="settings-ui-scale-reset"
              @click="setUiScale(UI_SCALE_DEFAULT)"
            >
              Сбросить ({{ UI_SCALE_DEFAULT }}%)
            </button>
            <span>Больше</span>
          </div>
        </div>
        <button
          class="bp-toggle-row"
          type="button"
          role="switch"
          :aria-checked="feedbackPrefs.sound"
          data-focus-key="settings-sound"
          @click="setSoundEnabled(!feedbackPrefs.sound)"
        >
          <span class="bp-toggle-icon"><Icon name="volume" :size="19" /></span>
          <span class="bp-toggle-copy">
            <b>Звуки интерфейса</b>
            <small>Тихие отклики перемещения по меню, выбора и возврата</small>
          </span>
          <span class="bp-switch" :class="{ on: feedbackPrefs.sound }" aria-hidden="true"><i /></span>
        </button>
        <button
          class="bp-toggle-row"
          type="button"
          role="switch"
          :aria-checked="feedbackPrefs.haptics"
          data-focus-key="settings-haptics"
          @click="setHapticsEnabled(!feedbackPrefs.haptics)"
        >
          <span class="bp-toggle-icon"><Icon name="flex" :size="19" /></span>
          <span class="bp-toggle-copy">
            <b>Вибрация</b>
            <small>Отклик геймпада (dual-rumble) и поддерживаемых Android-устройств</small>
          </span>
          <span class="bp-switch" :class="{ on: feedbackPrefs.haptics }" aria-hidden="true"><i /></span>
        </button>
      </div>
      <div class="bp-pref-list bp-catalog-choice">
        <span class="bp-choice-title">Вид каталогов</span>
        <button
          class="bp-toggle-row bp-choice-row"
          type="button"
          :aria-pressed="catalogPrefs.layout === 'carousel'"
          data-focus-key="settings-catalog-carousel"
          @click="setCatalogLayout('carousel')"
        >
          <span class="bp-toggle-icon"><Icon name="carousel" :size="19" /></span>
          <span class="bp-toggle-copy">
            <b>Лента</b>
            <small>Крупные постеры в один ряд, у активного сбоку выезжает описание</small>
          </span>
          <span class="bp-choice-mark" :class="{ on: catalogPrefs.layout === 'carousel' }" aria-hidden="true">
            <Icon v-if="catalogPrefs.layout === 'carousel'" name="check" :size="16" />
          </span>
        </button>
        <button
          class="bp-toggle-row bp-choice-row"
          type="button"
          :aria-pressed="catalogPrefs.layout === 'grid'"
          data-focus-key="settings-catalog-grid"
          @click="setCatalogLayout('grid')"
        >
          <span class="bp-toggle-icon"><Icon name="grid" :size="19" /></span>
          <span class="bp-toggle-copy">
            <b>Сетка</b>
            <small>Несколько рядов постеров с вертикальной прокруткой</small>
          </span>
          <span class="bp-choice-mark" :class="{ on: catalogPrefs.layout === 'grid' }" aria-hidden="true">
            <Icon v-if="catalogPrefs.layout === 'grid'" name="check" :size="16" />
          </span>
        </button>
      </div>
    </section>

    <!-- Video scaling -->
    <section class="card block tv-settings-pane" :class="{ 'tv-pane-active': tvSettingsTab === 'video' }">
      <div class="section-head">
        <h2><Icon name="film" :size="18" /> Масштабирование видео</h2>
        <span class="badge">{{ videoScalingLabel }}</span>
      </div>
      <p class="hint">
        Как кадр видео вписывается в экран (особенно заметно на 16:10 и 4K-мониторах). Режим также
        переключается кнопкой масштаба в плеере.
      </p>
      <div class="scaling-options" role="group" aria-label="Масштабирование видео">
        <button
          v-for="opt in videoScalingOptions"
          :key="opt.value"
          class="scaling-option"
          :class="{ active: player.videoScaling === opt.value }"
          type="button"
          :aria-pressed="player.videoScaling === opt.value"
          @click="setVideoScaling(opt.value)"
        >
          <span class="scaling-title">{{ opt.label }}</span>
          <span class="scaling-desc">{{ opt.desc }}</span>
        </button>
      </div>
    </section>

    <!-- Audio leveling (night mode) -->
    <section class="card block tv-settings-pane" :class="{ 'tv-pane-active': tvSettingsTab === 'audio' }">
      <div class="section-head">
        <h2><Icon name="volume" :size="18" /> Выравнивание громкости</h2>
        <span class="badge">{{ audioLevelingLabel }}</span>
      </div>
      <p class="hint">
        Сокращает перепады между тихой речью и громкими взрывами или музыкой в фильмах и сериалах.
        Работает только при воспроизведении видео; музыка остаётся без обработки. Режим также
        переключается кнопкой в плеере.
      </p>
      <div class="scaling-options" role="group" aria-label="Выравнивание громкости">
        <button
          v-for="opt in audioLevelingOptions"
          :key="opt.value"
          class="scaling-option"
          :class="{ active: player.audioLeveling === opt.value }"
          type="button"
          :aria-pressed="player.audioLeveling === opt.value"
          @click="setAudioLeveling(opt.value)"
        >
          <span class="scaling-title">{{ opt.label }}</span>
          <span class="scaling-desc">{{ opt.desc }}</span>
        </button>
      </div>
    </section>

    <!-- Servers -->
    <section class="card block tv-settings-pane" :class="{ 'tv-pane-active': tvSettingsTab === 'servers' }">
      <div class="section-head">
        <h2><Icon name="link" :size="18" /> Серверы Jellyfin</h2>
        <button class="btn small" type="button" @click="addServer"><Icon name="plus" :size="15" /> Добавить сервер</button>
      </div>
      <div v-if="!session.servers.length" class="hint">Серверы не добавлены.</div>
      <div v-else class="server-list">
        <div v-for="s in session.servers" :key="s.id" class="server-row">
          <div class="server-info">
            <div class="server-name">
              {{ s.name }}
              <span v-if="s.active" class="badge ok">активен</span>
              <span v-if="s.serverVersion" class="badge">Jellyfin {{ s.serverVersion }}</span>
            </div>
            <div class="server-meta">{{ s.userName }} · {{ s.url }}</div>
          </div>
          <div class="server-actions">
            <button class="btn small" type="button" :disabled="!hasActiveServer || s.active || switchingId === s.id" @click="switchServer(s.id)">
              {{ s.active ? 'Текущий' : 'Переключить' }}
            </button>
            <button class="btn small danger" type="button" @click="removeServer(s.id)">Удалить</button>
          </div>
        </div>
      </div>
    </section>

    <!-- Relay -->
    <section class="card block tv-settings-pane" :class="{ 'tv-pane-active': tvSettingsTab === 'relay' }">
      <div class="section-head">
        <h2><Icon name="remote" :size="18" /> Расширенный пульт (Vesper Relay)</h2>
        <span class="badge" :class="remote.relay.connected ? 'ok' : ''">{{ remote.relay.connected ? 'подключён' : 'не подключён' }}</span>
      </div>
      <p class="hint">
        Self-hosted WebSocket-релей для расширенных команд между Vesper-клиентами. Пример запуска:
        <code>cargo run -p vesper-relay -- --port 8787</code>. Подключаться нужно к <code>ws://хост:8787/ws</code>.
        Relay проверяет токен через Jellyfin <code>/Users/Me</code>.
      </p>
      <div class="row-inline">
        <input v-model="relayUrl" class="input" type="url" placeholder="ws://127.0.0.1:8787/ws" spellcheck="false" @keydown.enter="connectRelay" />
        <button class="btn primary" type="button" :disabled="connectingRelay || !hasActiveServer" @click="connectRelay">
          {{ remote.relay.connected ? 'Переподключить' : 'Подключить' }}
        </button>
        <button v-if="remote.relay.connected" class="btn" type="button" @click="disconnectRelay">Отключить</button>
      </div>
      <div v-if="remote.relay.error" class="error-line">{{ remote.relay.error }}</div>
      <div v-if="!hasActiveServer" class="hint">Сначала войдите в сервер Jellyfin — relay проверяет подключение по вашему токену.</div>
    </section>

    <!-- qBittorrent -->
    <section class="card block tv-settings-pane" :class="{ 'tv-pane-active': tvSettingsTab === 'qb' }">
      <div class="section-head">
        <h2><Icon name="download" :size="18" /> qBittorrent</h2>
        <span v-if="qbView && qbView.secretInKeyring" class="badge ok">секрет сохранён</span>
      </div>
      <p class="hint">
        Подключение идёт из Rust-бэкенда через WebUI API v2 (без CORS). Поддерживаются qBittorrent 4.x и 5.x; пароль или
        API-ключ хранятся в системном хранилище ключей.
      </p>
      <div v-if="qbLoading" class="empty-state"><span class="spinner" /></div>
      <div v-else class="qb-form">
        <label class="field qb-url">
          <span>Адрес WebUI</span>
          <input v-model="qbBaseUrl" class="input" type="text" placeholder="http://192.168.1.10:8080" spellcheck="false" />
          <span class="hint">Без <code>/api/v2</code> — можно вставить и с ним, Vesper обрежет.</span>
        </label>
        <div class="grid-2 qb-auth-row">
          <label class="field">
            <span>Способ входа</span>
            <select v-model="qbAuthMode" class="select">
              <option value="password">Логин и пароль</option>
              <option value="api_key">API-ключ (qB 5.3+, WebAPI 2.17+)</option>
            </select>
          </label>
          <label v-if="qbAuthMode === 'password'" class="field">
            <span>Логин</span>
            <input v-model="qbUsername" class="input" type="text" autocomplete="username" spellcheck="false" />
          </label>
          <label v-else class="field">
            <span>API-ключ</span>
            <input
              v-model="qbApiKey"
              class="input"
              type="password"
              :placeholder="qbView?.hasApiKey ? 'сохранён — введите новый, чтобы заменить' : 'вставьте API-ключ'"
              autocomplete="off"
            />
          </label>
        </div>
        <label v-if="qbAuthMode === 'password'" class="field qb-password">
          <span>Пароль</span>
          <input
            v-model="qbPassword"
            class="input"
            type="password"
            :placeholder="qbView?.hasPassword ? 'сохранён — введите новый, чтобы заменить' : 'пароль WebUI'"
            autocomplete="current-password"
          />
        </label>
        <div class="grid-2 qb-meta-row">
          <label class="field">
            <span>Категория по умолчанию</span>
            <input v-model="qbDefaultCategory" class="input" type="text" placeholder="например movies" spellcheck="false" />
          </label>
          <label class="field">
            <span>Интервал опроса, мс</span>
            <input v-model.number="qbPollInterval" class="input" type="number" min="1000" max="60000" step="500" />
          </label>
        </div>
        <div class="checks">
          <label class="checkbox"><input v-model="qbDefaultPaused" type="checkbox" /> Добавлять новые раздачи на паузе</label>
          <label class="checkbox"><input v-model="qbDefaultAutoTmm" type="checkbox" /> Автоуправление категорией (autoTMM)</label>
          <label class="checkbox"><input v-model="qbAllowInvalidCerts" type="checkbox" /> Разрешить самоподписанный TLS-сертификат</label>
          <label class="checkbox"><input v-model="qbRefreshJellyfin" type="checkbox" /> Обновлять Jellyfin после завершения загрузок</label>
        </div>
        <div class="qb-actions">
          <button class="btn primary" type="button" :disabled="qbSaving" @click="saveQb(true)">Сохранить</button>
          <button class="btn" type="button" :disabled="qbTesting || qbSaving" @click="testQb">
            <span v-if="qbTesting" class="spinner" />
            <template v-else><Icon name="check" :size="15" /> Проверить соединение</template>
          </button>
          <button v-if="qbView?.hasPassword || qbView?.hasApiKey" class="btn ghost" type="button" @click="clearQbSecret">
            Забыть секрет
          </button>
        </div>
        <div v-if="qbTestResult" class="test-ok">
          <Icon name="check" :size="16" />
          qBittorrent {{ qbTestResult.appVersion }} · WebAPI {{ qbTestResult.apiVersion }} · папка по умолчанию:
          <code>{{ qbTestResult.defaultSavePath }}</code>
        </div>
        <div v-if="qbTestError" class="error-line">{{ qbTestError }}</div>
      </div>
    </section>

    <!-- RuTracker -->
    <section class="card block tv-settings-pane" :class="{ 'tv-pane-active': tvSettingsTab === 'rutracker' }">
      <div class="section-head">
        <h2><Icon name="magnet" :size="18" /> RuTracker</h2>
        <span v-if="rtStatus?.loggedIn" class="badge ok">вход выполнен</span>
        <span v-else-if="rtStatus?.configured" class="badge warn">нужен вход</span>
      </div>
      <p class="hint">
        Прямой доступ без Prowlarr: Vesper входит на rutracker.org через встроенное окно браузера
        (Cloudflare и капча проходятся в нём), парсит раздачи и умеет отслеживать серии.
        Пароль хранится в системном хранилище ключей.
      </p>
      <div v-if="rtLoading" class="empty-state"><span class="spinner" /></div>
      <div v-else class="qb-form">
        <div class="grid-2">
          <label class="field">
            <span>Адрес (зеркало)</span>
            <input v-model="rtBaseUrl" class="input" type="text" placeholder="https://rutracker.org" spellcheck="false" />
          </label>
          <label class="field">
            <span>Логин</span>
            <input v-model="rtUsername" class="input" type="text" autocomplete="username" spellcheck="false" />
          </label>
        </div>
        <label class="field">
          <span>Пароль</span>
          <input
            v-model="rtPassword"
            class="input"
            type="password"
            :placeholder="rtView?.hasPassword ? 'сохранён — введите новый, чтобы заменить' : 'пароль RuTracker'"
            autocomplete="current-password"
          />
        </label>
        <div class="grid-2">
          <label class="field">
            <span>Проверять отслеживаемое каждые, мин</span>
            <input v-model.number="rtInterval" class="input" type="number" min="5" max="1440" step="5" />
          </label>
          <label class="field">
            <span>Категория qBittorrent для RuTracker</span>
            <input v-model="rtDefaultCategory" class="input" type="text" placeholder="например series" spellcheck="false" />
          </label>
        </div>
        <div class="checks">
          <label class="checkbox"><input v-model="rtAutoCheck" type="checkbox" /> Автоматически проверять отслеживаемые сериалы</label>
          <label class="checkbox"><input v-model="rtAutoDownload" type="checkbox" /> По умолчанию скачивать новые серии</label>
        </div>
        <div class="qb-actions">
          <button class="btn primary" type="button" :disabled="rtConnecting || rtSaving" @click="connectRt">
            <span v-if="rtConnecting" class="spinner" />
            <template v-else><Icon name="link" :size="15" /> Сохранить и войти</template>
          </button>
          <button class="btn" type="button" :disabled="rtSaving || rtConnecting" @click="saveRt()">Сохранить</button>
          <button v-if="rtStatus?.loggedIn" class="btn ghost" type="button" @click="logoutRt">Выйти</button>
          <button v-if="rtView?.hasPassword" class="btn ghost" type="button" @click="clearRtSecret">
            Забыть пароль
          </button>
        </div>
        <div v-if="rtStatus?.loggedIn" class="test-ok">
          <Icon name="check" :size="16" />
          RuTracker: активная сессия{{ rtStatus.username ? ` · ${rtStatus.username}` : '' }}
        </div>
        <div v-if="rtStatus?.error" class="error-line">{{ rtStatus.error }}</div>
      </div>
    </section>

    <!-- Cache -->
    <section class="card block tv-settings-pane" :class="{ 'tv-pane-active': tvSettingsTab === 'cache' }">
      <div class="section-head">
        <h2><Icon name="library" :size="18" /> Кэш изображений</h2>
      </div>
      <div v-if="cacheInfo" class="cache-grid">
        <div><span class="k">Записей</span> {{ cacheInfo.entries }}</div>
        <div><span class="k">Занято</span> {{ formatBytes(cacheInfo.bytes) }} из {{ formatBytes(cacheInfo.maxBytes) }}</div>
        <div><span class="k">Папка</span> <code>{{ cacheInfo.root }}</code></div>
      </div>
      <div v-else class="hint">Нет данных о кэше.</div>
      <div class="qb-actions">
        <button class="btn small" type="button" @click="loadCache">Обновить</button>
        <button class="btn small danger" type="button" :disabled="clearingCache" @click="clearCache">Очистить кэш</button>
      </div>
    </section>

    <!-- About -->
    <section class="card block tv-settings-pane" :class="{ 'tv-pane-active': tvSettingsTab === 'about' }">
      <h2>О приложении</h2>
      <p class="hint">
        Vesper {{ session.appInfo?.version }} — Jellyfin-клиент с ядром на Rust и интерфейсом на Vue 3. Лицензия GPL-3.0-only.
        Данные приложения: <code>{{ session.appInfo?.dataDir }}</code>
      </p>
    </section>
  </div>
</template>

<style scoped lang="scss">
.tv-settings-tabs {
  display: none;
}
/* Catalog layout applies to the Big Picture shelves only (phones use the
   standard touch grid), so keep its choice out of the mobile settings list. */
.bp-catalog-choice {
  display: none;
}
:global(html.platform-mobile .settings-page .bp-scale-card) {
  display: none;
}
.block {
  margin-bottom: 16px;
  display: flex;
  flex-direction: column;
  gap: 12px;
}
.card h2 {
  margin: 0;
  font-size: 16.5px;
  display: inline-flex;
  align-items: center;
  gap: 8px;
}
.section-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 10px;
  flex-wrap: wrap;
}
.grid-2 {
  display: grid;
  grid-template-columns: repeat(auto-fit, minmax(250px, 1fr));
  gap: 14px;
}
.row-inline {
  display: flex;
  gap: 8px;
}
.row-inline .input {
  flex: 1;
  min-width: 0;
}
.info-stack {
  display: flex;
  flex-direction: column;
  gap: 7px;
  font-size: 13.5px;
  color: var(--text-dim);
}
.k {
  color: var(--muted);
  font-size: 12.5px;
  margin-right: 6px;
}
code {
  font-family: var(--mono);
  font-size: 12.5px;
  background: rgba(255, 255, 255, 0.07);
  padding: 1px 6px;
  border-radius: 6px;
  word-break: break-all;
}
.mpv-warning {
  display: flex;
  gap: 8px;
  align-items: flex-start;
  padding: 10px 12px;
  border-radius: 10px;
  background: rgba(255, 180, 84, 0.09);
  border: 1px solid rgba(255, 180, 84, 0.3);
  color: #ffd59e;
  font-size: 13px;
  line-height: 1.5;
  margin-top: 4px;
}
.server-list {
  display: flex;
  flex-direction: column;
  gap: 8px;
}
.server-row {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 10px;
  padding: 10px 12px;
  border-radius: 12px;
  background: var(--surface);
  border: 1px solid var(--border);
  flex-wrap: wrap;
}
.server-name {
  display: flex;
  align-items: center;
  gap: 8px;
  font-weight: 650;
  flex-wrap: wrap;
}
.server-meta {
  font-size: 12.5px;
  color: var(--muted);
  word-break: break-all;
}
.server-actions {
  display: flex;
  gap: 6px;
}
.qb-form {
  display: flex;
  flex-direction: column;
  gap: 13px;
}
.checks {
  display: flex;
  flex-direction: column;
  gap: 7px;
}
.qb-actions {
  display: flex;
  gap: 8px;
  flex-wrap: wrap;
  align-items: center;
}
.test-ok {
  display: flex;
  align-items: center;
  gap: 8px;
  flex-wrap: wrap;
  padding: 9px 12px;
  border-radius: 10px;
  border: 1px solid rgba(74, 222, 128, 0.3);
  background: rgba(74, 222, 128, 0.08);
  color: #b8f5cf;
  font-size: 13.5px;
}
.error-line {
  padding: 8px 11px;
  border-radius: 10px;
  border: 1px solid rgba(255, 92, 122, 0.35);
  background: rgba(255, 92, 122, 0.09);
  color: #ffb3c1;
  font-size: 13px;
  word-break: break-word;
}
.cache-grid {
  display: flex;
  flex-direction: column;
  gap: 6px;
  font-size: 13.5px;
  color: var(--text-dim);
}
.about p {
  margin: 0;
}
.scaling-options {
  display: grid;
  grid-template-columns: repeat(auto-fit, minmax(190px, 1fr));
  gap: 8px;
}
.scaling-option {
  display: flex;
  flex-direction: column;
  align-items: flex-start;
  gap: 3px;
  padding: 10px 12px;
  border-radius: 12px;
  border: 1px solid var(--border);
  background: var(--surface);
  color: var(--text-dim);
  text-align: left;
  cursor: pointer;
  transition:
    background 0.2s ease,
    border-color 0.2s ease,
    color 0.2s ease;
}
.scaling-option:hover {
  background: var(--surface-hover);
  color: var(--text);
}
.scaling-option.active {
  background: var(--accent-soft);
  border-color: rgba(124, 140, 255, 0.45);
  color: var(--text);
}
.scaling-title {
  font-size: 14px;
  font-weight: 650;
}
.scaling-option.active .scaling-title {
  color: var(--accent-strong);
}
.scaling-desc {
  font-size: 12px;
  color: var(--muted);
  line-height: 1.35;
}

/* Android TV: section tabs over a flat single-pane canvas (no card boxes) */
:global(html.platform-bigpicture .settings-page) {
  display: flex;
  flex-direction: column;
  align-items: stretch;
  max-width: none;
  overflow: hidden;
  padding: 0 28px 18px;
}
:global(html.platform-bigpicture .settings-page .page-header) {
  margin: 0 0 4px;
  flex: none;
}
:global(html.platform-bigpicture .settings-page .page-header h1) {
  font-size: 28px;
}
:global(html.platform-bigpicture .settings-page .tv-settings-tabs) {
  display: flex;
  align-items: center;
  gap: 12px;
  flex: none;
  height: 42px;
  margin-bottom: 10px;
  border-bottom: 1px solid rgba(255, 255, 255, 0.08);
  overflow-x: auto;
  scrollbar-width: none;
}
:global(html.platform-bigpicture .settings-page .tv-settings-tabs::-webkit-scrollbar) {
  display: none;
}
:global(html.platform-bigpicture .settings-page .tv-settings-tab) {
  height: 42px;
  padding: 0 8px 2px;
  border: none;
  border-bottom: 2px solid transparent;
  border-radius: 0;
  background: transparent;
  color: rgba(255, 255, 255, 0.56);
  font-size: 12.5px;
  font-weight: 650;
  letter-spacing: 0.05em;
  text-transform: uppercase;
  white-space: nowrap;
}
:global(html.platform-bigpicture .settings-page .tv-settings-tab.active) {
  color: #fff;
  border-bottom-color: var(--accent);
}
:global(html.platform-bigpicture .settings-page .block) {
  display: none;
  flex: 1 1 auto;
  min-height: 0;
  margin: 0 -4px;
  padding: 2px 4px 16px;
  border: none;
  border-radius: 0;
  background: transparent;
  overflow-y: auto;
  overflow-x: hidden;
  scroll-padding: 18px;
  scrollbar-width: none;
  gap: 9px;
}
:global(html.platform-bigpicture .settings-page .bp-pref-list) {
  display: grid;
  grid-template-columns: repeat(2, minmax(0, 1fr));
  align-items: stretch;
  gap: clamp(10px, calc(var(--bp-vw, 100vw) * 0.01), 18px);
  max-width: none;
}
:global(html.platform-bigpicture .settings-page .bp-pref-list .bp-toggle-row) {
  min-height: clamp(54px, calc(var(--bp-vh, 100vh) * 0.085), 76px);
  padding: 10px 16px;
}
:global(html.platform-bigpicture .settings-page .bp-pref-list .bp-toggle-row + .bp-toggle-row) {
  margin-top: 0;
}
:global(html.bp-compact.platform-bigpicture .settings-page .bp-pref-list) {
  grid-template-columns: 1fr;
}
:global(html.platform-bigpicture .settings-page .block::-webkit-scrollbar) {
  display: none;
}
:global(html.platform-bigpicture .settings-page .block.tv-pane-active) {
  display: flex;
  flex-direction: column;
}
:global(html.platform-bigpicture .settings-page .card h2),
:global(html.platform-bigpicture .settings-page .section-head h2) {
  display: none;
}
:global(html.platform-bigpicture .settings-page .block > .hint) {
  display: none;
}
:global(html.platform-bigpicture .settings-page .section-head) {
  flex-wrap: nowrap;
  justify-content: flex-end;
  min-height: 26px;
  margin-bottom: 2px;
}
:global(html.platform-bigpicture .settings-page .field .hint) {
  font-size: 11.5px;
  line-height: 1.3;
}
:global(html.platform-bigpicture .settings-page .input),
:global(html.platform-bigpicture .settings-page .select) {
  min-height: 38px;
  padding: 6px 10px;
  font-size: 13.5px;
}
:global(html.platform-bigpicture .settings-page .btn) {
  min-height: 38px;
  padding: 6px 12px;
  font-size: 13px;
}
:global(html.platform-bigpicture .settings-page .btn.small) {
  min-height: 32px;
  padding: 4px 10px;
  font-size: 12.5px;
}
:global(html.platform-bigpicture .settings-page .grid-2) {
  grid-template-columns: repeat(2, minmax(0, 1fr));
  gap: 8px 18px;
  align-items: start;
}
:global(html.platform-bigpicture .settings-page .field > span) {
  font-size: 12.5px;
}
:global(html.platform-bigpicture .settings-page .row-inline) {
  gap: 8px;
}
:global(html.platform-bigpicture .settings-page .info-stack),
:global(html.platform-bigpicture .settings-page .cache-grid) {
  font-size: 13.5px;
  gap: 5px;
}
:global(html.platform-bigpicture .settings-page .hint) {
  font-size: 12.5px;
}
:global(html.platform-bigpicture .settings-page .scaling-options) {
  grid-template-columns: repeat(3, minmax(0, 1fr));
  gap: 16px;
  margin-top: 6px;
}
:global(html.platform-bigpicture .settings-page .scaling-option) {
  padding: 8px 0 10px;
  border: none;
  border-bottom: 2px solid rgba(255, 255, 255, 0.12);
  border-radius: 0;
  background: transparent;
}
:global(html.platform-bigpicture .settings-page .scaling-option.active) {
  background: transparent;
  border-bottom-color: var(--accent);
}
:global(html.platform-bigpicture .settings-page .scaling-desc) {
  font-size: 11.5px;
}
:global(html.platform-bigpicture .settings-page .server-list) {
  gap: 0;
}
:global(html.platform-bigpicture .settings-page .server-row) {
  padding: 10px 2px;
  border: none;
  border-bottom: 1px solid var(--border);
  border-radius: 0;
  background: transparent;
}
:global(html.platform-bigpicture .settings-page .server-meta) {
  font-size: 12px;
}
:global(html.platform-bigpicture .settings-page .qb-form) {
  display: grid;
  grid-template-columns: minmax(0, 1fr) minmax(0, 1fr);
  gap: 6px 18px;
  align-items: start;
}
:global(html.platform-bigpicture .settings-page .qb-form > .qb-url) {
  grid-column: 1;
}
:global(html.platform-bigpicture .settings-page .qb-form > .qb-auth-row) {
  grid-column: 2;
}
:global(html.platform-bigpicture .settings-page .qb-form > .qb-password),
:global(html.platform-bigpicture .settings-page .qb-form > .qb-meta-row),
:global(html.platform-bigpicture .settings-page .qb-form > .checks),
:global(html.platform-bigpicture .settings-page .qb-form > .qb-actions),
:global(html.platform-bigpicture .settings-page .qb-form > .test-ok),
:global(html.platform-bigpicture .settings-page .qb-form > .error-line) {
  grid-column: 1 / -1;
}
:global(html.platform-bigpicture .settings-page .qb-auth-row) {
  gap: 10px;
}
:global(html.platform-bigpicture .settings-page .qb-meta-row) {
  gap: 10px 18px;
}
:global(html.platform-bigpicture .settings-page .checks) {
  display: grid;
  grid-template-columns: repeat(2, minmax(0, 1fr));
  gap: 2px 18px;
}
:global(html.platform-bigpicture .settings-page .checkbox) {
  min-height: 28px;
  font-size: 12.5px;
}
:global(html.platform-bigpicture .settings-page .qb-actions) {
  gap: 6px;
}
:global(html.platform-bigpicture .settings-page .test-ok),
:global(html.platform-bigpicture .settings-page .error-line) {
  padding: 7px 10px;
  font-size: 12.5px;
}
:global(html.platform-bigpicture .settings-page .about p) {
  max-width: 760px;
  line-height: 1.5;
}
</style>
