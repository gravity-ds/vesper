<script setup lang="ts">
import { nextTick, onMounted, ref } from 'vue';
import { useRouter } from 'vue-router';
import Icon from '@/components/Icon.vue';
import { api } from '@/lib/api';
import type { DiscoveredServer, DiscoveryDiagnostics, ServerProbe } from '@/lib/types';
import { useSessionStore } from '@/stores/session';
import logoUrl from '@/assets/vesper-icon.png';

const session = useSessionStore();
const router = useRouter();

const url = ref('');
const username = ref('');
const password = ref('');
const probe = ref<ServerProbe | null>(null);
const probing = ref(false);
const submitting = ref(false);
const error = ref<string | null>(null);
const selectingId = ref<string | null>(null);
const usernameInput = ref<HTMLInputElement | null>(null);
const discovered = ref<DiscoveredServer[]>([]);
const diagnostics = ref<DiscoveryDiagnostics | null>(null);
const discovering = ref(false);
const discoverDone = ref(false);
const discoverError = ref<string | null>(null);

function normalizeForCompare(value: string): string {
  return value.trim().replace(/\/+$/, '').toLowerCase();
}

function isSelected(server: DiscoveredServer): boolean {
  return normalizeForCompare(url.value) === normalizeForCompare(server.url);
}

async function discover(focusAfter = false): Promise<void> {
  if (discovering.value) return;
  discovering.value = true;
  discoverDone.value = false;
  discoverError.value = null;
  diagnostics.value = null;
  try {
    const result = await withTimeout(
      api.discoverServers(),
      15000,
      'Поиск серверов занял слишком много времени.',
    );
    discovered.value = result.servers;
    diagnostics.value = result.diagnostics;
    discoverDone.value = true;
    if (result.servers.length === 1 && result.servers[0].verified && !url.value.trim()) {
      selectDiscovered(result.servers[0], focusAfter);
    }
  } catch (e) {
    discovered.value = [];
    discoverDone.value = true;
    discoverError.value = e instanceof Error ? e.message : String(e);
  } finally {
    discovering.value = false;
  }
}

function selectDiscovered(server: DiscoveredServer, focus = true): void {
  url.value = server.url;
  error.value = null;
  probe.value = {
    url: server.url,
    name: server.name,
    version: server.version ?? null,
    serverId: server.serverId ?? null,
    startupComplete: server.startupComplete,
  };
  if (focus) {
    void nextTick(() => usernameInput.value?.focus());
  }
}

onMounted(async () => {
  if (!session.ready) await session.bootstrap();
  void discover();
});

function withTimeout<T>(promise: Promise<T>, ms: number, message: string): Promise<T> {
  return new Promise<T>((resolve, reject) => {
    const timer = window.setTimeout(() => reject(new Error(message)), ms);
    promise.then(
      (value) => {
        window.clearTimeout(timer);
        resolve(value);
      },
      (err) => {
        window.clearTimeout(timer);
        reject(err);
      },
    );
  });
}

async function doProbe() {
  if (probing.value) return;
  error.value = null;
  probe.value = null;
  const value = url.value.trim();
  if (!value) {
    error.value = 'Введите адрес сервера Jellyfin';
    return;
  }
  probing.value = true;
  try {
    probe.value = await withTimeout(
      api.probeServer(value),
      30000,
      'Сервер не ответил за 30 секунд. Проверьте адрес и доступность Jellyfin.',
    );
    url.value = probe.value.url;
  } catch (e) {
    error.value = e instanceof Error ? e.message : String(e);
  } finally {
    probing.value = false;
  }
}

async function submit() {
  if (submitting.value) return;
  error.value = null;
  if (!url.value.trim()) {
    error.value = 'Введите адрес сервера Jellyfin';
    return;
  }
  if (!username.value.trim()) {
    error.value = 'Введите имя пользователя';
    return;
  }
  submitting.value = true;
  try {
    await withTimeout(
      session.login(url.value.trim(), username.value.trim(), password.value),
      60000,
      'Не удалось войти: сервер не ответил за 60 секунд.',
    );
    password.value = '';
    await router.push({ name: 'home' });
  } catch (e) {
    error.value = e instanceof Error ? e.message : String(e);
  } finally {
    submitting.value = false;
  }
}

