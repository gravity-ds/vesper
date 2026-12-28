<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, onMounted, ref } from 'vue';
import Icon from '@/components/Icon.vue';
import { formatTicks, imageUrl } from '@/lib/format';
import { usePlayerStore } from '@/stores/player';

const player = usePlayerStore();
const panelRef = ref<HTMLElement | null>(null);
let returnFocus: HTMLElement | null = null;

const queueSummary = computed(() => {
  const count = player.queue.length;
  const mod10 = count % 10;
  const mod100 = count % 100;
  const word =
    mod10 === 1 && mod100 !== 11
      ? 'элемент'
      : mod10 >= 2 && mod10 <= 4 && (mod100 < 12 || mod100 > 14)
        ? 'элемента'
        : 'элементов';
  const repeat =
    player.snapshot.repeat === 'off'
      ? 'выкл'
      : player.snapshot.repeat === 'all'
        ? 'всё'
        : 'один';
  return `${count} ${word} · повтор: ${repeat}`;
});

function onKeydown(event: KeyboardEvent): void {
  if (event.key !== 'Escape' || event.defaultPrevented) return;
  const target = event.target as HTMLElement | null;
  if (target && /^(INPUT|TEXTAREA|SELECT)$/.test(target.tagName)) return;
  event.preventDefault();
  player.showQueue = false;
}

onMounted(() => {
  returnFocus = document.activeElement instanceof HTMLElement ? document.activeElement : null;
  window.addEventListener('keydown', onKeydown);
  void nextTick(() => {
    const first = panelRef.value?.querySelector<HTMLElement>('.queue-close, .row-main');
    first?.focus({ preventScroll: true });
  });
});

onBeforeUnmount(() => {
  window.removeEventListener('keydown', onKeydown);
  if (returnFocus?.isConnected) returnFocus.focus({ preventScroll: true });
  else document.querySelector<HTMLElement>('.player-bar .queue-toggle')?.focus({ preventScroll: true });
});
</script>

<template>
  <aside ref="panelRef" class="queue-panel" aria-label="Очередь воспроизведения">
    <header class="queue-header">
      <span class="queue-kicker">{{ queueSummary }}</span>
      <button
        class="queue-circle queue-close"
        type="button"
        title="Закрыть очередь"
        aria-label="Закрыть очередь"
        @click="player.showQueue = false"
      >
        <Icon name="close" :size="20" />
      </button>
    </header>

    <div v-if="!player.queue.length" class="empty-state">
      <Icon name="queue" :size="34" />
      <span>Очередь пуста</span>
    </div>

    <ol v-else class="queue-list">
      <li
        v-for="(item, index) in player.queue"
        :key="item.uid"
        class="queue-item"
        :class="{ current: index === player.snapshot.index }"
      >
        <button
          class="row-main"
          type="button"
          :title="`Играть: ${item.title}`"
          @click="player.playIndex(index)"
        >
          <span class="cover">
            <img
              v-if="item.imageItemId && item.imageTag"
              :src="imageUrl(item.imageItemId, 'Primary', { tag: item.imageTag, max: 200 })"
              alt=""
              loading="lazy"
            />
            <Icon v-else :name="item.isAudio ? 'music' : 'film'" :size="20" />
            <span
              v-if="index === player.snapshot.index && player.isPlaying"
              class="cover-playing"
              aria-hidden="true"
            >
              <Icon name="volume" :size="14" />
            </span>
          </span>
          <span class="info">
            <span class="t">{{ item.title }}</span>
            <span class="s">{{ item.subtitle ?? (item.isAudio ? 'Аудио' : 'Видео') }}</span>
          </span>
          <span class="dur">{{ formatTicks(item.durationTicks) }}</span>
        </button>
        <button
          class="queue-remove"
          type="button"
          title="Убрать из очереди"
          aria-label="Убрать из очереди"
          @click="player.removeItem(item.uid)"
        >
          <Icon name="close" :size="18" />
        </button>
      </li>
    </ol>
  </aside>
