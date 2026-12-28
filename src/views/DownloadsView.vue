<script lang="ts">
import { reactive } from 'vue';

type SpeedSample = { t: number; down: number; up: number };

// Keep a short live speed history across route changes during this session.
const speedHistory = reactive<SpeedSample[]>([]);
const SPEED_HISTORY_LIMIT = 48;
</script>

<script setup lang="ts">
import { computed, nextTick, onMounted, onUnmounted, ref } from 'vue';
import { useRouter } from 'vue-router';
import Icon from '@/components/Icon.vue';
import { api } from '@/lib/api';
import { formatBytes, formatSpeed } from '@/lib/format';
import type { QbCategory, QbConfigView, QbTorrent } from '@/lib/types';
import { useUiStore } from '@/stores/ui';

const router = useRouter();
const ui = useUiStore();

const configView = ref<QbConfigView | null>(null);
const torrents = ref<QbTorrent[]>([]);
const categories = ref<QbCategory[]>([]);
const loading = ref(true);
const refreshing = ref(false);
const error = ref<string | null>(null);
const search = ref('');
const filter = ref<'all' | 'downloading' | 'done' | 'paused'>('all');
const confirmHash = ref<string | null>(null);
const confirmTimer = ref<number | undefined>(undefined);
const busyHashes = ref<Set<string>>(new Set());
const expanded = ref<string | null>(null);
const speedMetric = ref<'down' | 'up'>('down');
type TvDownloadsTab = 'list' | 'speed';
const tvDownloadsTab = ref<TvDownloadsTab>('list');

const addOpen = ref(false);
const addTab = ref<'magnet' | 'file'>('magnet');
const magnet = ref('');
const fileInput = ref<HTMLInputElement | null>(null);
const pickedFile = ref<{ name: string; base64: string } | null>(null);
const addCategory = ref('');
const addPaused = ref(false);
const addAutoTmm = ref(true);
const adding = ref(false);
const addError = ref<string | null>(null);
const modalRef = ref<HTMLElement | null>(null);
let dialogReturnFocus: HTMLElement | null = null;

function onGlobalKeydown(event: KeyboardEvent): void {
  if (event.key === 'Escape' && addOpen.value) {
    event.preventDefault();
    closeAddDialog();
  }
}

let pollTimer: number | undefined;
let polling = false;

const CHART_W = 600;
const CHART_H = 180;
const CHART_PAD_X = 8;
const CHART_PAD_Y = 16;

const configured = computed(() => !!configView.value?.config.baseUrl?.trim());

const pausedStates = new Set(['pausedDL', 'pausedUP', 'stoppedDL', 'stoppedUP']);
const doneStates = new Set(['uploading', 'forcedUP', 'stalledUP', 'pausedUP', 'stoppedUP']);

function isDownloading(t: QbTorrent): boolean {
  return !isDone(t) && !pausedStates.has(t.state);
}

const filtered = computed(() => {
  const term = search.value.trim().toLowerCase();
  return torrents.value.filter((t) => {
    if (term && !t.name.toLowerCase().includes(term)) return false;
    if (filter.value === 'downloading') return isDownloading(t);
    if (filter.value === 'done') return isDone(t);
    if (filter.value === 'paused') return pausedStates.has(t.state);
    return true;
  });
});

const counts = computed(() => ({
  all: torrents.value.length,
  downloading: torrents.value.filter(isDownloading).length,
  done: torrents.value.filter(isDone).length,
  paused: torrents.value.filter((t) => pausedStates.has(t.state)).length,
}));

const totals = computed(() => {
  let seeds = 0;
  let peers = 0;
  let downloaded = 0;
  let uploaded = 0;
  let elapsed = 0;
  let down = 0;
  let up = 0;
  let eta = 0;
  for (const t of torrents.value) {
    seeds += t.num_seeds || 0;
    peers += t.num_leechs || 0;
    downloaded += t.completed || 0;
    uploaded += t.uploaded ?? 0;
    if (!isPausedState(t.state)) {
      down += t.dlspeed || 0;
      up += t.upspeed || 0;
      if (!isDone(t) && (t.time_active ?? 0) > elapsed) elapsed = t.time_active ?? 0;
      if (!isDone(t) && t.eta > 0 && t.eta < 8640000) {
        eta = eta === 0 ? t.eta : Math.min(eta, t.eta);
      }
    }
  }
  return { seeds, peers, downloaded, uploaded, elapsed, down, up, eta };
});

function stateLabel(state: string): string {
  switch (state) {
    case 'metaDL':
      return 'Получение метаданных';
    case 'queuedDL':
      return 'В очереди';
    case 'queuedUP':
      return 'Готово';
    case 'downloading':
    case 'forcedDL':
    case 'stalledDL':
      return 'Скачивается';
    case 'checkingDL':
    case 'checkingUP':
    case 'checkingResumeData':
      return 'Проверка';
    case 'moving':
      return 'Перемещение';
    case 'uploading':
    case 'forcedUP':
    case 'stalledUP':
      return 'Раздаётся';
    case 'pausedDL':
    case 'stoppedDL':
      return 'Пауза';
    case 'pausedUP':
    case 'stoppedUP':
      return 'Завершено';
    case 'error':
    case 'missingFiles':
      return 'Ошибка';
    default:
      return state || 'Неизвестно';
  }
}

function isPausedState(state: string): boolean {
  return pausedStates.has(state);
}

function isDone(t: QbTorrent): boolean {
  return t.progress >= 1 || doneStates.has(t.state);
}

function isError(t: QbTorrent): boolean {
  return t.state === 'error' || t.state === 'missingFiles';
}

function rowIcon(t: QbTorrent): string {
  if (isError(t)) return 'info';
  if (isPausedState(t.state)) return 'pause';
  if (isDone(t)) return 'check';
  return 'download';
}

function liveSpeed(value: number): string {
  return value > 0 ? formatSpeed(value) : '0 Б/с';
}

function formatDuration(seconds: number | null | undefined): string {
  if (seconds == null || seconds <= 0 || seconds >= 8640000) return '—';
  const total = Math.round(seconds);
  const d = Math.floor(total / 86400);
  const h = Math.floor((total % 86400) / 3600);
  const m = Math.floor((total % 3600) / 60);
  const s = total % 60;
  if (d > 0) return `${d} д ${h} ч`;
  if (h > 0) return m > 0 ? `${h} ч ${m} мин` : `${h} ч`;
  if (m > 0) return s > 0 ? `${m} мин ${s} с` : `${m} мин`;
  return `${s} с`;
}

function leftLabel(t: QbTorrent): string {
  if (isError(t)) return 'Ошибка';
  if (isPausedState(t.state)) return 'Пауза';
  if (isDone(t)) return 'Готово';
  if (t.state === 'metaDL') return 'Метаданные';
  if (t.state === 'queuedDL' || t.state === 'queuedUP') return 'В очереди';
  return formatDuration(t.eta);
}