async function useSaved(id: string) {
  selectingId.value = id;
  error.value = null;
  try {
    await session.selectServer(id);
    await router.push({ name: 'home' });
  } catch (e) {
    error.value = e instanceof Error ? e.message : String(e);
  } finally {
    selectingId.value = null;
  }
}

async function removeSaved(id: string) {
  try {
    await session.removeServer(id);
  } catch (e) {
    error.value = e instanceof Error ? e.message : String(e);
  }
}
</script>

<template>
  <div class="setup" data-tauri-drag-region="deep">
    <div class="setup-shell">
      <header class="setup-head">
        <div class="logo" aria-hidden="true">
          <img :src="logoUrl" width="40" height="40" alt="" draggable="false" />
        </div>
        <div class="setup-heading">
          <h1>Vesper</h1>
          <p>Клиент Jellyfin с ядром на Rust: медиатека, музыка, SyncPlay, пульт и загрузки qBittorrent.</p>
        </div>
      </header>

      <section class="card connect">
        <div class="connect-cols">
          <div class="connect-form">
            <h2>{{ session.servers.length ? 'Добавить сервер' : 'Подключение к Jellyfin' }}</h2>

            <form class="form" @submit.prevent="submit">
              <label class="field">
                <span>Адрес сервера</span>
                <div class="url-row">
                  <input
                    v-model="url"
                    class="input"
                    type="text"
                    inputmode="url"
                    placeholder="https://jellyfin.example.org или 192.168.1.10:8096"
                    autocomplete="off"
                    spellcheck="false"
                  />
                  <button class="btn probe-btn" type="button" :disabled="probing" @click="doProbe">
                    <span v-if="probing" class="spinner" />
                    <template v-else>Проверить</template>
                  </button>
                </div>
              </label>

              <div v-if="probe" class="probe">
                <span class="badge ok"><Icon name="check" :size="13" /> {{ probe.name }}</span>
                <span v-if="probe.version" class="hint">Jellyfin {{ probe.version }}</span>
                <span v-if="!probe.startupComplete" class="badge warn">Мастер настройки не завершён</span>
              </div>

              <div class="field-row">
                <label class="field">
                  <span>Имя пользователя</span>
                  <input
                    ref="usernameInput"
                    v-model="username"
                    class="input"
                    type="text"
                    autocomplete="username"
                    spellcheck="false"
                  />
                </label>
                <label class="field">
                  <span>Пароль</span>
                  <input v-model="password" class="input" type="password" autocomplete="current-password" />
                </label>
              </div>

              <div v-if="error" class="error" role="alert">{{ error }}</div>

              <button class="btn primary submit" type="submit" :disabled="submitting">
                <span v-if="submitting" class="spinner" />
                <span>{{ submitting ? 'Подключаемся…' : 'Войти' }}</span>
              </button>
              <p class="hint">Пароль не сохраняется: Vesper обменивает его на токен доступа Jellyfin и хранит только токен.</p>
            </form>
          </div>

          <aside class="connect-side">
            <div class="discover" :class="{ done: discoverDone, err: discoverError }">
              <div class="discover-head">
                <div class="discover-title">
                  <span class="discover-pulse" :class="{ active: discovering }" aria-hidden="true" />
                  <span>Автопоиск в локальной сети</span>
                </div>
                <button
                  class="btn ghost small"
                  type="button"
                  :disabled="discovering"
                  @click="discover(true)"
                >
                  <span v-if="discovering" class="spinner sm" />
                  <Icon v-else name="search" :size="14" />
                  {{ discovering ? 'Ищем…' : discovered.length ? 'Искать снова' : 'Найти серверы' }}
                </button>
              </div>

              <div v-if="discovering" class="discover-status">
                Отправляем UDP-запрос автообнаружения Jellyfin (порт 7359)…
              </div>

              <div v-else-if="discovered.length" class="discover-list">
                <button
                  v-for="s in discovered"
                  :key="s.serverId || s.url"
                  type="button"
                  class="discover-row"
                  :class="{ active: isSelected(s), unverified: !s.verified }"
                  :title="s.verified ? s.url : `${s.url} — сервер не ответил на проверку`"
                  @click="selectDiscovered(s)"
                >
                  <span class="discover-dot" :class="{ ok: s.verified }" aria-hidden="true" />
                  <span class="discover-info">
                    <span class="discover-name">
                      {{ s.name }}
                      <span v-if="s.version" class="discover-ver">Jellyfin {{ s.version }}</span>
                    </span>
                    <span class="discover-url">{{ s.url }}</span>
                  </span>
                  <span class="discover-pick">{{ isSelected(s) ? 'Выбран' : 'Выбрать' }}</span>
                </button>
              </div>

              <div v-else-if="discoverDone" class="discover-status">
                <template v-if="discoverError">Не удалось выполнить поиск: {{ discoverError }}</template>
                <template v-else>
                  Серверы в локальной сети не найдены. Если Jellyfin работает на другом устройстве,
                  через интернет или VPN, введите его адрес вручную слева.
                </template>
              </div>

              <details v-if="diagnostics" class="discover-diag">
                <summary>Диагностика поиска</summary>
                <div class="diag-line">
                  Интерфейсов: {{ diagnostics.interfaces.length }} · отправлено UDP-пакетов:
                  {{ diagnostics.packetsSent }} · ответов: {{ diagnostics.responsesReceived }} ·
                  серверов: {{ diagnostics.serversFound }} · {{ diagnostics.elapsedMs }} мс
                </div>
                <div v-if="!diagnostics.limitedBroadcastSent" class="diag-line warn">
                  Широковещательный UDP-запрос (255.255.255.255) не отправлен.
                </div>
                <div
                  v-for="iface in diagnostics.interfaces"
                  :key="`${iface.name}-${iface.address}`"
                  class="diag-line"
                >
                  {{ iface.name }} ({{ iface.address }}) →
                  {{ iface.broadcast || 'broadcast не определён' }}:
                  {{ iface.bound ? `сокет открыт, отправлено ${iface.packetsSent}` : 'сокет не открыт' }}
                  <template v-if="iface.errors.length"> — {{ iface.errors.join('; ') }}</template>
                </div>
                <div v-for="(note, i) in diagnostics.notes" :key="i" class="diag-line">
                  {{ note }}
                </div>
              </details>
            </div>

            <section v-if="session.servers.length" class="saved-panel">
              <div class="side-heading">Сохранённые серверы</div>
              <div class="saved-list">
                <div v-for="s in session.servers" :key="s.id" class="saved-row">
                  <div class="saved-info">
                    <div class="saved-name">
                      {{ s.name }}
                      <span v-if="s.active" class="badge ok">активен</span>
                    </div>
                    <div class="saved-meta">{{ s.userName }} · {{ s.url }}</div>
                  </div>
                  <div class="saved-actions">
                    <button
                      class="btn primary small"
                      type="button"
                      :disabled="selectingId === s.id"
                      @click="useSaved(s.id)"
                    >
                      {{ s.active ? 'Открыть' : 'Войти' }}
                    </button>
                    <button
                      class="btn ghost icon small"
                      type="button"
                      title="Удалить сервер"
                      aria-label="Удалить сервер"
                      @click="removeSaved(s.id)"
                    >
                      <Icon name="trash" :size="16" />
                    </button>
                  </div>
                </div>
              </div>
              <p class="hint">Токены хранятся в системном хранилище ключей (или в защищённом файле 0600 как запасной вариант).</p>
            </section>
          </aside>
        </div>
      </section>
    </div>
  </div>
