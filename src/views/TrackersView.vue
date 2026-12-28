<script setup lang="ts">
import { computed, onMounted, ref } from 'vue';
import Icon from '@/components/Icon.vue';
import { formatBytes } from '@/lib/format';
import type {
  EpisodeRange,
  ParsedTitle,
  RutrackerRelease,
  RutrackerSeasonProgress,
  RutrackerTrackedSeries,
} from '@/lib/types';
import { useRutrackerStore } from '@/stores/rutracker';
import { useUiStore } from '@/stores/ui';

const rt = useRutrackerStore();
const ui = useUiStore();

const categories = [
  { value: 'all', label: 'Всё видео' },
  { value: 'movies', label: 'Фильмы' },
  { value: 'series', label: 'Сериалы' },
  { value: 'cartoons', label: 'Мультфильмы' },
  { value: 'anime', label: 'Аниме' },
  { value: 'docs', label: 'Док и ТВ' },
];

const qualities = [
  { value: 'any', label: 'Любое', hint: 'Любое качество' },
  { value: '2160p', label: '4K', hint: '2160p / 4K UHD' },
  { value: '1080p', label: '1080p', hint: 'Full HD 1080p / 1080i' },
  { value: '720p', label: '720p', hint: 'HD 720p' },
  { value: 'sd', label: 'SD', hint: 'SD: 480p/576p, DVD, SATRip и т.п.' },
];

const modes = [
  { value: 'default', label: 'По умолчанию', hint: 'Обычный поиск RuTracker (для пустого запроса — новинки)' },
  { value: 'popular_new', label: 'Популярные новинки', hint: 'Самые скачиваемые раздачи за последнюю неделю' },
  { value: 'popular_all', label: 'Популярное за всё время', hint: 'Самые скачиваемые раздачи за всё время' },
];

const tab = ref<'search' | 'tracking'>('search');
const query = ref('');
const category = ref('all');
const quality = ref('any');
const mode = ref('default');
const initialLoading = ref(true);

const loginUsername = ref('');
const loginPassword = ref('');
const editCredentials = ref(false);
const connecting = ref(false);

const editingId = ref<string | null>(null);
const editQuery = ref('');
const editSeasons = ref('');
const editQuality = ref('');
const editTranslation = ref('');
const editAutoDownload = ref(true);
const editSaving = ref(false);

const confirmRemoveId = ref<string | null>(null);
const autoBusy = ref<Record<string, boolean>>({});

const hasSavedPassword = computed(() => Boolean(rt.configView?.hasPassword));
const savedLogin = computed(() => rt.configView?.config.username ?? '');
const intervalMinutes = computed(() => rt.configView?.config.checkIntervalMin ?? 30);
const categoryLabel = computed(
  () => categories.find((c) => c.value === category.value)?.label ?? 'Всё видео',
);
const activeQualityLabel = computed(
  () => qualities.find((q) => q.value === quality.value)?.label ?? 'Любое',
);
const modeLabel = computed(() => modes.find((m) => m.value === mode.value)?.label ?? '');
const filtersActive = computed(() => quality.value !== 'any' || mode.value !== 'default');

function errText(e: unknown): string {
  return e instanceof Error ? e.message : String(e);
}

function normalizeName(value: string): string {
  return value
    .toLowerCase()
    .replace(/ё/g, 'е')
    .replace(/[^\p{L}\p{N}]+/gu, ' ')
    .trim();
}

function kindLabel(kind: string): string {
  switch (kind) {
    case 'movie':
      return 'Фильм';
    case 'series':
      return 'Сериал';
    case 'cartoon':
      return 'Мультфильм';
    case 'anime':
      return 'Аниме';
    case 'tv':
      return 'ТВ';
    default:
      return 'Видео';
  }
}

function formatRanges(values: number[]): string {
  if (!values.length) return '';
  const sorted = [...new Set(values)].sort((a, b) => a - b);
  const parts: string[] = [];
  let start = sorted[0];
  let prev = sorted[0];
  for (let i = 1; i < sorted.length; i += 1) {
    const value = sorted[i];
    if (value === prev + 1) {
      prev = value;
      continue;
    }
    parts.push(start === prev ? `${start}` : `${start}–${prev}`);
    start = value;
    prev = value;
  }
  parts.push(start === prev ? `${start}` : `${start}–${prev}`);
  return parts.join(', ');
}

function formatEpisodeRanges(ranges: EpisodeRange[]): string {
  if (!ranges.length) return '';
  return ranges
    .map((r) => (r.start === r.end ? `${r.start}` : `${r.start}–${r.end}`))
    .join(', ');
}

function seasonTitle(seasons: number[]): string {
  if (!seasons.length) return 'Все сезоны';
  return `${seasons.length === 1 ? 'Сезон' : 'Сезоны'} ${formatRanges(seasons)}`;
}

function parsedEpisodeLabel(parsed: ParsedTitle): string {
  const bits: string[] = [];
  if (parsed.seasons.length) bits.push(seasonTitle(parsed.seasons));
  if (parsed.episodes.length) {
    let text = `Серии ${formatEpisodeRanges(parsed.episodes)}`;
    if (parsed.totalEpisodes) text += ` из ${parsed.totalEpisodes}`;
    bits.push(text);
  } else if (parsed.seasonPack || parsed.isComplete) {
    bits.push('Сезон полностью');
  }
  if (!bits.length && parsed.isSeries) bits.push('Сериал');
  return bits.join(' · ');
}

function qualityLabel(parsed: ParsedTitle): string {
  const parts: string[] = [];
  if (parsed.quality) parts.push(parsed.quality);
  if (parsed.hdr) parts.push(parsed.hdr);
  if (parsed.codec) parts.push(parsed.codec);
  return parts.join(' · ');
}

function translationShort(parsed: ParsedTitle): string {
  const tags = parsed.translations.slice(0, 2).join(' + ');
  const studio = parsed.studios[0];
  if (tags && studio) return `${tags} · ${studio}`;
  if (tags) return tags;
  if (studio) return studio;
  return parsed.translationText.slice(0, 54);
}

function releaseBadgeTitle(parsed: ParsedTitle): string {
  const lines = [parsed.raw];
  if (parsed.translationText) lines.push(parsed.translationText);
  return lines.filter(Boolean).join('\n');
}