function addedLabel(seconds: number): string {
  if (!seconds || seconds <= 0) return '—';
  const date = new Date(seconds * 1000);
  return date.toLocaleString('ru-RU', {
    day: '2-digit',
    month: 'short',
    year: 'numeric',
    hour: '2-digit',
    minute: '2-digit',
  });
}

function recordSpeed(list: QbTorrent[]) {
  const down = list.reduce((sum, t) => sum + (t.dlspeed || 0), 0);
  const up = list.reduce((sum, t) => sum + (t.upspeed || 0), 0);
  const now = Date.now();
  const last = speedHistory[speedHistory.length - 1];
  if (last && now - last.t > 60_000) speedHistory.length = 0;
  speedHistory.push({ t: now, down, up });
  while (speedHistory.length > SPEED_HISTORY_LIMIT) speedHistory.shift();
}

function smoothLine(points: { x: number; y: number }[]): string {
  if (!points.length) return '';
  if (points.length === 1) return `M ${points[0].x.toFixed(1)} ${points[0].y.toFixed(1)}`;
  let d = `M ${points[0].x.toFixed(1)} ${points[0].y.toFixed(1)}`;
  for (let i = 0; i < points.length - 1; i += 1) {
    const p0 = points[i - 1] ?? points[i];
    const p1 = points[i];
    const p2 = points[i + 1];
    const p3 = points[i + 2] ?? p2;
    const c1x = p1.x + (p2.x - p0.x) / 6;
    const c1y = p1.y + (p2.y - p0.y) / 6;
    const c2x = p2.x - (p3.x - p1.x) / 6;
    const c2y = p2.y - (p3.y - p1.y) / 6;
    d +=
      ` C ${c1x.toFixed(1)} ${c1y.toFixed(1)},` +
      ` ${c2x.toFixed(1)} ${c2y.toFixed(1)},` +
      ` ${p2.x.toFixed(1)} ${p2.y.toFixed(1)}`;
  }
  return d;
}

const chartGeometry = computed(() => {
  const key = speedMetric.value;
  let values = speedHistory.map((sample) => sample[key]);
  if (!values.length) {
    values = [key === 'down' ? totals.value.down : totals.value.up];
  }
  const recent = values.slice(-SPEED_HISTORY_LIMIT);
  if (recent.length === 1) recent.push(recent[0]);
  const count = recent.length;
  const max = Math.max(...recent, 0);
  const ceiling = max > 0 ? max * 1.15 : 1;
  const points = recent.map((value, index) => {
    const x = CHART_PAD_X + (index * (CHART_W - CHART_PAD_X * 2)) / Math.max(1, count - 1);
    const ratio = Math.min(1, Math.max(0, value / ceiling));
    const y = CHART_H - CHART_PAD_Y - ratio * (CHART_H - CHART_PAD_Y * 2);
    return { x, y };
  });
  const line = smoothLine(points);
  const first = points[0];
  const last = points[points.length - 1];
  const area = `${line} L ${last.x.toFixed(1)} ${CHART_H} L ${first.x.toFixed(1)} ${CHART_H} Z`;
  return {
    line,
    area,
    dotLeft: `${(last.x / CHART_W) * 100}%`,
    dotTop: `${(last.y / CHART_H) * 100}%`,
  };
});

function toggleExpand(hash: string) {
  expanded.value = expanded.value === hash ? null : hash;
}

async function loadConfig() {
  try {
    configView.value = await api.qbGetConfig();
    if (configView.value) {
      addPaused.value = configView.value.config.defaultPaused;
      addAutoTmm.value = configView.value.config.defaultAutoTmm;
      addCategory.value = configView.value.config.defaultCategory ?? '';
      pollTimer = window.setInterval(() => {
        if (configView.value?.config.baseUrl) void poll(false);
      }, Math.max(1000, configView.value.config.pollIntervalMs || 2000));
    }
  } catch (e) {
    error.value = e instanceof Error ? e.message : String(e);
  } finally {
    loading.value = false;
  }
}

async function poll(showSpinner: boolean) {
  if (polling || !configured.value) return;
  const hidden = typeof document !== 'undefined' && document.hidden;
  if (hidden && !showSpinner) return;
  polling = true;
  if (showSpinner) refreshing.value = true;
  try {
    const list = await api.qbTorrents();
    torrents.value = list;
    recordSpeed(list);
    error.value = null;
  } catch (e) {
    error.value = e instanceof Error ? e.message : String(e);
  } finally {
    polling = false;
    if (showSpinner) refreshing.value = false;
  }
}

async function loadCategories() {
  try {
    categories.value = await api.qbCategories();
  } catch {
    categories.value = [];
  }
}

async function refreshAll() {
  await poll(true);
  await loadCategories();
}

onMounted(async () => {
  window.addEventListener('keydown', onGlobalKeydown);
  await loadConfig();
  if (configured.value) {
    await refreshAll();
  }
});

onUnmounted(() => {
  window.removeEventListener('keydown', onGlobalKeydown);
  if (pollTimer) window.clearInterval(pollTimer);
  if (confirmTimer.value) window.clearTimeout(confirmTimer.value);
});

function withBusy(hash: string, fn: () => Promise<void>) {
  busyHashes.value = new Set(busyHashes.value).add(hash);
  void fn().finally(() => {
    const next = new Set(busyHashes.value);
    next.delete(hash);
    busyHashes.value = next;
  });
}

function togglePause(t: QbTorrent) {
  withBusy(t.hash, async () => {
    try {
      if (isPausedState(t.state)) await api.qbResume([t.hash]);
      else await api.qbPause([t.hash]);
      await poll(false);
    } catch (e) {
      ui.toast(e instanceof Error ? e.message : String(e), 'error', 5500);
    }
  });
}

function askDelete(hash: string) {
  confirmHash.value = hash;
  expanded.value = hash;
  if (confirmTimer.value) window.clearTimeout(confirmTimer.value);
  confirmTimer.value = window.setTimeout(() => {
    if (confirmHash.value === hash) confirmHash.value = null;
  }, 4000);
}

function doDelete(t: QbTorrent, deleteFiles: boolean) {
  confirmHash.value = null;
  withBusy(t.hash, async () => {
    try {
      await api.qbDelete([t.hash], deleteFiles);
      ui.toast(deleteFiles ? 'Раздача удалена вместе с файлами' : 'Раздача убрана из списка', 'success');
      await poll(false);
    } catch (e) {
      ui.toast(e instanceof Error ? e.message : String(e), 'error', 5500);
    }
  });
}

async function changeCategory(t: QbTorrent, category: string) {
  try {
    await api.qbSetCategory([t.hash], category);
    t.category = category;
  } catch (e) {
    ui.toast(e instanceof Error ? e.message : String(e), 'error', 5500);
  }
}

