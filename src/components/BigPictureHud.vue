<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, ref } from 'vue';
import { useRoute } from 'vue-router';
import Icon from '@/components/Icon.vue';
import OnScreenKeyboard from '@/components/OnScreenKeyboard.vue';
import QuickAccess from '@/components/QuickAccess.vue';
import { bp, isBigPicture, isTextField } from '@/lib/bigpicture';
import { usePlayerStore } from '@/stores/player';

interface Hint {
  keys: string[];
  label: string;
}

const route = useRoute();
const player = usePlayerStore();
const focusKind = ref<'input' | 'range' | 'queue' | 'other'>('other');

const MODE_LABEL: Record<typeof bp.inputMode, string> = {
  gamepad: 'Геймпад',
  keyboard: 'Клавиатура',
  mouse: 'Мышь',
  touch: 'Касание',
};

const showHints = computed(
  () => isBigPicture() && !player.cinemaOpen && !bp.quickAccessOpen && !bp.oskOpen,
);

const hints = computed<Hint[]>(() => {
  const mode = bp.inputMode;
  const list: Hint[] = [];
  const onSetup = route.name === 'setup';
  const showTabs = !onSetup;
  const canFavorite = route.name === 'home' || route.name === 'item';
  const canQueue = route.name === 'item';

  if (mode === 'gamepad') {
    if (focusKind.value === 'range') list.push({ keys: ['←', '→'], label: 'Изменить' });
    list.push({ keys: ['A'], label: focusKind.value === 'input' ? 'Клавиатура' : 'Выбрать' });
    if (focusKind.value === 'queue') list.push({ keys: ['A'], label: 'Держать — в очередь' });
    list.push({ keys: ['B'], label: 'Назад' });
    if (canFavorite) list.push({ keys: ['X'], label: 'Избранное' });
    if (canQueue && focusKind.value !== 'queue') list.push({ keys: ['Y'], label: 'В очередь' });
    list.push({ keys: ['LB', 'RB'], label: 'Громкость' });
    list.push({ keys: ['Start'], label: 'Меню' });
  } else if (mode === 'keyboard') {
    if (focusKind.value === 'range') list.push({ keys: ['←', '→'], label: 'Изменить' });
    list.push({ keys: ['←', '↑', '↓', '→'], label: 'Навигация' });
    if (focusKind.value === 'input') {
      list.push({ keys: ['F2'], label: 'Клавиатура' });
    } else {
      list.push({ keys: ['Enter'], label: 'Выбрать' });
    }
    if (focusKind.value === 'queue') list.push({ keys: ['Enter'], label: 'Держать — в очередь' });
    list.push({ keys: ['Esc'], label: 'Назад' });
    if (showTabs) list.push({ keys: ['PgUp', 'PgDn'], label: 'Раздел' });
    list.push({ keys: ['F1'], label: 'Меню' });
  } else if (mode === 'mouse') {
    list.push({ keys: ['ЛКМ'], label: 'Выбрать' });
    if (focusKind.value === 'queue') list.push({ keys: ['Удерживать'], label: 'В очередь' });
    list.push({ keys: ['Колесо'], label: 'Прокрутка' });
    list.push({ keys: ['F1'], label: 'Меню' });
  } else {
    list.push({ keys: ['F1'], label: 'Меню' });
  }
  return list;
});

function refreshFocusKind(): void {
  const el = document.activeElement;
  if (el instanceof HTMLInputElement) {
    if (el.type === 'range') {
      focusKind.value = 'range';
    } else {
      focusKind.value = isTextField(el) ? 'input' : 'other';
    }
  } else if (el instanceof HTMLTextAreaElement) {
    focusKind.value = 'input';
  } else if (
    el instanceof HTMLElement &&
    el.matches('.episode-main, .track-main') &&
    el.closest('.episode, .track')?.querySelector('.episode-queue')
  ) {
    focusKind.value = 'queue';
  } else {
    focusKind.value = 'other';
  }
}

let blurTimer = 0;

function onFocusIn(): void {
  if (blurTimer) {
    window.clearTimeout(blurTimer);
    blurTimer = 0;
  }
  refreshFocusKind();
}

function onFocusOut(): void {
  if (blurTimer) window.clearTimeout(blurTimer);
  blurTimer = window.setTimeout(() => {
    blurTimer = 0;
    refreshFocusKind();
  }, 0);
}

onMounted(() => {
  window.addEventListener('focusin', onFocusIn, true);
  window.addEventListener('focusout', onFocusOut, true);
});

onBeforeUnmount(() => {
  window.removeEventListener('focusin', onFocusIn, true);
  window.removeEventListener('focusout', onFocusOut, true);
  if (blurTimer) window.clearTimeout(blurTimer);
});
</script>

<template>
  <div
    v-if="showHints"
    class="bp-hints"
    :class="`bp-hints-${bp.inputMode}`"
    role="status"
    aria-live="off"
  >
    <div class="bp-hints-mode">
      <span class="bp-hints-dot" aria-hidden="true" />
      <span>{{ MODE_LABEL[bp.inputMode] }}</span>
    </div>
    <div class="bp-hints-list">
      <span v-for="(hint, index) in hints" :key="index" class="bp-hint">
        <span class="bp-keys">
          <kbd v-for="key in hint.keys" :key="key">{{ key }}</kbd>
        </span>
        <span class="bp-hint-label">{{ hint.label }}</span>
      </span>
    </div>
  </div>
  <QuickAccess />
  <OnScreenKeyboard v-if="bp.oskOpen" />
  <Transition name="bp-volume">
    <div
      v-if="bp.volumeHud !== null"
      class="bp-volume-hud"
      role="status"
      aria-live="polite"
      :aria-label="`Громкость ${bp.volumeHud}%`"
    >
      <Icon :name="bp.volumeHud === 0 ? 'mute' : 'volume'" :size="20" />
      <span class="bp-volume-num">{{ bp.volumeHud }}%</span>
      <span class="bp-volume-track" aria-hidden="true">
        <i :style="{ width: `${bp.volumeHud}%` }" />
      </span>
    </div>
  </Transition>
</template>

<style scoped lang="scss">
.bp-volume-hud {
  position: fixed;
  top: calc(var(--bp-header-h, 84px) + 14px);
  left: 50%;
  transform: translateX(-50%);
  z-index: 118;
  display: flex;
  align-items: center;
  gap: 10px;
  padding: 8px 14px;
  border-radius: 999px;
  background: rgba(12, 15, 23, 0.94);
  border: 1px solid rgba(255, 255, 255, 0.14);
  box-shadow: 0 8px 24px rgba(0, 0, 0, 0.35);
  color: #fff;
  font-size: 13px;
  font-weight: 700;
  font-variant-numeric: tabular-nums;
  pointer-events: none;
}
.bp-volume-num {
  min-width: 36px;
  text-align: right;
}
.bp-volume-track {
  width: 92px;
  height: 4px;
  border-radius: 999px;
  background: rgba(255, 255, 255, 0.18);
  overflow: hidden;
}
.bp-volume-track i {
  display: block;
  height: 100%;
  border-radius: inherit;
  background: var(--accent, #f5c518);
}
.bp-volume-enter-active,
.bp-volume-leave-active {
  transition:
    opacity 0.18s ease,
    transform 0.18s ease;
}
.bp-volume-enter-from,
.bp-volume-leave-to {
  opacity: 0;
  transform: translate(-50%, -6px);
}
@media (prefers-reduced-motion: reduce) {
  .bp-volume-enter-active,
  .bp-volume-leave-active {
    transition: none;
  }
}
</style>