function isSeriesLike(release: RutrackerRelease): boolean {
  return (
    release.parsed.isSeries ||
    ['series', 'cartoon', 'anime'].includes(release.videoKind)
  );
}

function isTracked(release: RutrackerRelease): boolean {
  const releaseNames = release.parsed.names.map(normalizeName).filter(Boolean);
  return rt.tracking.some((item) => {
    if (item.query && normalizeName(item.query) === normalizeName(release.parsed.primaryName)) {
      return true;
    }
    return item.aliases.some((alias) => releaseNames.includes(alias));
  });
}

function formatChecked(ts?: number | null): string {
  if (!ts) return 'ещё не проверялось';
  try {
    return new Date(ts * 1000).toLocaleString('ru-RU', {
      day: '2-digit',
      month: '2-digit',
      hour: '2-digit',
      minute: '2-digit',
    });
  } catch {
    return '';
  }
}

function progressText(p: RutrackerSeasonProgress): string {
  if (p.episodes.length) {
    let text = `Доступно: ${formatRanges(p.episodes)}`;
    if (p.total) text += ` из ${p.total}`;
    return text;
  }
  if (p.complete) return 'Весь сезон';
  return 'Серии не найдены';
}

function progressPct(p: RutrackerSeasonProgress): number {
  if (!p.total || p.total <= 0) return p.complete ? 100 : 0;
  return Math.min(100, Math.round((p.episodes.length / p.total) * 100));
}

function newEpisodesTotal(item: RutrackerTrackedSeries): number {
  return item.progress.reduce((sum, p) => sum + (p.newEpisodes?.length ?? 0), 0);
}

function sortedReleases(item: RutrackerTrackedSeries) {
  return [...item.releases].sort((a, b) => {
    if (b.isNew !== a.isNew) return Number(b.isNew) - Number(a.isNew);
    return b.firstSeenAt - a.firstSeenAt || b.seeds - a.seeds;
  });
}

function fillLoginFields() {
  loginUsername.value = savedLogin.value;
  loginPassword.value = '';
}

async function runSearch(append = false) {
  const ok = await rt.searchReleases(
    query.value,
    category.value,
    1,
    mode.value,
    quality.value,
    append,
  );
  if (!ok && rt.searchError) {
    // Errors are shown inline; no extra toast to keep the page calm.
  }
}

function searchNow() {
  tab.value = 'search';
  void runSearch(false);
}

function setCategory(value: string) {
  if (category.value === value) return;
  category.value = value;
  if (rt.loggedIn) {
    tab.value = 'search';
    void runSearch(false);
  }
}

function setQuality(value: string) {
  if (quality.value === value) return;
  quality.value = value;
  if (rt.loggedIn) {
    tab.value = 'search';
    void runSearch(false);
  }
}

function setMode(value: string) {
  if (mode.value === value) return;
  mode.value = value;
  if (rt.loggedIn) {
    tab.value = 'search';
    void runSearch(false);
  }
}

async function doLogin() {
  if (connecting.value) return;
  const useSaved = hasSavedPassword.value && !editCredentials.value;
  const username = useSaved ? null : loginUsername.value.trim();
  const password = useSaved ? null : loginPassword.value;
  if (!useSaved && !hasSavedPassword.value && (!username || !password)) {
    ui.toast('Введите логин и пароль RuTracker', 'info');
    return;
  }
  if (!useSaved && username && !password && !hasSavedPassword.value) {
    ui.toast('Введите пароль RuTracker', 'info');
    return;
  }
  connecting.value = true;
  try {
    const ok = await rt.connect(username || null, password || null);
    if (ok) {
      loginPassword.value = '';
      editCredentials.value = false;
      await runSearch(false);
    }
  } finally {
    connecting.value = false;
  }
}

function openEdit(item: RutrackerTrackedSeries) {
  editingId.value = item.id;
  editQuery.value = item.query;
  editSeasons.value = formatRanges(item.seasons);
  editQuality.value = item.quality ?? '';
  editTranslation.value = item.translation ?? '';
  editAutoDownload.value = item.autoDownload;
}

function parseSeasonsInput(text: string): number[] | null {
  const trimmed = text.trim();
  if (!trimmed) return [];
  const out = new Set<number>();
  for (const rawPart of trimmed.split(/[,\s]+/)) {
    const part = rawPart.trim();
    if (!part) continue;
    const match = part.match(/^(\d+)(?:[-–](\d+))?$/);
    if (!match) return null;
    const a = Number(match[1]);
    const b = match[2] ? Number(match[2]) : a;
    if (!a || !b || a > 100 || b > 100 || a > b) return null;
    for (let n = a; n <= b; n += 1) out.add(n);
  }
  return [...out].sort((a, b) => a - b);
}

async function saveEdit(item: RutrackerTrackedSeries) {
  if (editSaving.value) return;
  const seasons = parseSeasonsInput(editSeasons.value);
  if (seasons == null) {
    ui.toast('Сезоны укажите числами или диапазоном, например 1-3 или 1, 2', 'error', 5500);
    return;
  }
  const queryChanged = editQuery.value.trim() !== item.query;
  editSaving.value = true;
  try {
    const ok = await rt.updateTracking(item.id, {
      query: editQuery.value.trim(),
      seasons,
      quality: editQuality.value.trim(),
      translation: editTranslation.value.trim(),
      autoDownload: editAutoDownload.value,
    });
    if (!ok) return;
    editingId.value = null;
    if (queryChanged && editQuery.value.trim()) {
      void rt.checkTracking(item.id);
    }
  } finally {
    editSaving.value = false;
  }
}

async function toggleAuto(item: RutrackerTrackedSeries) {
  if (autoBusy.value[item.id]) return;
  autoBusy.value = { ...autoBusy.value, [item.id]: true };
  try {
    const value = !item.autoDownload;
    const ok = await rt.updateTracking(item.id, { autoDownload: value }, true);
    if (ok) {
      ui.toast(value ? 'Автоскачивание включено' : 'Автоскачивание выключено', 'info');
    }
  } finally {
    const next = { ...autoBusy.value };
    delete next[item.id];
    autoBusy.value = next;
  }
}