function openAddDialog() {
  addError.value = null;
  magnet.value = '';
  pickedFile.value = null;
  addCategory.value = configView.value?.config.defaultCategory ?? '';
  addPaused.value = configView.value?.config.defaultPaused ?? false;
  addAutoTmm.value = configView.value?.config.defaultAutoTmm ?? true;
  addTab.value = 'magnet';
  dialogReturnFocus = document.activeElement instanceof HTMLElement ? document.activeElement : null;
  addOpen.value = true;
  void loadCategories();
  void nextTick(() => {
    const first = modalRef.value?.querySelector<HTMLElement>('textarea, input:not([type="hidden"]), select, button');
    first?.focus({ preventScroll: true });
  });
}

function closeAddDialog() {
  if (adding.value) return;
  addOpen.value = false;
  const target = dialogReturnFocus;
  dialogReturnFocus = null;
  void nextTick(() => {
    if (target?.isConnected) target.focus({ preventScroll: true });
  });
}

async function pickFile() {
  fileInput.value?.click();
}

async function onFilePicked(event: Event) {
  const input = event.target as HTMLInputElement;
  const file = input.files?.[0];
  addError.value = null;
  if (!file) return;
  if (file.size > 8 * 1024 * 1024) {
    addError.value = 'Файл .torrent слишком большой (максимум 8 МБ)';
    return;
  }
  try {
    const buffer = await file.arrayBuffer();
    const bytes = new Uint8Array(buffer);
    let binary = '';
    const chunk = 0x8000;
    for (let i = 0; i < bytes.length; i += chunk) {
      binary += String.fromCharCode(...bytes.subarray(i, i + chunk));
    }
    pickedFile.value = { name: file.name, base64: btoa(binary) };
  } catch (e) {
    addError.value = `Не удалось прочитать файл: ${e instanceof Error ? e.message : String(e)}`;
  } finally {
    input.value = '';
  }
}

async function submitAdd() {
  if (adding.value) return;
  addError.value = null;
  adding.value = true;
  try {
    let result;
    if (addTab.value === 'magnet') {
      if (!magnet.value.trim()) throw new Error('Вставьте magnet-ссылку');
      result = await api.qbAddMagnet(magnet.value.trim(), addCategory.value || null, addPaused.value, addAutoTmm.value);
    } else {
      if (!pickedFile.value) throw new Error('Выберите .torrent файл');
      result = await api.qbAddTorrentFile(
        pickedFile.value.name,
        pickedFile.value.base64,
        addCategory.value || null,
        addPaused.value,
        addAutoTmm.value,
      );
    }
    if (result.status === 'added') {
      ui.toast('Раздача добавлена в qBittorrent', 'success');
      addOpen.value = false;
      await poll(false);
    } else if (result.status === 'duplicate') {
      addError.value = result.message ?? 'Такая раздача уже есть в qBittorrent';
    } else {
      addError.value = result.message ?? 'qBittorrent отклонил раздачу';
    }
  } catch (e) {
    addError.value = e instanceof Error ? e.message : String(e);
  } finally {
    adding.value = false;
  }
}

async function refreshJellyfin() {
  try {
    await api.refreshLibrary();
    ui.toast('Запрошено обновление библиотеки Jellyfin', 'success');
  } catch (e) {
    ui.toast(e instanceof Error ? e.message : String(e), 'error', 5500);
  }
}

function goSettings() {
  void router.push({ name: 'settings' });
}
</script>