</template>

<style scoped lang="scss">
.setup {
  position: relative;
  height: 100%;
  min-height: 0;
  overflow-y: auto;
  display: flex;
  flex-direction: column;
  align-items: center;
  justify-content: flex-start;
  padding: 18px 20px 20px;
  background: var(--bg);
}
.setup-shell {
  width: 100%;
  max-width: 1080px;
  margin: auto 0;
  display: flex;
  flex-direction: column;
  align-items: center;
}
.setup-head {
  position: relative;
  display: flex;
  align-items: center;
  gap: 12px;
  width: 100%;
  margin-bottom: 14px;
  text-align: left;
}
.setup-head .logo {
  flex: none;
}
.setup-head .logo img {
  display: block;
  width: 40px;
  height: 40px;
}
.setup-heading {
  min-width: 0;
}
.setup-head h1 {
  margin: 0;
  font-size: 26px;
  line-height: 1.1;
  letter-spacing: -0.03em;
}
.setup-head p {
  margin: 3px 0 0;
  color: var(--text-dim);
  font-size: 12.5px;
  line-height: 1.35;
}
.card.connect {
  width: 100%;
  padding: 16px 18px 18px;
}
.connect-cols {
  display: flex;
  align-items: stretch;
  gap: 20px;
}
.connect-form {
  flex: 1 1 0;
  min-width: 0;
}
.connect-side {
  flex: 1 1 0;
  min-width: 0;
  display: flex;
  flex-direction: column;
  gap: 10px;
  padding-left: 20px;
  border-left: 1px solid var(--border);
}
.card h2 {
  margin: 0 0 10px;
  font-size: 16px;
}
.discover {
  padding: 10px 11px;
  border-radius: 12px;
  border: 1px solid var(--border);
  background: rgba(255, 255, 255, 0.025);
}
.discover-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 10px;
}
.discover-title {
  display: flex;
  align-items: center;
  gap: 8px;
  min-width: 0;
  font-size: 13px;
  font-weight: 600;
  color: var(--text);
}
.discover-title > span:last-child {
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}
.discover-pulse {
  position: relative;
  width: 8px;
  height: 8px;
  border-radius: 50%;
  background: var(--muted);
  flex: none;
}
.discover-pulse.active {
  background: var(--accent-strong);
}
.discover-pulse.active::after {
  content: '';
  position: absolute;
  inset: -4px;
  border-radius: 50%;
  border: 1.5px solid var(--accent-strong);
  animation: discover-ping 1.1s ease-out infinite;
}
@keyframes discover-ping {
  from {
    opacity: 0.85;
    transform: scale(0.55);
  }
  to {
    opacity: 0;
    transform: scale(1.35);
  }
}
.discover .btn.small {
  flex: none;
  height: 32px;
  min-height: 32px;
  padding: 0 10px;
  font-size: 12.5px;
  gap: 6px;
}
.discover .spinner.sm {
  width: 13px;
  height: 13px;
  border-width: 2px;
}
.discover-status {
  margin-top: 8px;
  font-size: 12.5px;
  line-height: 1.45;
  color: var(--muted);
}
.discover.err .discover-status {
  color: #ffb3c1;
}
.discover-list {
  display: flex;
  flex-direction: column;
  gap: 6px;
  margin-top: 9px;
}
.discover-row {
  display: flex;
  align-items: center;
  gap: 10px;
  width: 100%;
  padding: 8px 10px;
  border-radius: 10px;
  border: 1px solid var(--border);
  background: var(--surface);
  color: var(--text);
  text-align: left;
  transition:
    border-color 0.16s ease,
    background-color 0.16s ease;
}
.discover-row:hover {
  background: var(--surface-hover);
  border-color: var(--border-strong);
}
.discover-row.active {
  border-color: var(--accent);
  background: var(--accent-soft);
}
.discover-dot {
  width: 8px;
  height: 8px;
  border-radius: 50%;
  background: var(--warning);
  flex: none;
}
.discover-dot.ok {
  background: var(--success);
}
.discover-info {
  display: flex;
  flex-direction: column;
  gap: 2px;
  min-width: 0;
  flex: 1;
}
.discover-name {
  display: flex;
  align-items: center;
  gap: 7px;
  font-size: 13px;
  font-weight: 600;
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}
.discover-ver {
  font-size: 11px;
  font-weight: 500;
  color: var(--muted);
  flex: none;
}
.discover-url {
  font-size: 12px;
  color: var(--text-dim);
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}
.discover-pick {
  font-size: 11.5px;
  font-weight: 600;
  color: var(--accent-strong);
  flex: none;
}
.discover-row.active .discover-pick {
  color: var(--text);
}
.discover-row.unverified {
  opacity: 0.82;
}
.discover-diag {
  margin-top: 8px;
  border-top: 1px solid var(--border);
  padding-top: 6px;
  font-size: 11.5px;
  color: var(--muted);
}
.discover-diag summary {
  cursor: pointer;
  font-weight: 550;
  color: var(--text-dim);
  padding: 2px 0;
}
.discover-diag summary:focus-visible {
  outline: 2px solid var(--accent-strong);
  outline-offset: 2px;
  border-radius: 4px;
}
.diag-line {
  margin-top: 4px;
  line-height: 1.4;
  overflow-wrap: anywhere;
}
.diag-line.warn {
  color: var(--warning);
}
.form {
  display: flex;
  flex-direction: column;
  gap: 10px;
}
.field > span {
  font-size: 12px;
}
.form .input {
  min-height: 42px;
  padding: 8px 11px;
  font-size: 14px;
}
.field-row {
  display: flex;
  gap: 10px;
}
.field-row .field {
  flex: 1 1 0;
  min-width: 0;
}
.url-row {
  display: flex;
  gap: 8px;
}
.url-row .input {
  flex: 1;
  min-width: 0;
}
.probe-btn {
  flex: none;
  min-height: 42px;
  padding: 8px 14px;
}
.probe {
  display: flex;
  align-items: center;
  gap: 10px;
  flex-wrap: wrap;
}
.error {
  padding: 8px 11px;
  border-radius: 10px;
  border: 1px solid rgba(255, 92, 122, 0.35);
  background: rgba(255, 92, 122, 0.1);
  color: #ffb3c1;
  font-size: 13px;
}
.submit {
  margin-top: 2px;
  width: 100%;
  min-height: 42px;
  padding: 10px 16px;
}
.saved-panel {
  padding: 10px 12px;
  border-radius: 12px;
  border: 1px solid var(--border);
  background: rgba(255, 255, 255, 0.025);
  display: flex;
  flex-direction: column;
  gap: 8px;
}
.side-heading {
  font-size: 13px;
  font-weight: 600;
  color: var(--text);
}
.saved-list {
  display: flex;
  flex-direction: column;
  gap: 6px;
  max-height: 148px;
  overflow-y: auto;
}
.saved-row {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 10px;
  padding: 7px 10px;
  border-radius: 10px;
  background: var(--surface);
  border: 1px solid var(--border);
}
.saved-info {
  min-width: 0;
}
.saved-name {
  display: flex;
  align-items: center;
  gap: 8px;
  font-weight: 650;
  font-size: 13.5px;
}
.saved-meta {
  font-size: 12px;
  color: var(--muted);
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}
.saved-actions {
  display: flex;
  align-items: center;
  gap: 4px;
  flex: none;
}
.saved-actions .btn.small {
  height: 32px;
  min-height: 32px;
}
.saved-actions .btn.icon.small {
  width: 32px;
  padding: 0;
}
.hint {
  margin: 0;
  font-size: 11.5px;
  line-height: 1.35;
}