function askRemove(id: string) {
  if (confirmRemoveId.value === id) {
    confirmRemoveId.value = null;
    void rt.removeTracking(id);
    if (editingId.value === id) editingId.value = null;
    return;
  }
  confirmRemoveId.value = id;
  window.setTimeout(() => {
    if (confirmRemoveId.value === id) confirmRemoveId.value = null;
  }, 4000);
}

async function onMountedLoad() {
  initialLoading.value = true;
  try {
    await rt.init();
    await rt.refreshConfig();
    fillLoginFields();
    if (rt.configView?.hasPassword) {
      await rt.refreshStatus(true);
    } else {
      await rt.refreshStatus(false);
    }
    fillLoginFields();
    if (rt.loggedIn) {
      await runSearch(false);
    }
  } finally {
    initialLoading.value = false;
  }
}

onMounted(() => {
  void onMountedLoad();
});
</script>

<template>
  <div class="page trackers-page">
    <header class="page-header trackers-header">
      <div>
        <h1>Трекеры</h1>
        <p class="hint">RuTracker.org: поиск по видео, скачивание в qBittorrent и отслеживание серий.</p>
      </div>
      <div v-if="rt.loggedIn" class="header-status">
        <span class="badge ok">
          <span class="dot" />
          RuTracker{{ rt.status.username ? ` · ${rt.status.username}` : '' }}
        </span>
        <button class="btn small ghost" type="button" @click="rt.logout()">Выйти</button>
      </div>
    </header>

    <div v-if="initialLoading" class="empty-state">
      <span class="spinner" />
      <h3>Проверяем сессию RuTracker…</h3>
    </div>

    <!-- Login / connect -->
    <template v-else-if="!rt.loggedIn">
      <section class="card connect-card">
        <div class="connect-head">
          <h2><Icon name="link" :size="18" /> Вход в RuTracker</h2>
          <span v-if="rt.status.error" class="badge err">нужен вход</span>
        </div>
        <p v-if="hasSavedPassword && !editCredentials" class="hint">
          Сессия не активна. Нажмите «Войти» — Vesper использует сохранённые логин
          <b>{{ savedLogin || 'RuTracker' }}</b> и пароль. При проверке Cloudflare откроется окно RuTracker.
        </p>
        <p v-else class="hint">
          Введите логин и пароль RuTracker. Пароль сохранится в системном хранилище ключей, а окно
          RuTracker откроется только при необходимости (проверка Cloudflare или капча).
        </p>
        <form class="connect-form" @submit.prevent="doLogin">
          <label class="field">
            <span>Логин</span>
            <input
              v-model="loginUsername"
              class="input"
              type="text"
              autocomplete="username"
              placeholder="логин RuTracker"
              spellcheck="false"
              :readonly="hasSavedPassword && !editCredentials"
            />
          </label>
          <label class="field">
            <span>Пароль</span>
            <input
              v-model="loginPassword"
              class="input"
              type="password"
              autocomplete="current-password"
              :placeholder="hasSavedPassword && !editCredentials ? 'сохранён' : 'пароль RuTracker'"
              :readonly="hasSavedPassword && !editCredentials"
            />
          </label>
          <div class="connect-actions">
            <button class="btn primary" type="submit" :disabled="connecting">
              <span v-if="connecting" class="spinner" />
              <template v-else><Icon name="link" :size="16" /> Войти</template>
            </button>
            <button
              v-if="hasSavedPassword && !editCredentials"
              class="btn ghost small"
              type="button"
              @click="editCredentials = true; loginPassword = ''"
            >
              Другой аккаунт
            </button>
            <button
              v-else-if="hasSavedPassword"
              class="btn ghost small"
              type="button"
              @click="editCredentials = false; fillLoginFields()"
            >
              Отмена
            </button>
          </div>
        </form>
        <div v-if="rt.status.error" class="error-line">{{ rt.status.error }}</div>
      </section>
    </template>

    <template v-else>
      <div class="toolbar">
        <form class="search-bar" @submit.prevent="searchNow">
          <Icon name="search" :size="19" />
          <input
            v-model="query"
            class="search-input"
            type="search"
            placeholder="Название фильма, сериала, мультфильма…"
            autocomplete="off"
            spellcheck="false"
            autofocus
          />
          <button class="btn primary" type="submit" :disabled="rt.searching">
            <span v-if="rt.searching" class="spinner" />
            <template v-else><Icon name="search" :size="16" /> Найти</template>
          </button>
        </form>
        <div class="filter-rows">
          <div class="filter-row">
            <span class="filter-label">Видео</span>
            <div class="chips" role="group" aria-label="Категория видео">
              <button
                v-for="c in categories"
                :key="c.value"
                type="button"
                class="chip"
                :class="{ active: category === c.value }"
                :aria-pressed="category === c.value"
                @click="setCategory(c.value)"
              >
                {{ c.label }}
              </button>
            </div>
          </div>
          <div class="filter-row">
            <span class="filter-label">Качество</span>
            <div class="chips" role="group" aria-label="Качество видео">
              <button
                v-for="q in qualities"
                :key="q.value"
                type="button"
                class="chip compact"
                :class="{ active: quality === q.value }"
                :aria-pressed="quality === q.value"
                :title="q.hint"
                @click="setQuality(q.value)"
              >
                {{ q.label }}
              </button>
            </div>
          </div>
          <div class="filter-row">
            <span class="filter-label">Подборка</span>
            <div class="chips" role="group" aria-label="Подборка раздач">
              <button
                v-for="m in modes"
                :key="m.value"
                type="button"
                class="chip compact"
                :class="{ active: mode === m.value }"
                :aria-pressed="mode === m.value"
                :title="m.hint"
                @click="setMode(m.value)"
              >
                {{ m.label }}
              </button>
            </div>
          </div>
        </div>
      </div>

      <div class="tabs" role="tablist">
        <button
          type="button"
          role="tab"
          class="tab"
          :class="{ active: tab === 'search' }"
          :aria-selected="tab === 'search'"
          @click="tab = 'search'"
        >
          <Icon name="search" :size="16" /> Поиск
        </button>
        <button
          type="button"
          role="tab"
          class="tab"
          :class="{ active: tab === 'tracking' }"
          :aria-selected="tab === 'tracking'"
          @click="tab = 'tracking'"
        >
          <Icon name="tv" :size="16" /> Отслеживание
          <span v-if="rt.trackingCount" class="tab-count">{{ rt.trackingCount }}</span>
          <span v-if="rt.newEpisodesCount" class="new-pill" :title="`Новых серий: ${rt.newEpisodesCount}`">
            +{{ rt.newEpisodesCount }}
          </span>
        </button>
      </div>

      <!-- Search -->
      <section v-if="tab === 'search'" class="tab-panel">
        <div v-if="rt.searchError" class="card error-card">
          <div class="error-line">{{ rt.searchError }}</div>
          <div class="error-actions">
            <button class="btn small" type="button" @click="runSearch(false)">Повторить</button>
            <button class="btn small ghost" type="button" @click="rt.refreshStatus(false)">Обновить статус</button>
          </div>
        </div>

        <div v-if="rt.searching" class="empty-state">
          <span class="spinner" />
          <h3>Ищем на RuTracker…</h3>
        </div>

        <template v-else-if="rt.results.length">
          <div class="results-head">
            <span class="hint">
              Найдено на RuTracker: {{ rt.searchMeta?.total ?? rt.results.length }}
              <template v-if="filtersActive || rt.results.length !== (rt.searchMeta?.total ?? rt.results.length)">
                · показано: {{ rt.results.length }}
              </template>
              · {{ categoryLabel }}
              <template v-if="quality !== 'any'"> · {{ activeQualityLabel }}</template>
              <template v-if="mode !== 'default'"> · {{ modeLabel }}</template>
              <template v-if="rt.searchMeta?.query"> · «{{ rt.searchMeta.query }}»</template>
            </span>
          </div>
          <div class="release-list">
            <article v-for="r in rt.results" :key="r.topicId" class="release-row">
              <div class="release-main">
                <div class="release-title" :title="r.title">{{ r.title }}</div>
                <div class="release-badges">
                  <span class="badge kind">{{ kindLabel(r.videoKind) }}</span>
                  <span v-if="parsedEpisodeLabel(r.parsed)" class="badge ep">
                    {{ parsedEpisodeLabel(r.parsed) }}
                  </span>
                  <span v-if="qualityLabel(r.parsed)" class="badge q">
                    {{ qualityLabel(r.parsed) }}
                  </span>
                  <span
                    v-if="translationShort(r.parsed)"
                    class="badge tr"
                    :title="releaseBadgeTitle(r.parsed)"
                  >
                    {{ translationShort(r.parsed) }}
                  </span>
                  <span v-if="r.parsed.year" class="badge">{{ r.parsed.year }}</span>
                </div>
                <div class="release-meta">
                  <span class="meta-forum" :title="r.forumName">{{ r.forumName }}</span>
                  <span>{{ r.sizeText || formatBytes(r.sizeBytes) }}</span>
                  <span class="seeds">▲ {{ r.seeds }}</span>
                  <span class="leech">▼ {{ r.leechers }}</span>
                  <span class="downloads" title="Количество скачиваний">↓ {{ r.downloads }}</span>
                  <span v-if="r.registeredText">{{ r.registeredText }}</span>
                </div>
              </div>
              <div class="release-actions">
                <button
                  class="btn primary small"
                  type="button"
                  :disabled="rt.isBusy(`dl:${r.topicId}`)"
                  title="Скачать .torrent и добавить в qBittorrent"
                  @click="rt.downloadRelease(r)"
                >
                  <span v-if="rt.isBusy(`dl:${r.topicId}`)" class="spinner" />
                  <template v-else><Icon name="download" :size="15" /> Скачать</template>
                </button>
                <button
                  v-if="isSeriesLike(r)"
                  class="btn small"
                  :class="{ active: isTracked(r) }"
                  type="button"
                  :disabled="rt.isBusy(`track:${r.topicId}`) || isTracked(r)"
                  :title="isTracked(r) ? 'Уже отслеживается' : 'Отслеживать новые серии'"
                  @click="rt.trackRelease(r)"
                >
                  <span v-if="rt.isBusy(`track:${r.topicId}`)" class="spinner" />
                  <template v-else>
                    <Icon :name="isTracked(r) ? 'check' : 'plus'" :size="15" />
                    {{ isTracked(r) ? 'Отслеживается' : 'Отслеживать' }}
                  </template>
                </button>
              </div>
            </article>
          </div>
          <div v-if="rt.searchMeta?.hasNext" class="more-row">
            <button
              class="btn"
              type="button"
              :disabled="rt.loadingMore"
              @click="rt.loadMoreResults()"
            >
              <span v-if="rt.loadingMore" class="spinner" />
              <template v-else><Icon name="chevron-down" :size="16" /> Показать ещё</template>
            </button>
          </div>
        </template>

        <div v-else-if="rt.searchMeta" class="empty-state">
          <Icon name="search" :size="28" />
          <h3>{{ filtersActive ? 'На этой странице нет подходящих раздач' : 'Ничего не найдено' }}</h3>
          <p v-if="rt.searchMeta.hasNext">
            Можно показать следующую страницу результатов RuTracker или изменить фильтры.
          </p>
          <p v-else>Попробуйте изменить запрос, фильтр качества или выбрать другую категорию.</p>
          <button
            v-if="rt.searchMeta.hasNext"
            class="btn"
            type="button"
            :disabled="rt.loadingMore"
            @click="rt.loadMoreResults()"
          >
            <span v-if="rt.loadingMore" class="spinner" />
            <template v-else><Icon name="chevron-down" :size="16" /> Показать ещё</template>
          </button>
        </div>

        <div v-else class="empty-state">
          <Icon name="search" :size="28" />
          <h3>Найдите видео на RuTracker</h3>
          <p>
            Введите название — или нажмите «Найти» с пустым полем, чтобы посмотреть свежие
            видеораздачи. Скачивание уходит в qBittorrent в один клик.
          </p>
        </div>
      </section>

      <!-- Tracking -->
      <section v-else class="tab-panel">
        <div class="tracking-toolbar">
          <span v-if="rt.configView?.config.autoCheck" class="hint">
            Автопроверка каждые {{ intervalMinutes }} мин
          </span>
          <span v-else class="hint">Автопроверка выключена в настройках</span>
          <button
            class="btn small"
            type="button"
            :disabled="rt.checkingAll || !rt.tracking.length"
            @click="rt.checkTracking(null)"
          >
            <span v-if="rt.checkingAll" class="spinner" />
            <template v-else><Icon name="refresh" :size="15" /> Проверить всё</template>
          </button>
        </div>

        <div v-if="!rt.tracking.length" class="empty-state">
          <Icon name="tv" :size="28" />
          <h3>Пока ничего не отслеживается</h3>
          <p>
            Найдите сериал или мультсериал во вкладке «Поиск» и нажмите «Отслеживать» — Vesper
            будет следить за новыми сериями и скачивать их в qBittorrent.
          </p>
          <button class="btn primary small" type="button" @click="tab = 'search'">
            <Icon name="search" :size="15" /> Перейти к поиску
          </button>
        </div>

        <div v-else class="tracked-list">
          <article v-for="item in rt.tracking" :key="item.id" class="card tracked-card">
            <header class="tracked-head">
              <div class="tracked-title-wrap">
                <h3 class="tracked-title" :title="item.title">{{ item.title }}</h3>
                <div class="tracked-sub">
                  <span class="badge">{{ seasonTitle(item.seasons) }}</span>
                  <span v-if="item.year" class="badge">{{ item.year }}</span>
                  <span v-if="item.quality" class="badge">{{ item.quality }}</span>
                  <span v-if="item.translation" class="badge">{{ item.translation }}</span>
                  <span v-if="newEpisodesTotal(item)" class="badge ok">
                    Новые серии: {{ newEpisodesTotal(item) }}
                  </span>
                  <span class="hint">Проверено: {{ formatChecked(item.lastCheckedAt) }}</span>
                </div>
              </div>
              <div class="tracked-actions">
                <label class="toggle" :class="{ busy: autoBusy[item.id] }">
                  <input
                    type="checkbox"
                    :checked="item.autoDownload"
                    :disabled="Boolean(autoBusy[item.id])"
                    @change="toggleAuto(item)"
                  />
                  <span>Автоскачивание</span>
                </label>
                <button
                  class="btn small"
                  type="button"
                  :disabled="rt.isBusy(`check:${item.id}`) || rt.isBusy(`check:all`)"
                  title="Проверить новые серии"
                  @click="rt.checkTracking(item.id)"
                >
                  <span v-if="rt.isBusy(`check:${item.id}`)" class="spinner" />
                  <template v-else><Icon name="refresh" :size="15" /> Проверить</template>
                </button>
                <button
                  class="btn small ghost"
                  type="button"
                  @click="editingId === item.id ? (editingId = null) : openEdit(item)"
                >
                  <Icon name="settings" :size="15" />
                  {{ editingId === item.id ? 'Готово' : 'Настроить' }}
                </button>
                <button
                  class="btn small"
                  :class="confirmRemoveId === item.id ? 'danger' : 'ghost'"
                  type="button"
                  @click="askRemove(item.id)"
                >
                  <Icon name="trash" :size="15" />
                  {{ confirmRemoveId === item.id ? 'Удалить?' : 'Удалить' }}
                </button>
              </div>
            </header>

            <div v-if="item.lastError" class="error-line tracked-error">{{ item.lastError }}</div>

            <div v-if="editingId === item.id" class="edit-panel">
              <div class="edit-grid">
                <label class="field">
                  <span>Поисковый запрос</span>
                  <input
                    v-model="editQuery"
                    class="input"
                    type="text"
                    placeholder="название для поиска"
                    spellcheck="false"
                  />
                </label>
                <label class="field">
                  <span>Сезоны (пусто — все)</span>
                  <input
                    v-model="editSeasons"
                    class="input"
                    type="text"
                    placeholder="например 1-3 или 1, 2"
                    spellcheck="false"
                  />
                </label>
                <label class="field">
                  <span>Качество</span>
                  <select v-model="editQuality" class="select">
                    <option value="">Любое</option>
                    <option value="2160p">2160p / 4K</option>
                    <option value="1080p">1080p</option>
                    <option value="720p">720p</option>
                    <option value="480p">480p</option>
                  </select>
                </label>
                <label class="field">
                  <span>Озвучка / студия</span>
                  <input
                    v-model="editTranslation"
                    class="input"
                    type="text"
                    placeholder="например LostFilm или MVO"
                    spellcheck="false"
                  />
                </label>
              </div>
              <div class="edit-foot">
                <label class="checkbox">
                  <input v-model="editAutoDownload" type="checkbox" />
                  Автоматически скачивать новые серии
                </label>
                <div class="edit-actions">
                  <button class="btn primary small" type="button" :disabled="editSaving" @click="saveEdit(item)">
                    <span v-if="editSaving" class="spinner" />
                    <template v-else><Icon name="check" :size="15" /> Сохранить</template>
                  </button>
                  <button class="btn ghost small" type="button" @click="editingId = null">Отмена</button>
                </div>
              </div>
            </div>

            <div class="seasons">
              <div v-for="p in item.progress" :key="p.season" class="season-row">
                <div class="season-head">
                  <span class="season-name">Сезон {{ p.season }}</span>
                  <span class="season-text">{{ progressText(p) }}</span>
                  <span v-if="p.complete" class="badge ok">полностью</span>
                  <span v-if="p.newEpisodes?.length" class="badge ok new">
                    Новые: {{ formatRanges(p.newEpisodes) }}
                  </span>
                </div>
                <div v-if="p.total" class="progress-track">
                  <div class="progress-fill" :style="{ width: `${progressPct(p)}%` }" />
                </div>
                <div class="season-sub">
                  <span>Скачано: {{ p.grabbedEpisodes.length ? formatRanges(p.grabbedEpisodes) : '—' }}</span>
                  <span v-if="p.total"> · {{ p.episodes.length }} из {{ p.total }} серий</span>
                  <span v-if="p.newEpisodes?.length" class="new-count">
                    · новых: {{ p.newEpisodes.length }}
                  </span>
                </div>
              </div>
              <div v-if="!item.progress.length" class="hint no-progress">
                Серии ещё не найдены. Нажмите «Проверить», чтобы просканировать RuTracker.
              </div>
            </div>

            <div v-if="item.releases.length" class="tracked-releases">
              <div class="tracked-releases-head">
                <span class="hint">Раздачи сериала · {{ item.releases.length }}</span>
              </div>
              <div class="trelease-list">
                <div
                  v-for="rel in sortedReleases(item)"
                  :key="rel.topicId"
                  class="trelease-row"
                  :class="{ 'is-new': rel.isNew }"
                >
                  <div class="trelease-main">
                    <div class="trelease-title" :title="rel.title">{{ rel.title }}</div>
                    <div class="trelease-meta">
                      <span v-if="parsedEpisodeLabel(rel.parsed)">{{ parsedEpisodeLabel(rel.parsed) }}</span>
                      <span v-if="qualityLabel(rel.parsed)">{{ qualityLabel(rel.parsed) }}</span>
                      <span class="seeds">▲ {{ rel.seeds }}</span>
                      <span>{{ rel.sizeText || formatBytes(rel.sizeBytes) }}</span>
                      <span v-if="rel.isNew" class="new-tag">новое</span>
                    </div>
                  </div>
                  <div class="trelease-actions">
                    <span v-if="rel.grabbed" class="badge ok">в qBittorrent</span>
                    <button
                      v-else
                      class="btn small"
                      type="button"
                      :disabled="rt.isBusy(`tgrab:${rel.topicId}`)"
                      @click="rt.downloadTracked(item.id, rel.topicId, rel.parsed.primaryName || item.title)"
                    >
                      <span v-if="rt.isBusy(`tgrab:${rel.topicId}`)" class="spinner" />
                      <template v-else><Icon name="download" :size="14" /> Скачать</template>
                    </button>
                  </div>
                </div>
              </div>
            </div>
          </article>
        </div>
      </section>
    </template>
  </div>