</template>

<style scoped lang="scss">
.queue-panel {
  position: fixed;
  top: 64px;
  right: 16px;
  z-index: 130;
  display: flex;
  flex-direction: column;
  width: 460px;
  max-width: calc(100vw - 32px);
  max-height: calc(100vh - var(--player-h) - 108px);
  overflow: hidden;
  border-radius: 26px;
  border: 1px solid rgba(255, 255, 255, 0.1);
  background: #10131c;
  color: #fff;
}
.queue-panel.cinema {
  top: 76px;
  right: 18px;
  width: 460px;
  max-height: calc(100vh - 96px);
  border-radius: 26px;
}
.queue-header {
  flex: none;
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 12px;
  padding: 16px 16px 10px 22px;
}
.queue-kicker {
  min-width: 0;
  font-size: 11px;
  font-weight: 650;
  letter-spacing: 0.12em;
  text-transform: uppercase;
  line-height: 1.3;
  color: rgba(255, 255, 255, 0.5);
  overflow: hidden;
  white-space: nowrap;
  text-overflow: ellipsis;
}
.queue-circle {
  flex: none;
  display: grid;
  place-items: center;
  width: 44px;
  height: 44px;
  min-height: 44px;
  padding: 0;
  border-radius: 50%;
  border: 1px solid rgba(255, 255, 255, 0.12);
  background: rgba(255, 255, 255, 0.08);
  color: rgba(255, 255, 255, 0.92);
  cursor: pointer;
  transition:
    background-color 0.16s ease,
    border-color 0.16s ease,
    color 0.16s ease;
}
.queue-circle:hover {
  background: rgba(255, 255, 255, 0.14);
  border-color: rgba(255, 255, 255, 0.2);
  color: #fff;
}
.queue-circle:active {
  transform: scale(0.95);
}
.queue-circle:focus-visible,
.row-main:focus-visible,
.queue-remove:focus-visible {
  outline: 2px solid var(--accent, #f5c518);
  outline-offset: 2px;
}
.queue-list {
  list-style: none;
  margin: 0;
  padding: 4px 12px 16px;
  display: flex;
  flex-direction: column;
  gap: 2px;
  flex: 1 1 auto;
  min-height: 0;
  overflow-y: auto;
  scrollbar-width: none;
}
.queue-list::-webkit-scrollbar {
  width: 0;
  height: 0;
}
.queue-item {
  position: relative;
  flex: none;
  display: flex;
  align-items: center;
  border-radius: 16px;
  transition: background-color 0.16s ease;
}
.queue-item:hover {
  background: rgba(255, 255, 255, 0.06);
}
.queue-item.current {
  background: rgba(255, 255, 255, 0.075);
}
.queue-item.current::before {
  content: '';
  position: absolute;
  left: 0;
  top: 16px;
  bottom: 16px;
  width: 3px;
  border-radius: 0 3px 3px 0;
  background: var(--accent, #f5c518);
}
.row-main {
  flex: 1;
  min-width: 0;
  display: flex;
  align-items: center;
  gap: 14px;
  min-height: 72px;
  padding: 10px 4px 10px 12px;
  border: none;
  border-radius: 16px;
  background: transparent;
  color: #fff;
  text-align: left;
  cursor: pointer;
}
.cover {
  position: relative;
  width: 52px;
  height: 52px;
  flex: none;
  display: grid;
  place-items: center;
  overflow: hidden;
  border-radius: 14px;
  border: 1px solid rgba(255, 255, 255, 0.1);
  background: rgba(255, 255, 255, 0.07);
  color: rgba(255, 255, 255, 0.55);
}
.cover img {
  display: block;
  width: 100%;
  height: 100%;
  object-fit: cover;
}
.cover-playing {
  position: absolute;
  right: 4px;
  bottom: 4px;
  width: 22px;
  height: 22px;
  display: grid;
  place-items: center;
  border-radius: 50%;
  background: #0b0e16;
  color: var(--accent-strong, #ffd84a);
}
.info {
  flex: 1;
  min-width: 0;
  display: flex;
  flex-direction: column;
  gap: 2px;
}
.t {
  font-size: 16px;
  font-weight: 650;
  line-height: 1.3;
  letter-spacing: -0.005em;
  color: #f5f5f8;
  overflow: hidden;
  white-space: nowrap;
  text-overflow: ellipsis;
}
.s {
  font-size: 14px;
  line-height: 1.35;
  color: rgba(255, 255, 255, 0.55);
  overflow: hidden;
  white-space: nowrap;
  text-overflow: ellipsis;
}
.queue-item.current .t {
  color: #fff;
}
.queue-item.current .s {
  color: rgba(255, 255, 255, 0.68);
}
.dur {
  flex: none;
  font-size: 13.5px;
  font-weight: 500;
  font-variant-numeric: tabular-nums;
  color: rgba(255, 255, 255, 0.5);
}
.queue-remove {
  flex: none;
  display: grid;
  place-items: center;
  width: 38px;
  height: 38px;
  min-height: 38px;
  margin-right: 6px;
  padding: 0;
  border: none;
  border-radius: 50%;
  background: transparent;
  color: rgba(255, 255, 255, 0.45);
  cursor: pointer;
  transition:
    background-color 0.16s ease,
    color 0.16s ease;
}
.queue-remove:hover {
  background: rgba(255, 92, 122, 0.16);
  color: #ff8ea2;
}
.empty-state {
  padding: 46px 20px;
  gap: 12px;
  font-size: 14px;
  color: rgba(255, 255, 255, 0.55);
}
.empty-state :deep(svg) {
  color: rgba(255, 255, 255, 0.35);
}

/* Phones */
:global(html.platform-mobile .queue-panel),
:global(html.platform-mobile .queue-panel.cinema) {
  max-height: 64vh;
}
:global(html.platform-mobile .queue-header) {
  padding: 14px 12px 8px 18px;
}
:global(html.platform-mobile .queue-list) {
  padding: 2px 8px 12px;
}
:global(html.platform-mobile .row-main) {
  min-height: 64px;
  gap: 12px;
  padding: 8px 2px 8px 10px;
}
:global(html.platform-mobile .cover) {
  width: 48px;
  height: 48px;
  border-radius: 12px;
}
:global(html.platform-mobile .t) {
  font-size: 15px;
}
:global(html.platform-mobile .s) {
  font-size: 13px;
}
:global(html.platform-mobile .dur) {
  font-size: 12.5px;
}
:global(html.platform-mobile .queue-remove) {
  width: 34px;
  height: 34px;
  min-height: 34px;
  margin-right: 2px;
}

/* Android TV */
:global(html.platform-bigpicture .queue-panel),
:global(html.platform-bigpicture .queue-panel.cinema) {
  width: 490px;
  top: var(--bp-header-h, 42px);
  right: 22px;
  max-height: calc(100vh - var(--bp-header-h, 42px) - 26px);
}
:global(html.platform-bigpicture .queue-kicker) {
  font-size: 13px;
}
:global(html.platform-bigpicture .row-main) {
  min-height: 86px;
  gap: 16px;
}
:global(html.platform-bigpicture .cover) {
  width: 62px;
  height: 62px;
  border-radius: 16px;
}
:global(html.platform-bigpicture .t) {
  font-size: 18px;
}
:global(html.platform-bigpicture .s) {
  font-size: 15px;
}
:global(html.platform-bigpicture .dur) {
  font-size: 15px;
}
:global(html.platform-bigpicture .queue-circle) {
  width: 48px;
  height: 48px;
  min-height: 48px;
}
:global(html.platform-bigpicture .queue-remove) {
  width: 44px;
  height: 44px;
  min-height: 44px;
}
</style>
