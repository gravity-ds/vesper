<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, onMounted, ref, watch } from 'vue';
import { RouterLink } from 'vue-router';
import Icon from '@/components/Icon.vue';
import { bp, toggleQuickAccess } from '@/lib/bigpicture';
import { formatTicks, imageUrl, TICKS_PER_SECOND } from '@/lib/format';
import { SLEEP_TIMER_PRESETS } from '@/lib/sleepTimer';
import { restoreQuickAccessFocus } from '@/lib/tvNav';
import { usePlayerStore } from '@/stores/player';
import { useSleepTimerStore } from '@/stores/sleepTimer';

const player = usePlayerStore();
const sleep = useSleepTimerStore();

const panelRef = ref<HTMLElement | null>(null);
const sleepMenuOpen = ref(false);
const sleepBtnRef = ref<HTMLElement | null>(null);
const sleepPopRef = ref<HTMLElement | null>(null);

const artUrl = computed(() => {
  const item = player.current;
  if (!item?.imageItemId || !item.imageTag) return '';
  return imageUrl(item.imageItemId, 'Primary', { tag: item.imageTag, max: 200 });
});

const durationTicks = computed(
  () => player.status.durationTicks || player.current?.durationTicks || 0,
);
const positionTicks = computed(() => player.status.positionTicks);
const progressPct = computed(() => {
  const total = durationTicks.value;
  if (total <= 0) return 0;
  return Math.min(100, Math.max(0, (positionTicks.value / total) * 100));
});
const buffering = computed(() => !!player.current && player.busy);

function seekRelative(seconds: number): void {
  const next = Math.max(0, positionTicks.value + seconds * TICKS_PER_SECOND);
  void player.seek(next);
}

function onVolumeCommit(event: Event): void {
  const value = Number((event.target as HTMLInputElement).value);
  if (Number.isFinite(value)) void player.setVolume(value);
}

function close(): void {
  sleepMenuOpen.value = false;
  toggleQuickAccess(false);
}

function focusSpatial(el: HTMLElement | null): void {
  if (!el) return;
  document.querySelectorAll<HTMLElement>('[data-spatial-focus]').forEach((node) => {
    if (node !== el) node.removeAttribute('data-spatial-focus');
  });
  try {
    el.focus({ preventScroll: true });
  } catch {
    el.focus();
  }
  el.setAttribute('data-spatial-focus', '');
}

function openSleepMenu(): void {
  sleepMenuOpen.value = true;
  void nextTick(() => {
    const target =
      sleepPopRef.value?.querySelector<HTMLElement>('.qa-sleep-option.active') ??
      sleepPopRef.value?.querySelector<HTMLElement>('.qa-sleep-option') ??
      sleepPopRef.value?.querySelector<HTMLElement>('.qa-sleep-cancel');
    focusSpatial(target ?? null);
  });
}

function closeSleepMenu(restoreFocus = true): void {
  if (!sleepMenuOpen.value) return;
  sleepMenuOpen.value = false;
  if (restoreFocus) void nextTick(() => focusSpatial(sleepBtnRef.value));
}

function toggleSleepMenu(): void {
  if (sleepMenuOpen.value) closeSleepMenu(true);
  else openSleepMenu();
}

function pickSleep(minutes: number): void {
  sleep.start(minutes);
  closeSleepMenu(true);
}

function cancelSleep(): void {
  sleep.cancel();
  closeSleepMenu(true);
}

function focusFirst(): void {
  const panel = panelRef.value;
  if (!panel) return;
  const target =
    panel.querySelector<HTMLElement>('[data-autofocus]') ??
    panel.querySelector<HTMLElement>('button:not([disabled]), a[href]');
  if (!target) return;
  document.querySelectorAll<HTMLElement>('[data-spatial-focus]').forEach((el) => {
    if (el !== target) el.removeAttribute('data-spatial-focus');
  });
  try {
    target.focus({ preventScroll: true });
  } catch {
    target.focus();
  }
  target.setAttribute('data-spatial-focus', '');
  try {
    target.scrollIntoView({ block: 'nearest' });
  } catch {
    /* ignore */
  }
}