<template>
  <div class="page downloads-page">
    <header class="page-header downloads-head">
      <h1>Загрузки</h1>
      <div v-if="configured && !loading" class="tv-downloads-tabs" role="tablist" aria-label="Разделы загрузок">
        <button
          class="tv-downloads-tab"
          :class="{ active: tvDownloadsTab === 'list' }"
          type="button"
          role="tab"
          :aria-selected="tvDownloadsTab === 'list'"
          @click="tvDownloadsTab = 'list'"
        >
          Раздачи
        </button>
        <button
          class="tv-downloads-tab"
          :class="{ active: tvDownloadsTab === 'speed' }"
          type="button"
          role="tab"
          :aria-selected="tvDownloadsTab === 'speed'"
          @click="tvDownloadsTab = 'speed'"
        >
          Скорость
        </button>
      </div>
      <div v-if="configured" class="head-actions">
        <button class="ghost-action" type="button" :disabled="refreshing" title="Обновить список" @click="refreshAll">
          <span v-if="refreshing" class="spinner" />
          <Icon v-else name="refresh" :size="16" />
          <span>Обновить</span>
        </button>
        <button class="ghost-action" type="button" title="POST /Library/Refresh в Jellyfin" @click="refreshJellyfin">
          <Icon name="film" :size="16" />
          <span>Jellyfin</span>
        </button>
        <button class="btn primary small" type="button" @click="openAddDialog">
          <Icon name="plus" :size="15" /> Добавить
        </button>
      </div>
    </header>

    <div v-if="loading" class="empty-state"><span class="spinner" /></div>

    <div v-else-if="!configured" class="card not-configured">
      <Icon name="download" :size="30" />
      <h3>qBittorrent не подключён</h3>
      <p class="hint">
        Укажите адрес WebUI qBittorrent и способ входа в настройках. Пароль или API-ключ сохраняются в системном
        хранилище ключей.
      </p>
      <button class="btn primary" type="button" @click="goSettings">Открыть настройки</button>
    </div>

    <template v-else>
      <div v-if="error" class="error-banner" :class="{ 'tv-pane-hidden': tvDownloadsTab !== 'list' }">
        <span>{{ error }}</span>
        <button class="btn small" type="button" @click="refreshAll">Повторить</button>
      </div>

      <div class="toolbar" :class="{ 'tv-pane-hidden': tvDownloadsTab !== 'list' }">
        <div class="filters" role="tablist" aria-label="Фильтр раздач">
          <button
            v-for="f in (['all', 'downloading', 'done', 'paused'] as const)"
            :key="f"
            class="filter-tab"
            :class="{ active: filter === f }"
            type="button"
            role="tab"
            :aria-selected="filter === f"
            @click="filter = f"
          >
            {{ f === 'all' ? 'Все' : f === 'downloading' ? 'Скачиваются' : f === 'done' ? 'Завершённые' : 'На паузе' }}
            <span class="filter-count">{{ counts[f] }}</span>
          </button>
        </div>
        <input v-model="search" class="input search" type="search" placeholder="Поиск по названию…" />
      </div>

      <div
        v-if="!torrents.length && !error"
        class="empty-state"
        :class="{ 'tv-pane-hidden': tvDownloadsTab !== 'list' }"
      >
        <Icon name="download" :size="30" />
        <h3>Раздач пока нет</h3>
        <p>Добавьте magnet-ссылку или .torrent — прогресс появится здесь.</p>
        <button class="btn primary" type="button" @click="openAddDialog"><Icon name="plus" :size="15" /> Добавить раздачу</button>
      </div>

      <div
        v-else-if="!filtered.length"
        class="empty-state"
        :class="{ 'tv-pane-hidden': tvDownloadsTab !== 'list' }"
      >
        <h3>Ничего не найдено</h3>
        <p>Измените фильтр или поисковый запрос.</p>
      </div>

      <template v-else>
        <div class="torrent-table" :class="{ 'tv-pane-hidden': tvDownloadsTab !== 'list' }">
          <div class="torrent-head" aria-hidden="true">
            <span>Название</span>
            <span>Прогресс</span>
            <span>Размер</span>
            <span>Осталось</span>
            <span class="cell-num">Сиды</span>
            <span class="cell-num">Пиры</span>
            <span></span>
          </div>

          <div class="torrent-body">
            <div
              v-for="t in filtered"
              :key="t.hash"
              class="torrent-entry"
              :class="{ expanded: expanded === t.hash }"
            >
              <div
                class="torrent-row"
                :class="{ done: isDone(t), paused: isPausedState(t.state), error: isError(t) }"
                @click="toggleExpand(t.hash)"
              >
                <div class="col-name">
                  <span class="row-icon" :title="stateLabel(t.state)">
                    <Icon :name="rowIcon(t)" :size="13" />
                  </span>
                  <span class="torrent-name" :title="t.name">{{ t.name }}</span>
                </div>

                <div class="col-progress">
                  <div
                    class="row-progress"
                    role="progressbar"
                    :aria-valuenow="Math.round(t.progress * 100)"
                    aria-valuemin="0"
                    aria-valuemax="100"
                    :title="`${(t.progress * 100).toFixed(1)}%`"
                  >
                    <i :style="{ width: `${Math.round(t.progress * 100)}%` }" />
                  </div>
                </div>

                <div class="col-size">{{ formatBytes(t.size) }}</div>
                <div class="col-time">{{ leftLabel(t) }}</div>
                <div class="col-seeds cell-num">{{ t.num_seeds }}</div>
                <div class="col-peers cell-num">{{ t.num_leechs }}</div>

                <div class="col-actions" @click.stop>
                  <button
                    class="row-btn"
                    type="button"
                    :disabled="busyHashes.has(t.hash)"
                    :title="isPausedState(t.state) ? 'Продолжить' : 'Пауза'"
                    :aria-label="isPausedState(t.state) ? 'Продолжить' : 'Пауза'"
                    @click="togglePause(t)"
                  >
                    <Icon :name="isPausedState(t.state) ? 'play' : 'pause'" :size="14" />
                  </button>
                  <button
                    class="row-btn danger"
                    type="button"
                    :disabled="busyHashes.has(t.hash)"
                    title="Удалить раздачу"
                    aria-label="Удалить раздачу"
                    @click="askDelete(t.hash)"
                  >
                    <Icon name="trash" :size="14" />
                  </button>
                  <button
                    class="row-btn chev"
                    type="button"
                    :aria-expanded="expanded === t.hash"
                    :title="expanded === t.hash ? 'Свернуть' : 'Подробнее'"
                    :aria-label="expanded === t.hash ? 'Свернуть' : 'Подробнее'"
                    @click="toggleExpand(t.hash)"
                  >
                    <Icon name="right" :size="14" />
                  </button>
                </div>
              </div>

              <div v-if="expanded === t.hash" class="torrent-detail" @click.stop>
                <div class="detail-grid">
                  <label class="detail-field">
                    <span>Категория</span>
                    <select
                      class="detail-select"
                      :value="t.category"
                      :disabled="busyHashes.has(t.hash)"
                      @change="changeCategory(t, ($event.target as HTMLSelectElement).value)"
                    >
                      <option value="">Без категории</option>
                      <option v-for="c in categories" :key="c.name" :value="c.name">{{ c.name }}</option>
                      <option v-if="t.category && !categories.some((c) => c.name === t.category)" :value="t.category">
                        {{ t.category }}
                      </option>
                    </select>
                  </label>

                  <div class="detail-field">
                    <span>Прогресс</span>
                    <b>{{ (t.progress * 100).toFixed(1) }}% · {{ formatBytes(t.completed) }} из {{ formatBytes(t.size) }}</b>
                  </div>

                  <div class="detail-field">
                    <span>Скорость</span>
                    <b>↓ {{ liveSpeed(t.dlspeed) }} · ↑ {{ liveSpeed(t.upspeed) }}</b>
                  </div>

                  <div class="detail-field">
                    <span>Ратио</span>
                    <b>{{ t.ratio.toFixed(2) }}</b>
                  </div>

                  <div class="detail-field">
                    <span>Статус</span>
                    <b>{{ stateLabel(t.state) }}</b>
                  </div>

                  <div class="detail-field">
                    <span>Добавлено</span>
                    <b>{{ addedLabel(t.added_on) }}</b>
                  </div>

                  <div class="detail-field wide">
                    <span>Путь сохранения</span>
                    <code :title="t.save_path">{{ t.save_path || '—' }}</code>
                  </div>
                </div>

                <div v-if="confirmHash === t.hash" class="delete-confirm">
                  <span>Удалить раздачу?</span>
                  <button class="btn small danger" type="button" :disabled="busyHashes.has(t.hash)" @click="doDelete(t, true)">
                    С файлами
                  </button>
                  <button class="btn small" type="button" :disabled="busyHashes.has(t.hash)" @click="doDelete(t, false)">
                    Из списка
                  </button>
                  <button class="btn small ghost" type="button" @click="confirmHash = null">Отмена</button>
                </div>
              </div>
            </div>
          </div>
        </div>

        <section
          v-if="torrents.length"
          class="transfer-panel"
          :class="{ 'tv-pane-hidden': tvDownloadsTab !== 'speed' }"
        >
          <div class="transfer-head">
            <span class="eyebrow">Скорость передачи</span>
            <div class="speed-toggle" role="tablist" aria-label="Показатель графика">
              <button
                class="speed-toggle-btn"
                :class="{ active: speedMetric === 'down' }"
                type="button"
                role="tab"
                :aria-selected="speedMetric === 'down'"
                @click="speedMetric = 'down'"
              >
                <i class="metric-dot down" />Загрузка
              </button>
              <button
                class="speed-toggle-btn"
                :class="{ active: speedMetric === 'up' }"
                type="button"
                role="tab"
                :aria-selected="speedMetric === 'up'"
                @click="speedMetric = 'up'"
              >
                <i class="metric-dot up" />Отдача
              </button>
            </div>
            <div class="speed-now">
              <span class="eyebrow">Загрузка / отдача в секунду</span>
              <div class="speed-values">
                <span class="speed-value">↓ {{ liveSpeed(totals.down) }}</span>
                <span class="speed-value">↑ {{ liveSpeed(totals.up) }}</span>
              </div>
            </div>
          </div>

          <div class="transfer-body">
            <div class="speed-chart-card">
              <svg
                class="speed-chart"
                :viewBox="`0 0 ${CHART_W} ${CHART_H}`"
                preserveAspectRatio="none"
                aria-hidden="true"
              >
                <defs>
                  <linearGradient id="speedLineGradient" x1="0" y1="0" x2="1" y2="0">
                    <stop offset="0%" :stop-color="speedMetric === 'down' ? '#6f8cff' : '#b48cff'" />
                    <stop offset="100%" :stop-color="speedMetric === 'down' ? '#67d9cf' : '#f0a6e8'" />
                  </linearGradient>
                  <linearGradient id="speedAreaGradient" x1="0" y1="0" x2="0" y2="1">
                    <stop
                      offset="0%"
                      :stop-color="speedMetric === 'down' ? '#67d9cf' : '#c08cff'"
                      stop-opacity="0.22"
                    />
                    <stop
                      offset="100%"
                      :stop-color="speedMetric === 'down' ? '#67d9cf' : '#c08cff'"
                      stop-opacity="0"
                    />
                  </linearGradient>
                </defs>
                <path :d="chartGeometry.area" fill="url(#speedAreaGradient)" />
                <path
                  :d="chartGeometry.line"
                  fill="none"
                  stroke="url(#speedLineGradient)"
                  stroke-width="2"
                  vector-effect="non-scaling-stroke"
                  stroke-linecap="round"
                  stroke-linejoin="round"
                />
              </svg>
              <span
                class="chart-dot"
                :class="speedMetric"
                :style="{ left: chartGeometry.dotLeft, top: chartGeometry.dotTop }"
                aria-hidden="true"
              />
            </div>

            <div class="transfer-stats">
              <div class="stat">
                <span class="stat-label">Сиды</span>
                <span class="stat-value">{{ totals.seeds }}</span>
              </div>
              <div class="stat">
                <span class="stat-label">Пиры</span>
                <span class="stat-value">{{ totals.peers }}</span>
              </div>
              <div class="stat">
                <span class="stat-label">Скачано</span>
                <span class="stat-value">{{ formatBytes(totals.downloaded) }}</span>
              </div>
              <div class="stat">
                <span class="stat-label">Отдано</span>
                <span class="stat-value">{{ formatBytes(totals.uploaded) }}</span>
              </div>
              <div class="stat">
                <span class="stat-label">Время в работе</span>
                <span class="stat-value">{{ formatDuration(totals.elapsed) }}</span>
              </div>
              <div class="stat">
                <span class="stat-label">Осталось</span>
                <span class="stat-value">{{ formatDuration(totals.eta) }}</span>
              </div>
            </div>
          </div>
        </section>
      </template>
    </template>

    <!-- Add dialog -->
    <div v-if="addOpen" class="modal-backdrop" @click.self="closeAddDialog">
      <div ref="modalRef" class="modal card" role="dialog" aria-modal="true" aria-label="Добавить раздачу">
        <header class="modal-head">
          <h2>Добавить раздачу</h2>
          <button class="btn ghost icon" type="button" aria-label="Закрыть" @click="closeAddDialog"><Icon name="close" :size="18" /></button>
        </header>

        <div class="tabs" role="tablist">
          <button class="chip" :class="{ active: addTab === 'magnet' }" type="button" role="tab" :aria-selected="addTab === 'magnet'" @click="addTab = 'magnet'">
            Magnet-ссылка
          </button>
          <button class="chip" :class="{ active: addTab === 'file' }" type="button" role="tab" :aria-selected="addTab === 'file'" @click="addTab = 'file'">
            .torrent файл
          </button>
        </div>

        <div v-if="addTab === 'magnet'" class="field">
          <span>Magnet-ссылка</span>
          <textarea v-model="magnet" class="textarea" placeholder="magnet:?xt=urn:btih:…" spellcheck="false" />
        </div>
        <div v-else class="field">
          <span>Файл .torrent</span>
          <input ref="fileInput" type="file" accept=".torrent,application/x-bittorrent" hidden @change="onFilePicked" />
          <div class="file-pick">
            <button class="btn" type="button" @click="pickFile"><Icon name="plus" :size="15" /> Выбрать файл</button>
            <span class="hint">{{ pickedFile ? pickedFile.name : 'Файл не выбран' }}</span>
          </div>
        </div>

        <div class="field">
          <span>Категория</span>
          <select v-model="addCategory" class="select">
            <option value="">Без категории</option>
            <option v-for="c in categories" :key="c.name" :value="c.name">{{ c.name }} — {{ c.savePath }}</option>
          </select>
        </div>

        <div class="checks">
          <label class="checkbox">
            <input v-model="addPaused" type="checkbox" />
            Добавить на паузе
          </label>
          <label class="checkbox">
            <input v-model="addAutoTmm" type="checkbox" />
            Автоуправление категорией (autoTMM)
          </label>
        </div>

        <div v-if="addError" class="error-banner">{{ addError }}</div>

        <footer class="modal-foot">
          <button class="btn" type="button" :disabled="adding" @click="closeAddDialog">Отмена</button>
          <button class="btn primary" type="button" :disabled="adding" @click="submitAdd">
            <span v-if="adding" class="spinner" />
            <template v-else>Добавить</template>
          </button>
        </footer>
      </div>
    </div>
  </div>