:global(html.platform-bigpicture .setup .card.connect) {
  background: transparent;
  border: none;
  border-radius: 0;
  padding: 0;
}
:global(html.platform-bigpicture .setup .discover),
:global(html.platform-bigpicture .setup .saved-panel) {
  padding: 0;
  border: none;
  border-radius: 0;
  background: transparent;
}
:global(html.platform-bigpicture .setup .connect-side) {
  padding-left: 26px;
  gap: 14px;
}
:global(html.platform-bigpicture .setup .discover-row),
:global(html.platform-bigpicture .setup .saved-row) {
  border-radius: 8px;
}
:global(html.platform-bigpicture .setup .btn) {
  min-height: 42px;
}
:global(html.platform-bigpicture .setup .btn.small) {
  height: 32px;
  min-height: 32px;
}
:global(html.platform-bigpicture .setup .form .input) {
  min-height: 44px;
  font-size: 15px;
}
:global(html.platform-bigpicture .setup .field > span) {
  font-size: 13px;
}
:global(html.platform-bigpicture .setup .setup-head p) {
  font-size: 13.5px;
}
:global(html.platform-bigpicture .setup .card h2) {
  font-size: 17px;
}
:global(html.platform-bigpicture .setup .discover-title),
:global(html.platform-bigpicture .setup .side-heading) {
  font-size: 14px;
}
:global(html.platform-bigpicture .setup .discover-status),
:global(html.platform-bigpicture .setup .discover-url),
:global(html.platform-bigpicture .setup .saved-meta) {
  font-size: 13px;
}

@media (max-width: 760px) {
  .connect-cols {
    flex-direction: column;
    gap: 14px;
  }
  .connect-side {
    padding-left: 0;
    padding-top: 14px;
    border-left: none;
    border-top: 1px solid var(--border);
  }
}
@media (max-width: 460px) {
  .field-row {
    flex-direction: column;
    gap: 10px;
  }
}
</style>