</template>

<style scoped lang="scss">
.trackers-page {
  max-width: 1180px;
}
.trackers-header {
  display: flex;
  align-items: flex-start;
  justify-content: space-between;
  gap: 16px;
  flex-wrap: wrap;
}
.trackers-header h1 {
  margin: 0 0 4px;
}
.trackers-header .hint {
  margin: 0;
}
.header-status {
  display: flex;
  align-items: center;
  gap: 8px;
}
.header-status .dot {
  width: 7px;
  height: 7px;
  border-radius: 50%;
  background: var(--success);
}

.connect-card {
  max-width: 560px;
}
.connect-card h2 {
  display: flex;
  align-items: center;
  gap: 8px;
  margin: 0;
  font-size: 17px;
}
.connect-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 12px;
  margin-bottom: 10px;
}
.connect-form {
  display: flex;
  flex-direction: column;
  gap: 12px;
  margin-top: 16px;
}
.connect-actions {
  display: flex;
  align-items: center;
  gap: 8px;
  flex-wrap: wrap;
}
.error-line {
  margin-top: 12px;
  padding: 10px 12px;
  border-radius: 10px;
  border: 1px solid rgba(255, 92, 122, 0.35);
  background: rgba(255, 92, 122, 0.08);
  color: var(--danger);
  font-size: 13px;
  line-height: 1.4;
  overflow-wrap: anywhere;
}