</template>

<style scoped lang="scss">
.tv-downloads-tabs {
  display: none;
}
.downloads-head {
  margin-bottom: 16px;
  align-items: center;
}
.head-actions {
  display: flex;
  align-items: center;
  gap: 4px;
  flex-wrap: wrap;
}
.ghost-action {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  height: 32px;
  padding: 0 9px;
  border: 1px solid transparent;
  border-radius: 9px;
  background: transparent;
  color: var(--muted);
  font-size: 12.5px;
  font-weight: 550;
  transition:
    background 0.18s ease,
    color 0.18s ease;
}
.ghost-action:hover:not(:disabled) {
  background: var(--surface);
  color: var(--text);
}
.ghost-action:disabled {
  opacity: 0.5;
  cursor: default;
}
.ghost-action .spinner {
  width: 15px;
  height: 15px;
  border-width: 2px;
}
.not-configured {
  display: flex;
  flex-direction: column;
  align-items: center;
  text-align: center;
  gap: 10px;
  padding: 46px 20px;
  color: var(--text-dim);
}
.not-configured h3 {
  margin: 0;
  color: var(--text);
}
.not-configured .hint {
  max-width: 480px;
}
.error-banner {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 10px;
  padding: 10px 13px;
  border-radius: 12px;
  border: 1px solid rgba(255, 92, 122, 0.35);
  background: rgba(255, 92, 122, 0.09);
  color: #ffb3c1;
  font-size: 13.5px;
  margin-bottom: 14px;
}

/* toolbar */
.toolbar {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 12px;
  flex-wrap: wrap;
  margin-bottom: 14px;
}
.filters {
  display: inline-flex;
  align-items: center;
  gap: 2px;
  padding: 3px;
  border-radius: 10px;
  background: rgba(255, 255, 255, 0.035);
  flex-wrap: wrap;
}
.filter-tab {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  padding: 6px 10px;
  border: none;
  border-radius: 8px;
  background: transparent;
  color: var(--muted);
  font-size: 12.5px;
  font-weight: 600;
  white-space: nowrap;
  transition:
    background 0.18s ease,
    color 0.18s ease;
}
.filter-tab:hover {
  color: var(--text);
}
.filter-tab.active {
  background: rgba(255, 255, 255, 0.085);
  color: var(--text);
}
.filter-count {
  font-size: 11px;
  color: var(--muted);
  font-variant-numeric: tabular-nums;
}
.filter-tab.active .filter-count {
  color: var(--text-dim);
}
.search {
  width: 240px;
  height: 34px;
  padding: 0 12px;
  border-radius: 10px;
  background: rgba(255, 255, 255, 0.035);
  font-size: 13px;
}