watch(
  () => bp.quickAccessOpen,
  async (open) => {
    if (open) {
      await nextTick();
      focusFirst();
    } else {
      sleepMenuOpen.value = false;
      if (!bp.oskOpen) {
        await nextTick();
        window.setTimeout(restoreQuickAccessFocus, 30);
      }
    }
  },
);

function onKeydown(event: KeyboardEvent): void {
  if (event.key !== 'Escape' || event.defaultPrevented) return;
  if (!bp.quickAccessOpen || bp.oskOpen) return;
  if (sleepMenuOpen.value) {
    // Escape closes the nested sleep-timer list first, then the panel.
    event.preventDefault();
    event.stopImmediatePropagation();
    closeSleepMenu(true);
    return;
  }
  event.preventDefault();
  close();
}

onMounted(() => {
  // Capture phase: Escape must close Quick Access before view-level Back
  // handlers (SearchView, ItemView, global fallback) can react.
  window.addEventListener('keydown', onKeydown, true);
});

onBeforeUnmount(() => {
  window.removeEventListener('keydown', onKeydown, true);
});
</script>

<template>
  <Transition name="qa">
    <div
      v-if="bp.quickAccessOpen"
      class="quick-access"
      role="dialog"
      aria-modal="true"
      aria-label="Быстрое меню"
      @click.self="close"
    >
      <aside ref="panelRef" class="qa-panel">
        <header class="qa-head">
          <h2>Быстрое меню</h2>
          <button class="qa-close" type="button" aria-label="Закрыть меню" title="Закрыть (Esc)" @click="close">
            <Icon name="close" :size="18" />
          </button>
        </header>

        <div class="qa-scroll">
          <section class="qa-section">
            <div class="qa-label">Сейчас играет</div>
            <template v-if="player.current">
              <div class="qa-now">
                <div class="qa-art" :class="{ audio: player.current.isAudio }">
                  <img v-if="artUrl" :src="artUrl" alt="" decoding="async" />
                  <Icon v-else :name="player.current.isAudio ? 'music' : 'film'" :size="24" />
                </div>
                <div class="qa-now-copy">
                  <b :title="player.current.title">{{ player.current.title }}</b>
                  <span :title="player.current.subtitle ?? ''">
                    {{ player.current.subtitle || (player.current.isAudio ? 'Музыка' : 'Видео') }}
                    <template v-if="buffering"> · буферизация…</template>
                  </span>
                  <div class="qa-progress" :class="{ buffering }" aria-hidden="true">
                    <i :style="{ width: `${progressPct}%` }" />
                  </div>
                  <div class="qa-times">
                    <span>{{ formatTicks(positionTicks) }}</span>
                    <span>{{ formatTicks(durationTicks) }}</span>
                  </div>
                </div>
              </div>
              <div class="qa-controls">
                <button
                  class="qa-ctl"
                  type="button"
                  aria-label="Предыдущий"
                  title="Предыдущий"
                  :disabled="!player.queue.length"
                  @click="player.previous()"
                >
                  <Icon name="prev" :size="20" />
                </button>
                <button
                  class="qa-ctl qa-ctl-main"
                  :class="{ 'is-buffering': buffering }"
                  type="button"
                  data-autofocus
                  :aria-label="buffering ? 'Буферизация' : player.isPlaying ? 'Пауза' : 'Воспроизвести'"
                  :title="buffering ? 'Буферизация…' : player.isPlaying ? 'Пауза' : 'Воспроизвести'"
                  :aria-busy="buffering"
                  @click="player.toggle()"
                >
                  <span v-if="buffering" class="bp-spinner" aria-hidden="true" />
                  <Icon v-else :name="player.isPlaying ? 'pause' : 'play'" :size="24" />
                </button>
                <button
                  class="qa-ctl"
                  type="button"
                  aria-label="Следующий"
                  title="Следующий"
                  :disabled="!player.queue.length"
                  @click="player.next()"
                >
                  <Icon name="next" :size="20" />
                </button>
                <button class="qa-chip" type="button" @click="seekRelative(-10)">−10 с</button>
                <button class="qa-chip" type="button" @click="seekRelative(10)">+10 с</button>
                <button
                  ref="sleepBtnRef"
                  class="qa-ctl qa-ctl-sleep"
                  :class="{ active: sleep.active || sleepMenuOpen }"
                  type="button"
                  :title="sleep.active ? `Таймер сна: пауза через ${sleep.label}` : 'Таймер сна'"
                  aria-label="Таймер сна"
                  aria-haspopup="dialog"
                  :aria-expanded="sleepMenuOpen"
                  @click.stop="toggleSleepMenu"
                >
                  <Icon name="clock" :size="18" />
                  <span v-if="sleep.active" class="qa-ctl-label">{{ sleep.label }}</span>
                </button>
                <button
                  class="qa-ctl qa-ctl-mute"
                  type="button"
                  :aria-label="player.status.muted ? 'Включить звук' : 'Выключить звук'"
                  :title="player.status.muted ? 'Включить звук' : 'Выключить звук'"
                  @click="player.setMuted(!player.status.muted)"
                >
                  <Icon :name="player.status.muted ? 'mute' : 'volume'" :size="18" />
                </button>
              </div>
              <div class="qa-volume-row">
                <input
                  class="qa-volume range"
                  type="range"
                  min="0"
                  max="100"
                  step="5"
                  :value="Math.round(player.status.volume)"
                  aria-label="Громкость"
                  :style="{ '--p': `${Math.round(player.status.volume)}%` }"
                  @change="onVolumeCommit"
                />
                <span class="qa-volume-val">{{ Math.round(player.status.volume) }}%</span>
              </div>
              <div
                v-if="sleepMenuOpen"
                ref="sleepPopRef"
                class="qa-sleep-pop bp-popover"
                role="dialog"
                aria-label="Таймер сна"
                @click.stop
              >
                <div class="qa-sleep-head">
                  <span>Таймер сна</span>
                  <span v-if="sleep.active" class="qa-sleep-remaining">{{ sleep.label }}</span>
                </div>
                <div class="qa-sleep-grid">
                  <button
                    v-for="preset in SLEEP_TIMER_PRESETS"
                    :key="preset.minutes"
                    class="qa-sleep-option"
                    :class="{ active: sleep.active && sleep.presetMinutes === preset.minutes }"
                    type="button"
                    :aria-pressed="sleep.active && sleep.presetMinutes === preset.minutes"
                    @click.stop="pickSleep(preset.minutes)"
                  >
                    <span>{{ preset.label }}</span>
                    <Icon
                      v-if="sleep.active && sleep.presetMinutes === preset.minutes"
                      name="check"
                      :size="13"
                    />
                  </button>
                </div>
                <button
                  v-if="sleep.active"
                  class="qa-sleep-cancel"
                  type="button"
                  @click.stop="cancelSleep"
                >
                  Отменить таймер
                </button>
              </div>
            </template>
            <p v-else class="qa-empty">Ничего не воспроизводится</p>
          </section>

          <section class="qa-section">
            <div class="qa-label">Разделы</div>
            <RouterLink to="/remote" class="qa-row" @click="close">
              <span class="bp-toggle-icon"><Icon name="remote" :size="19" /></span>
              <span class="qa-row-copy"><b>Пульт</b></span>
            </RouterLink>
            <RouterLink to="/trackers" class="qa-row" @click="close">
              <span class="bp-toggle-icon"><Icon name="magnet" :size="19" /></span>
              <span class="qa-row-copy"><b>Трекеры</b></span>
            </RouterLink>
            <RouterLink to="/downloads" class="qa-row" @click="close">
              <span class="bp-toggle-icon"><Icon name="download" :size="19" /></span>
              <span class="qa-row-copy"><b>Загрузки</b></span>
            </RouterLink>
            <RouterLink to="/settings" class="qa-row" @click="close">
              <span class="bp-toggle-icon"><Icon name="settings" :size="19" /></span>
              <span class="qa-row-copy"><b>Настройки</b></span>
            </RouterLink>
          </section>
        </div>

        <footer class="qa-foot">
          <span><kbd>A</kbd><kbd>Enter</kbd> выбрать</span>
          <span><kbd>B</kbd><kbd>Esc</kbd> закрыть</span>
        </footer>
      </aside>
    </div>
  </Transition>
</template>