.toolbar {
  display: flex;
  flex-direction: column;
  gap: 12px;
  margin-bottom: 14px;
}
.search-bar {
  display: flex;
  align-items: center;
  gap: 10px;
  padding: 8px 10px 8px 14px;
  border-radius: var(--radius-l);
  background: var(--bg-elev);
  border: 1px solid var(--border);
  color: var(--muted);
  max-width: 860px;
}
.search-bar:focus-within {
  border-color: var(--accent);
}
.search-input {
  flex: 1;
  min-width: 0;
  background: none;
  border: none;
  outline: none;
  font-size: 16px;
  color: var(--text);
  padding: 4px 0;
}
.search-input::placeholder {
  color: var(--muted);
}
.search-bar .btn {
  min-height: 38px;
}
.filter-rows {
  display: flex;
  flex-direction: column;
  gap: 8px;
}
.filter-row {
  display: flex;
  align-items: flex-start;
  gap: 10px;
  flex-wrap: wrap;
}
.filter-label {
  min-width: 64px;
  padding-top: 8px;
  font-size: 12px;
  font-weight: 650;
  color: var(--muted);
}
.chips {
  display: flex;
  flex-wrap: wrap;
  gap: 8px;
}
.chip {
  min-height: 34px;
  padding: 6px 13px;
  border-radius: var(--radius-pill);
  border: 1px solid var(--border);
  background: var(--bg-elev);
  color: var(--text-dim);
  font-size: 13px;
  font-weight: 600;
  cursor: pointer;
  transition:
    background-color 0.15s ease,
    border-color 0.15s ease,
    color 0.15s ease;
}
.chip:hover {
  border-color: var(--border-strong);
  color: var(--text);
}
.chip:focus-visible {
  outline: 3px solid var(--tv-focus);
  outline-offset: 2px;
}
.chip.active {
  background: var(--accent-soft);
  border-color: var(--accent);
  color: var(--accent-strong);
}
.chip.compact {
  min-height: 30px;
  padding: 4px 11px;
  font-size: 12.5px;
}
.filter-row .filter-label {
  padding-top: 6px;
}
.filter-row:first-child .filter-label {
  padding-top: 9px;
}