/* torrent table — single-line minimal rows */
.torrent-table {
  display: flex;
  flex-direction: column;
  gap: 6px;
}
.torrent-head,
.torrent-row {
  display: grid;
  grid-template-columns: minmax(0, 1fr) 140px 86px 96px 48px 48px 92px;
  align-items: center;
  column-gap: 16px;
}
.torrent-head {
  padding: 0 12px 2px 14px;
  font-size: 10px;
  font-weight: 650;
  letter-spacing: 0.09em;
  text-transform: uppercase;
  color: var(--muted);
}
.cell-num {
  text-align: center;
}
.torrent-body {
  display: flex;
  flex-direction: column;
  gap: 6px;
}
.torrent-entry {
  border-radius: 12px;
  background: rgba(255, 255, 255, 0.045);
  transition: background 0.18s ease;
  overflow: hidden;
}
.torrent-entry:hover,
.torrent-entry.expanded {
  background: rgba(255, 255, 255, 0.072);
}
.torrent-row {
  min-height: 46px;
  padding: 0 8px 0 12px;
  color: var(--text-dim);
  font-size: 13px;
  cursor: pointer;
}
.col-name {
  display: flex;
  align-items: center;
  gap: 10px;
  min-width: 0;
}
.row-icon {
  display: grid;
  place-items: center;
  width: 24px;
  height: 24px;
  flex: none;
  border-radius: 50%;
  background: rgba(255, 255, 255, 0.055);
  color: var(--text-dim);
}
.torrent-row.paused .row-icon {
  color: var(--muted);
}
.torrent-row.done .row-icon {
  color: #86d6a2;
}
.torrent-row.error .row-icon {
  color: var(--danger);
}
.torrent-name {
  min-width: 0;
  overflow: hidden;
  white-space: nowrap;
  text-overflow: ellipsis;
  color: var(--text);
  font-size: 13.5px;
  font-weight: 560;
  letter-spacing: -0.005em;
}
.torrent-row.paused .torrent-name {
  color: var(--text-dim);
}
.col-progress {
  min-width: 0;
}
.row-progress {
  height: 4px;
  border-radius: 999px;
  background: rgba(255, 255, 255, 0.09);
  overflow: hidden;
}
.row-progress i {
  display: block;
  height: 100%;
  border-radius: inherit;
  background: var(--accent);
  transition: width 0.35s ease;
}
.torrent-row.done .row-progress i {
  background: var(--success);
}
.torrent-row.paused .row-progress i {
  background: #66667c;
}
.torrent-row.error .row-progress i {
  background: var(--danger);
}
.col-size,
.col-time,
.col-seeds,
.col-peers {
  font-size: 12.5px;
  color: var(--muted);
  font-variant-numeric: tabular-nums;
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}
.col-size,
.col-time {
  color: var(--text-dim);
}
.col-actions {
  display: flex;
  align-items: center;
  justify-content: flex-end;
  gap: 2px;
}
.row-btn {
  display: grid;
  place-items: center;
  width: 26px;
  height: 26px;
  padding: 0;
  border: none;
  border-radius: 7px;
  background: transparent;
  color: var(--muted);
  opacity: 0;
  transition:
    opacity 0.16s ease,
    background 0.16s ease,
    color 0.16s ease,
    transform 0.2s ease;
}
.torrent-row:hover .row-btn,
.torrent-row:focus-within .row-btn,
.torrent-entry.expanded .row-btn {
  opacity: 0.78;
}
.row-btn:hover:not(:disabled) {
  background: rgba(255, 255, 255, 0.09);
  color: var(--text);
  opacity: 1;
}
.row-btn:disabled {
  opacity: 0.35;
}
.row-btn.danger:hover:not(:disabled) {
  color: var(--danger);
}
.row-btn.chev {
  opacity: 0.38;
  transform: rotate(90deg);
}
.torrent-row:hover .row-btn.chev,
.torrent-row:focus-within .row-btn.chev,
.torrent-entry.expanded .row-btn.chev {
  opacity: 0.8;
}
.torrent-entry.expanded .row-btn.chev {
  transform: rotate(-90deg);
}
@media (hover: none) {
  .row-btn {
    opacity: 0.65;
  }
}

/* expanded row details */
.torrent-detail {
  padding: 12px 16px 14px 46px;
  border-top: 1px solid rgba(255, 255, 255, 0.055);
  cursor: default;
}
.detail-grid {
  display: grid;
  grid-template-columns: repeat(auto-fit, minmax(150px, 1fr));
  gap: 12px 20px;
}
.detail-field {
  display: flex;
  flex-direction: column;
  gap: 3px;
  min-width: 0;
}
.detail-field.wide {
  grid-column: 1 / -1;
}
.detail-field > span {
  font-size: 10px;
  font-weight: 650;
  letter-spacing: 0.08em;
  text-transform: uppercase;
  color: var(--muted);
}
.detail-field b,
.detail-field code {
  font-size: 12.5px;
  font-weight: 550;
  color: var(--text-dim);
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}
.detail-field code {
  font-family: var(--mono);
  font-size: 12px;
  color: var(--muted);
}
.detail-select {
  width: 100%;
  max-width: 180px;
  height: 28px;
  padding: 0 24px 0 8px;
  border-radius: 8px;
  border: 1px solid var(--border);
  background: rgba(255, 255, 255, 0.04);
  color: var(--text);
  font-size: 12.5px;
}
.delete-confirm {
  display: flex;
  align-items: center;
  gap: 8px;
  flex-wrap: wrap;
  margin-top: 12px;
  padding-top: 12px;
  border-top: 1px solid rgba(255, 255, 255, 0.06);
  font-size: 12.5px;
  color: var(--text-dim);
}
.delete-confirm span {
  margin-right: auto;
}