.tabs {
  display: flex;
  gap: 4px;
  border-bottom: 1px solid var(--border);
  margin-bottom: 18px;
}
.tab {
  display: inline-flex;
  align-items: center;
  gap: 7px;
  min-height: 42px;
  padding: 8px 14px;
  border: none;
  border-bottom: 2px solid transparent;
  background: transparent;
  color: var(--muted);
  font-size: 14px;
  font-weight: 600;
  cursor: pointer;
  margin-bottom: -1px;
}
.tab:hover {
  color: var(--text);
}
.tab:focus-visible {
  outline: 3px solid var(--tv-focus);
  outline-offset: -3px;
  border-radius: 8px;
}
.tab.active {
  color: var(--text);
  border-bottom-color: var(--accent);
}
.tab-count {
  padding: 1px 7px;
  border-radius: 999px;
  background: var(--surface);
  border: 1px solid var(--border);
  font-size: 11px;
  color: var(--text-dim);
}
.new-pill {
  padding: 1px 7px;
  border-radius: 999px;
  background: var(--accent);
  color: var(--accent-ink);
  font-size: 11px;
  font-weight: 800;
}

.results-head {
  margin-bottom: 10px;
}
.release-list {
  display: flex;
  flex-direction: column;
  gap: 10px;
}
.release-row {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 16px;
  padding: 14px 16px;
  border-radius: var(--radius-m);
  background: var(--bg-elev);
  border: 1px solid var(--border);
}
.release-main {
  min-width: 0;
  flex: 1;
  display: flex;
  flex-direction: column;
  gap: 7px;
}
.release-title {
  font-size: 14.5px;
  font-weight: 650;
  color: var(--text);
  line-height: 1.35;
  display: -webkit-box;
  -webkit-line-clamp: 2;
  -webkit-box-orient: vertical;
  overflow: hidden;
}
.release-badges {
  display: flex;
  flex-wrap: wrap;
  gap: 6px;
}
.release-badges .badge {
  max-width: 100%;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}