/* transfer speed panel */
.transfer-panel {
  margin-top: 30px;
  padding-top: 20px;
  border-top: 1px solid var(--border);
  display: flex;
  flex-direction: column;
  gap: 16px;
}
.transfer-head {
  display: grid;
  grid-template-columns: 1fr auto 1fr;
  align-items: center;
  gap: 16px;
}
.eyebrow {
  font-size: 10px;
  font-weight: 650;
  letter-spacing: 0.1em;
  text-transform: uppercase;
  color: var(--muted);
}
.speed-toggle {
  display: inline-flex;
  align-items: center;
  gap: 2px;
  padding: 3px;
  border-radius: 9px;
  background: rgba(255, 255, 255, 0.045);
}
.speed-toggle-btn {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  padding: 5px 10px;
  border: none;
  border-radius: 7px;
  background: transparent;
  color: var(--muted);
  font-size: 10.5px;
  font-weight: 650;
  letter-spacing: 0.06em;
  text-transform: uppercase;
  transition:
    background 0.18s ease,
    color 0.18s ease;
}
.speed-toggle-btn:hover {
  color: var(--text);
}
.speed-toggle-btn.active {
  background: rgba(255, 255, 255, 0.09);
  color: var(--text);
}
.metric-dot {
  display: inline-block;
  width: 6px;
  height: 6px;
  flex: none;
  border-radius: 50%;
}
.metric-dot.down {
  background: #6f8cff;
}
.metric-dot.up {
  background: #c08cff;
}
.speed-now {
  justify-self: end;
  display: flex;
  flex-direction: column;
  align-items: flex-end;
  gap: 4px;
}
.speed-values {
  display: flex;
  align-items: center;
  gap: 16px;
}
.speed-value {
  font-size: 13px;
  font-weight: 650;
  color: var(--text);
  font-variant-numeric: tabular-nums;
  white-space: nowrap;
}
.transfer-body {
  display: grid;
  grid-template-columns: minmax(0, 1.65fr) minmax(250px, 0.85fr);
  gap: 28px;
  align-items: center;
}
.speed-chart-card {
  position: relative;
  height: 190px;
  border-radius: 12px;
  border: 1px solid rgba(255, 255, 255, 0.1);
  background: var(--bg-elev);
  overflow: hidden;
}
.speed-chart {
  display: block;
  width: 100%;
  height: 100%;
}
.chart-dot {
  position: absolute;
  width: 9px;
  height: 9px;
  border-radius: 50%;
  border: 2px solid #0b0c12;
  background: #7ad6ff;
  transform: translate(-50%, -50%);
  pointer-events: none;
}
.chart-dot.up {
  background: #d3a4ff;
}
.transfer-stats {
  display: grid;
  grid-template-columns: repeat(2, minmax(0, 1fr));
  gap: 18px 26px;
  padding: 4px 0;
}
.stat {
  display: flex;
  flex-direction: column;
  gap: 3px;
  min-width: 0;
}
.stat-label {
  font-size: 10px;
  font-weight: 650;
  letter-spacing: 0.09em;
  text-transform: uppercase;
  color: var(--muted);
}
.stat-value {
  font-size: 15px;
  font-weight: 650;
  letter-spacing: -0.01em;
  color: var(--text);
  font-variant-numeric: tabular-nums;
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}

/* add dialog */
.chip {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  padding: 7px 12px;
  border-radius: 999px;
  border: 1px solid var(--border);
  background: var(--surface);
  color: var(--text-dim);
  font-size: 13px;
  font-weight: 600;
}
.chip:hover {
  background: var(--surface-hover);
  color: var(--text);
}
.chip.active {
  background: var(--accent-soft);
  border-color: var(--accent);
  color: var(--accent-strong);
}
.modal-backdrop {
  position: fixed;
  inset: 0;
  z-index: 200;
  background: rgba(4, 4, 10, 0.72);
  display: grid;
  place-items: center;
  padding: 20px;
}
.modal {
  width: min(560px, 100%);
  max-height: 90vh;
  overflow-y: auto;
  display: flex;
  flex-direction: column;
  gap: 13px;
  box-shadow: none;
  background: var(--bg-elev);
  border: 1px solid var(--border-strong);
}
.modal-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
}
.modal-head h2 {
  margin: 0;
  font-size: 18px;
}
.tabs {
  display: flex;
  gap: 6px;
}
.file-pick {
  display: flex;
  align-items: center;
  gap: 10px;
  flex-wrap: wrap;
}
.checks {
  display: flex;
  flex-direction: column;
  gap: 8px;
}
.modal-foot {
  display: flex;
  justify-content: flex-end;
  gap: 8px;
}

@media (max-width: 1120px) {
  .torrent-head,
  .torrent-row {
    grid-template-columns: minmax(0, 1fr) 110px 78px 86px 42px 42px 86px;
    column-gap: 10px;
  }
}
@media (max-width: 920px) {
  .torrent-head,
  .torrent-row {
    grid-template-columns: minmax(0, 1fr) 96px 78px 86px 86px;
  }
  .torrent-head .cell-num,
  .col-seeds,
  .col-peers {
    display: none;
  }
  .transfer-body {
    grid-template-columns: minmax(0, 1.4fr) minmax(220px, 0.9fr);
    gap: 20px;
  }
}
@media (max-width: 760px) {
  .toolbar {
    align-items: stretch;
  }
  .filters {
    width: 100%;
  }
  .search {
    width: 100%;
  }
  .transfer-head {
    grid-template-columns: 1fr;
    gap: 10px;
  }
  .speed-toggle {
    justify-self: start;
  }
  .speed-now {
    align-items: flex-start;
    justify-self: start;
  }
  .transfer-body {
    grid-template-columns: 1fr;
    gap: 16px;
  }
  .speed-chart-card {
    height: 160px;
  }
  .transfer-stats {
    grid-template-columns: repeat(3, minmax(0, 1fr));
  }
}
@media (max-width: 680px) {
  .torrent-head {
    display: none;
  }
  .torrent-row {
    grid-template-columns: minmax(0, 1fr) 84px 86px;
    column-gap: 10px;
    padding: 8px 8px 8px 10px;
  }
  .col-size,
  .col-time {
    display: none;
  }
  .torrent-detail {
    padding-left: 14px;
  }
  .transfer-stats {
    grid-template-columns: repeat(2, minmax(0, 1fr));
  }
}