.release-badges .badge.kind {
  color: var(--text);
}
.release-badges .badge.ep {
  color: var(--accent-strong);
  border-color: rgba(245, 197, 24, 0.32);
  background: var(--accent-soft);
}
.release-badges .badge.tr {
  max-width: 260px;
}
.release-meta {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 4px 12px;
  font-size: 12px;
  color: var(--muted);
}
.release-meta .meta-forum {
  max-width: 260px;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}
.release-meta .seeds {
  color: var(--success);
  font-weight: 650;
}
.release-meta .leech {
  color: var(--danger);
  font-weight: 650;
}
.release-meta .downloads {
  color: var(--text-dim);
  font-weight: 600;
}
.release-actions {
  flex: none;
  display: flex;
  flex-direction: column;
  align-items: stretch;
  gap: 7px;
  min-width: 132px;
}
.release-actions .spinner,
.btn .spinner {
  width: 15px;
  height: 15px;
  border-width: 2px;
}
.more-row {
  display: flex;
  justify-content: center;
  padding-top: 16px;
}
.error-card {
  display: flex;
  flex-direction: column;
  gap: 10px;
}
.error-card .error-line {
  margin-top: 0;
}
.error-actions {
  display: flex;
  gap: 8px;
  flex-wrap: wrap;
}

.tracking-toolbar {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 12px;
  flex-wrap: wrap;
  margin-bottom: 14px;
}
.tracked-list {
  display: flex;
  flex-direction: column;
  gap: 14px;
}
.tracked-card {
  padding: 16px 18px;
  display: flex;
  flex-direction: column;
  gap: 12px;
}
.tracked-head {
  display: flex;
  align-items: flex-start;
  justify-content: space-between;
  gap: 14px;
  flex-wrap: wrap;
}
.tracked-title-wrap {
  min-width: 0;
  flex: 1;
  display: flex;
  flex-direction: column;
  gap: 7px;
}
.tracked-title {
  margin: 0;
  font-size: 17px;
  line-height: 1.3;
  color: var(--text);
  overflow-wrap: anywhere;
}
.tracked-sub {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 6px;
}
.tracked-actions {
  display: flex;
  align-items: center;
  flex-wrap: wrap;
  gap: 6px;
}
.toggle {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  font-size: 12.5px;
  color: var(--text-dim);
  padding: 4px 8px;
  border-radius: 8px;
  border: 1px solid var(--border);
  background: rgba(255, 255, 255, 0.025);
  cursor: pointer;
  user-select: none;
}
.toggle input {
  accent-color: var(--accent);
  width: 15px;
  height: 15px;
}
.toggle.busy {
  opacity: 0.55;
}
.tracked-error {
  margin-top: 0;
}

.edit-panel {
  padding: 14px;
  border-radius: var(--radius-m);
  border: 1px solid var(--border);
  background: #0b0e16;
  display: flex;
  flex-direction: column;
  gap: 12px;
}
.edit-grid {
  display: grid;
  grid-template-columns: repeat(auto-fit, minmax(180px, 1fr));
  gap: 10px;
}
.edit-foot {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 12px;
  flex-wrap: wrap;
}
.edit-actions {
  display: flex;
  gap: 8px;
}

.seasons {
  display: flex;
  flex-direction: column;
  gap: 10px;
}
.season-row {
  display: flex;
  flex-direction: column;
  gap: 5px;
}
.season-head {
  display: flex;
  align-items: center;
  flex-wrap: wrap;
  gap: 8px;
  font-size: 13px;
}
.season-name {
  font-weight: 700;
  color: var(--text);
}
.season-text {
  color: var(--text-dim);
}
.season-sub {
  font-size: 12px;
  color: var(--muted);
}
.season-sub .new-count {
  color: var(--accent-strong);
}
.no-progress {
  margin: 2px 0;
}

.tracked-releases {
  border-top: 1px solid var(--border);
  padding-top: 12px;
  display: flex;
  flex-direction: column;
  gap: 8px;
}
.tracked-releases-head {
  display: flex;
  justify-content: space-between;
}
.trelease-list {
  display: flex;
  flex-direction: column;
  gap: 6px;
  max-height: 260px;
  overflow-y: auto;
  padding-right: 4px;
}
.trelease-row {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 12px;
  padding: 8px 10px;
  border-radius: 9px;
  background: rgba(255, 255, 255, 0.025);
  border: 1px solid var(--border);
}
.trelease-row.is-new {
  border-color: rgba(245, 197, 24, 0.35);
  background: rgba(245, 197, 24, 0.055);
}
.trelease-main {
  min-width: 0;
  flex: 1;
  display: flex;
  flex-direction: column;
  gap: 4px;
}
.trelease-title {
  font-size: 13px;
  color: var(--text-dim);
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}
.trelease-meta {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 4px 10px;
  font-size: 11.5px;
  color: var(--muted);
}
.trelease-meta .seeds {
  color: var(--success);
  font-weight: 650;
}
.new-tag {
  color: var(--accent-strong);
  font-weight: 700;
}
.trelease-actions {
  flex: none;
  display: flex;
  align-items: center;
}

@media (max-width: 760px) {
  .release-row {
    flex-direction: column;
    align-items: stretch;
  }
  .release-actions {
    flex-direction: row;
  }
  .release-actions .btn {
    flex: 1;
  }
  .tracked-head {
    flex-direction: column;
  }
  .release-badges .badge.tr {
    max-width: 100%;
  }
}