/* Android TV: flat tabs/list canvas, no card rows, bounded scroll */
:global(html.platform-bigpicture .downloads-page) {
  max-width: none;
  height: 100%;
  min-height: 0;
  display: flex;
  flex-direction: column;
  overflow: hidden;
  padding: 0 28px 14px;
}
/* One compact row: title + section tabs + actions. */
:global(html.platform-bigpicture .downloads-page .downloads-head) {
  flex: none;
  flex-wrap: nowrap;
  gap: 12px;
  min-height: var(--bp-ctl-h, 44px);
  margin: 0 0 10px;
}
:global(html.platform-bigpicture .downloads-page .downloads-head h1) {
  flex: none;
  margin: 0;
  font-size: clamp(22px, calc(var(--bp-vh, 820px) * 0.032), 30px);
}
:global(html.platform-bigpicture .downloads-page .downloads-head .tv-downloads-tabs) {
  flex: 0 1 auto !important;
  margin: 0 0 0 8px !important;
  overflow: visible !important;
}
:global(html.platform-bigpicture .downloads-page .downloads-head .head-actions) {
  margin-left: auto;
  flex-wrap: nowrap;
  gap: 8px;
}
:global(html.platform-bigpicture .downloads-page .ghost-action) {
  height: var(--bp-ctl-h, 44px);
  padding: 0 12px;
  gap: 7px;
  border: 1px solid rgba(255, 255, 255, 0.08);
  border-radius: var(--bp-r-sm, 12px);
  background: rgba(255, 255, 255, 0.035);
  color: rgba(255, 255, 255, 0.86);
  font-size: 13px;
  font-weight: 600;
  white-space: nowrap;
}
:global(html.platform-bigpicture .downloads-page .ghost-action:hover:not(:disabled)) {
  background: rgba(255, 255, 255, 0.08);
  color: #fff;
}
:global(html.platform-bigpicture .downloads-page .tv-downloads-tabs) {
  display: flex;
  align-items: center;
  gap: 24px;
  flex: none;
  height: 38px;
  margin-bottom: 6px;
  border-bottom: 1px solid rgba(255, 255, 255, 0.08);
}
:global(html.platform-bigpicture .downloads-page .tv-downloads-tab) {
  height: 38px;
  padding: 0 0 2px;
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
:global(html.platform-bigpicture .downloads-page .tv-downloads-tab.active) {
  color: #fff;
  border-bottom-color: var(--accent);
}
:global(html.platform-bigpicture .downloads-page .tv-pane-hidden) {
  display: none !important;
}
:global(html.platform-bigpicture .downloads-page .not-configured) {
  flex: 1;
  justify-content: center;
  padding: 0 20px;
  gap: 8px;
  border: none;
  border-radius: 0;
  background: transparent;
}
:global(html.platform-bigpicture .downloads-page .not-configured h3) {
  margin: 0;
  font-size: 22px;
}
:global(html.platform-bigpicture .downloads-page .not-configured p) {
  margin: 0;
  max-width: 560px;
  font-size: 13.5px;
}
:global(html.platform-bigpicture .downloads-page .error-banner) {
  flex: none;
  background: transparent;
  border: none;
  border-left: 3px solid var(--danger);
  border-radius: 0;
  padding: 6px 10px;
}
:global(html.platform-bigpicture .downloads-page .toolbar) {
  flex: none;
  flex-wrap: nowrap;
  align-items: center;
  gap: 8px;
  margin-bottom: 8px;
}
:global(html.platform-bigpicture .downloads-page .filters) {
  flex: 0 1 auto;
  flex-wrap: nowrap;
  padding: 0;
  border-radius: 0;
  background: transparent;
  gap: 8px;
  height: auto;
}
:global(html.platform-bigpicture .downloads-page .toolbar .search) {
  flex: 1 1 auto;
  max-width: 380px;
  margin-left: auto;
}
:global(html.platform-bigpicture .downloads-page .filter-tab) {
  min-height: 34px;
  padding: 5px 10px;
  border-bottom: 2px solid transparent;
  border-radius: 0;
  background: transparent;
  color: rgba(255, 255, 255, 0.58);
  font-size: 12.5px;
  white-space: nowrap;
}
:global(html.platform-bigpicture .downloads-page .filter-tab.active) {
  background: transparent;
  color: #fff;
  border-bottom-color: var(--accent);
}
:global(html.platform-bigpicture .downloads-page .toolbar .search) {
  flex: 1;
  max-width: 290px;
  min-height: 34px;
  padding: 4px 2px;
  border: none;
  border-bottom: 1px solid var(--border);
  border-radius: 0;
  background: transparent;
  font-size: 13px;
}
:global(html.platform-bigpicture .downloads-page .toolbar .search:focus) {
  outline: none !important;
  border-bottom: 2px solid var(--accent);
}
:global(html.platform-bigpicture .downloads-page .torrent-table) {
  flex: 1 1 auto;
  min-height: 0;
  display: flex;
  flex-direction: column;
  gap: 0;
  overflow: hidden;
}
:global(html.platform-bigpicture .downloads-page .torrent-head),
:global(html.platform-bigpicture .downloads-page .torrent-row) {
  grid-template-columns: minmax(0, 1fr) 118px 76px 82px 36px 36px 104px;
  column-gap: 9px;
}
:global(html.platform-bigpicture .downloads-page .torrent-head) {
  flex: none;
  padding: 0 2px 5px;
  font-size: 10px;
  border-bottom: 1px solid rgba(255, 255, 255, 0.07);
}
:global(html.platform-bigpicture .downloads-page .torrent-body) {
  flex: 1 1 auto;
  min-height: 0;
  gap: 0;
  overflow-y: auto;
  overflow-x: hidden;
  scrollbar-width: none;
}
:global(html.platform-bigpicture .downloads-page .torrent-body::-webkit-scrollbar) {
  display: none;
}
:global(html.platform-bigpicture .downloads-page .torrent-entry) {
  border-radius: 0;
  background: transparent;
  border-bottom: 1px solid rgba(255, 255, 255, 0.07);
  overflow: visible;
}
:global(html.platform-bigpicture .downloads-page .torrent-entry:hover),
:global(html.platform-bigpicture .downloads-page .torrent-entry.expanded) {
  background: rgba(255, 255, 255, 0.035);
}
:global(html.platform-bigpicture .downloads-page .torrent-row) {
  min-height: 48px;
  padding: 0 2px;
  font-size: 13px;
}
:global(html.platform-bigpicture .downloads-page .torrent-name) {
  font-size: 13.5px;
}
:global(html.platform-bigpicture .downloads-page .row-btn) {
  width: 32px;
  height: 32px;
  opacity: 0.8;
}
:global(html.platform-bigpicture .downloads-page .torrent-detail) {
  padding: 8px 2px 10px 38px;
  border-top: 1px solid rgba(255, 255, 255, 0.06);
}
:global(html.platform-bigpicture .downloads-page .detail-grid) {
  grid-template-columns: repeat(3, minmax(0, 1fr));
  gap: 8px 16px;
}
:global(html.platform-bigpicture .downloads-page .transfer-panel) {
  flex: 1 1 auto;
  min-height: 0;
  margin: 0;
  padding: 2px 0 0;
  border-top: none;
  gap: 8px;
  overflow: hidden;
}
:global(html.platform-bigpicture .downloads-page .transfer-head) {
  flex: none;
  grid-template-columns: auto auto 1fr;
  gap: 18px;
}
:global(html.platform-bigpicture .downloads-page .transfer-body) {
  flex: 1 1 auto;
  min-height: 0;
  overflow: hidden;
}
:global(html.platform-bigpicture .downloads-page .speed-chart-card) {
  min-height: 0;
  height: 210px;
  background: transparent;
  border: none;
  border-radius: 0;
}
:global(html.platform-bigpicture .downloads-page .empty-state) {
  flex: 1 1 auto;
  padding: 16px;
  gap: 6px;
  justify-content: center;
}
:global(html.platform-bigpicture .downloads-page .modal) {
  width: 620px;
  max-width: calc(100vw - 40px);
  padding: 18px 20px;
  gap: 10px;
  background: #10131c;
}
:global(html.platform-bigpicture .downloads-page .head-actions .btn.primary.small) {
  min-height: 36px;
  height: 36px;
  padding: 0 12px;
}
</style>