/* Android TV: flat canvas, horizontal tabs/filters, bounded results list */
:global(html.platform-bigpicture .trackers-page) {
  max-width: none;
  height: 100%;
  min-height: 0;
  display: flex;
  flex-direction: column;
  overflow: hidden;
  padding: 0 28px 16px;
}
:global(html.platform-bigpicture .trackers-page .trackers-header) {
  flex: none;
  margin: 0 0 8px;
  align-items: center;
}
:global(html.platform-bigpicture .trackers-page .trackers-header h1) {
  font-size: 28px;
}
:global(html.platform-bigpicture .trackers-page .trackers-header .hint) {
  font-size: 13px;
}
:global(html.platform-bigpicture .trackers-page .connect-card) {
  max-width: 760px;
  margin: 4vh auto 0;
  padding: 0;
  border: none;
  border-radius: 0;
  background: transparent;
  width: 100%;
}
:global(html.platform-bigpicture .trackers-page .connect-card h2) {
  font-size: 20px;
}
:global(html.platform-bigpicture .trackers-page .connect-form) {
  display: grid;
  grid-template-columns: repeat(2, minmax(0, 1fr));
  gap: 12px 18px;
  align-items: end;
  margin-top: 12px;
}
:global(html.platform-bigpicture .trackers-page .connect-actions) {
  grid-column: 1 / -1;
  margin-top: 2px;
}
:global(html.platform-bigpicture .trackers-page .toolbar) {
  flex: none;
  gap: 6px;
  margin-bottom: 6px;
}
:global(html.platform-bigpicture .trackers-page .search-bar) {
  max-width: none;
  padding: 2px 0;
  border: none;
  border-bottom: 1px solid var(--border);
  border-radius: 0;
  background: transparent;
}
:global(html.platform-bigpicture .trackers-page .search-bar:focus-within) {
  border-bottom: 2px solid var(--accent);
  outline: none;
}
:global(html.platform-bigpicture .trackers-page .search-input) {
  height: 36px;
  font-size: 15.5px;
}
:global(html.platform-bigpicture .trackers-page .search-input:focus) {
  outline: none !important;
}
:global(html.platform-bigpicture .trackers-page .search-bar .btn) {
  min-height: 36px;
}
:global(html.platform-bigpicture .trackers-page .filter-rows) {
  gap: 3px;
}
:global(html.platform-bigpicture .trackers-page .filter-row) {
  align-items: center;
  gap: 6px;
  min-height: 30px;
}
:global(html.platform-bigpicture .trackers-page .filter-label),
:global(html.platform-bigpicture .trackers-page .filter-row .filter-label),
:global(html.platform-bigpicture .trackers-page .filter-row:first-child .filter-label) {
  min-width: 68px;
  padding-top: 0;
  font-size: 11.5px;
}
:global(html.platform-bigpicture .trackers-page .chips) {
  gap: 4px;
}
:global(html.platform-bigpicture .trackers-page .chip) {
  min-height: 28px;
  padding: 4px 10px;
  border-color: transparent;
  background: transparent;
  font-size: 12px;
}
:global(html.platform-bigpicture .trackers-page .chip.active) {
  background: rgba(245, 197, 24, 0.1);
  border-color: rgba(245, 197, 24, 0.55);
}
:global(html.platform-bigpicture .trackers-page .chip.compact) {
  min-height: 26px;
  padding: 3px 8px;
  font-size: 11.5px;
}
:global(html.platform-bigpicture .trackers-page .tabs) {
  flex: none;
  margin-bottom: 6px;
}
:global(html.platform-bigpicture .trackers-page .tab) {
  min-height: 34px;
  padding: 5px 12px;
  font-size: 13px;
}
:global(html.platform-bigpicture .trackers-page .tab-panel) {
  flex: 1 1 auto;
  min-height: 0;
  display: flex;
  flex-direction: column;
  overflow: hidden;
}
:global(html.platform-bigpicture .trackers-page .results-head) {
  flex: none;
  margin-bottom: 4px;
}
:global(html.platform-bigpicture .trackers-page .release-list) {
  flex: 1 1 auto;
  min-height: 0;
  gap: 0;
  overflow-y: auto;
  overflow-x: hidden;
  padding-right: 4px;
  scrollbar-width: none;
}
:global(html.platform-bigpicture .trackers-page .release-list::-webkit-scrollbar),
:global(html.platform-bigpicture .trackers-page .tracked-list::-webkit-scrollbar) {
  display: none;
}
:global(html.platform-bigpicture .trackers-page .release-row) {
  padding: 10px 4px;
  gap: 12px;
  border: none;
  border-bottom: 1px solid var(--border);
  border-radius: 0;
  background: transparent;
}
:global(html.platform-bigpicture .trackers-page .release-title) {
  font-size: 13.5px;
  -webkit-line-clamp: 1;
}
:global(html.platform-bigpicture .trackers-page .release-badges) {
  gap: 4px;
}
:global(html.platform-bigpicture .trackers-page .release-actions) {
  gap: 6px;
}
:global(html.platform-bigpicture .trackers-page .release-actions .btn) {
  min-height: 34px;
  background: transparent;
  border-color: var(--border);
}
:global(html.platform-bigpicture .trackers-page .release-actions .btn.primary) {
  background: var(--accent);
  border-color: var(--accent);
  color: var(--accent-ink);
}
:global(html.platform-bigpicture .trackers-page .more-row) {
  display: none;
}
:global(html.platform-bigpicture .trackers-page .tracking-toolbar) {
  flex: none;
  margin-bottom: 6px;
}
:global(html.platform-bigpicture .trackers-page .tracked-list) {
  flex: 1 1 auto;
  min-height: 0;
  overflow-y: auto;
  gap: 0;
  scrollbar-width: none;
  padding-right: 4px;
}
:global(html.platform-bigpicture .trackers-page .tracked-card) {
  border: none;
  border-bottom: 1px solid var(--border);
  border-radius: 0;
  background: transparent;
  padding: 10px 2px;
}
:global(html.platform-bigpicture .trackers-page .empty-state) {
  flex: 1 1 auto;
  padding: 16px;
  gap: 6px;
  justify-content: center;
}
:global(html.platform-bigpicture .trackers-page .empty-state h3) {
  font-size: 18px;
}
:global(html.platform-bigpicture .trackers-page .empty-state p) {
  margin: 0;
  max-width: 560px;
  font-size: 13px;
}
:global(html.platform-bigpicture .trackers-page .error-card) {
  border: none;
  border-radius: 0;
  background: transparent;
  padding: 0 0 8px;
}
</style>
