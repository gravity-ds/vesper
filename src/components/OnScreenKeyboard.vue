<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, onMounted, ref } from 'vue';
import Icon from '@/components/Icon.vue';
import {
  closeOsk,
  getOskInput,
  oskBackspace,
  oskClear,
  oskInsert,
  oskValue,
} from '@/lib/bigpicture';

interface OskKey {
  id: string;
  label: string;
  char?: string;
  kind?: 'letter' | 'space' | 'backspace' | 'clear' | 'done' | 'cancel' | 'shift' | 'lang';
}

const target = getOskInput();
const fieldMeta = `${target?.getAttribute('inputmode') ?? ''} ${target?.getAttribute('autocomplete') ?? ''} ${
  target?.getAttribute('placeholder') ?? ''
} ${target?.getAttribute('aria-label') ?? ''} ${target?.getAttribute('name') ?? ''}`.toLowerCase();
const fieldLabel = (
  target?.getAttribute('aria-label') ||
  target?.getAttribute('placeholder') ||
  (target?.getAttribute('type') === 'password' ? 'Пароль' : '') ||
  'Ввод текста'
)
  .replace(/\s+/g, ' ')
  .trim()
  .slice(0, 48);

const initial = oskValue();
const layout = ref<'ru' | 'en'>(
  /[а-яё]/i.test(initial)
    ? 'ru'
    : target?.inputMode === 'url' ||
        target?.inputMode === 'email' ||
        target?.getAttribute('type') === 'password' ||
        /url|email|login|user|server|username|сервер|логин/.test(fieldMeta)
      ? 'en'
      : 'ru',
);
const shift = ref(false);
const value = ref(initial);
const panelRef = ref<HTMLElement | null>(null);

const RU_ROWS = [
  ['й', 'ц', 'у', 'к', 'е', 'н', 'г', 'ш', 'щ', 'з', 'х', 'ъ'],
  ['ф', 'ы', 'в', 'а', 'п', 'р', 'о', 'л', 'д', 'ж', 'э'],
  ['я', 'ч', 'с', 'м', 'и', 'т', 'ь', 'б', 'ю', 'ё'],
];
const EN_ROWS = [
  ['q', 'w', 'e', 'r', 't', 'y', 'u', 'i', 'o', 'p'],
  ['a', 's', 'd', 'f', 'g', 'h', 'j', 'k', 'l'],
  ['z', 'x', 'c', 'v', 'b', 'n', 'm'],
];
const SYMBOLS = ['1', '2', '3', '4', '5', '6', '7', '8', '9', '0', '@', '.', '-', '_', '/', ':'];

const letterRows = computed<OskKey[][]>(() => {
  const source = layout.value === 'ru' ? RU_ROWS : EN_ROWS;
  return source.map((row, rowIndex) =>
    row.map((char, colIndex) => {
      const ch = shift.value ? char.toUpperCase() : char;
      return {
        id: `l-${rowIndex}-${colIndex}`,
        label: ch,
        char: ch,
        kind: 'letter' as const,
      };
    }),
  );
});

const symbolRow = computed<OskKey[]>(() =>
  SYMBOLS.map((char, index) => ({ id: `s-${index}`, label: char, char })),
);

const actions = computed<OskKey[]>(() => [
  { id: 'a-lang', label: layout.value === 'ru' ? 'РУС' : 'ENG', kind: 'lang' },
  { id: 'a-shift', label: shift.value ? 'ЗАГЛАВНЫЕ' : 'Регистр', kind: 'shift' },
  { id: 'a-space', label: 'Пробел', kind: 'space' },
  { id: 'a-backspace', label: 'Стереть', kind: 'backspace' },
  { id: 'a-clear', label: 'Очистить', kind: 'clear' },
  { id: 'a-done', label: 'Готово', kind: 'done' },
  { id: 'a-cancel', label: 'Отмена', kind: 'cancel' },
]);

function syncValue(): void {
  value.value = oskValue();
}

function pressKey(key: OskKey): void {
  if (key.kind === 'letter' && key.char) {
    oskInsert(key.char);
    if (shift.value) shift.value = false;
    syncValue();
    return;
  }
  if (key.kind) {
    switch (key.kind) {
      case 'lang':
        layout.value = layout.value === 'ru' ? 'en' : 'ru';
        shift.value = false;
        return;
      case 'shift':
        shift.value = !shift.value;
        return;
      case 'space':
        oskInsert(' ');
        break;
      case 'backspace':
        oskBackspace();
        break;
      case 'clear':
        oskClear();
        break;
      case 'done':
        closeOsk(true);
        return;
      case 'cancel':
        closeOsk(false);
        return;
      default:
        return;
    }
  } else if (key.char) {
    oskInsert(key.char);
    if (shift.value && key.kind === 'letter') shift.value = false;
  }
  syncValue();
}

const LAST_KEY_ATTR = 'vesper.osk.lastKey';

function rememberFocusedKey(event: FocusEvent): void {
  const el = event.target instanceof HTMLElement ? event.target.closest<HTMLElement>('.osk-key') : null;
  const key = el?.getAttribute('data-focus-key');
  if (key) {
    try {
      sessionStorage.setItem(LAST_KEY_ATTR, key);
    } catch {
      /* ignore */
    }
  }
}

function focusInitialKey(): void {
  const panel = panelRef.value;
  if (!panel) return;
  let saved = '';
  try {
    saved = sessionStorage.getItem(LAST_KEY_ATTR) ?? '';
  } catch {
    saved = '';
  }
  const targetEl =
    (saved ? panel.querySelector<HTMLElement>(`.osk-key[data-focus-key="${saved}"]`) : null) ??
    panel.querySelector<HTMLElement>('.osk-key[data-autofocus]') ??
    panel.querySelector<HTMLElement>('.osk-key');
  if (!targetEl) return;
  document.querySelectorAll<HTMLElement>('[data-spatial-focus]').forEach((el) => {
    if (el !== targetEl) el.removeAttribute('data-spatial-focus');
  });
  try {
    targetEl.focus({ preventScroll: true });
  } catch {
    targetEl.focus();
  }
  targetEl.setAttribute('data-spatial-focus', '');
}

function onKeydown(event: KeyboardEvent): void {
  if (event.key !== 'Escape' || event.defaultPrevented) return;
  event.preventDefault();
  closeOsk(false);
}

let panelEl: HTMLElement | null = null;

onMounted(() => {
  panelEl = panelRef.value;
  // Capture phase: Escape closes the keyboard before view-level Back handlers.
  window.addEventListener('keydown', onKeydown, true);
  panelEl?.addEventListener('focusin', rememberFocusedKey);
  getOskInput()?.addEventListener('input', syncValue);
  void nextTick(focusInitialKey);
});

onBeforeUnmount(() => {
  window.removeEventListener('keydown', onKeydown, true);
  panelEl?.removeEventListener('focusin', rememberFocusedKey);
  getOskInput()?.removeEventListener('input', syncValue);
  panelEl = null;
});
</script>

<template>
  <div class="osk" role="dialog" aria-modal="true" aria-label="Экранная клавиатура" @click.self="closeOsk(false)">
    <div ref="panelRef" class="osk-panel">
      <header class="osk-head">
        <div class="osk-head-copy">
          <span class="osk-eyebrow">Экранная клавиатура · {{ layout === 'ru' ? 'Русская раскладка' : 'English layout' }}</span>
          <h2>{{ fieldLabel }}</h2>
        </div>
        <div class="osk-value" :class="{ empty: !value }" :title="value">{{ value || 'Начните вводить текст…' }}</div>
        <button class="osk-close" type="button" aria-label="Отмена" title="Отмена (Esc)" @click="closeOsk(false)">
          <Icon name="close" :size="20" />
        </button>
      </header>

      <div class="osk-keys">
        <div v-for="(row, rowIndex) in letterRows" :key="`row-${rowIndex}`" class="osk-row">
          <button
            v-for="key in row"
            :key="key.id"
            class="osk-key"
            type="button"
            :data-focus-key="key.id"
            :data-autofocus="rowIndex === 0 && key === row[0] ? '' : undefined"
            @click="pressKey(key)"
          >
            {{ key.label }}
          </button>
        </div>

        <div class="osk-row osk-row-symbols">
          <button
            v-for="key in symbolRow"
            :key="key.id"
            class="osk-key osk-key-symbol"
            type="button"
            :data-focus-key="key.id"
            @click="pressKey(key)"
          >
            {{ key.label }}
          </button>
        </div>

        <div class="osk-row osk-row-actions">
          <button
            v-for="key in actions"
            :key="key.id"
            class="osk-key osk-action"
            :class="{
              'osk-action-primary': key.kind === 'done',
              'osk-action-cancel': key.kind === 'cancel',
              'osk-action-space': key.kind === 'space',
            }"
            type="button"
            :data-focus-key="key.id"
            @click="pressKey(key)"
          >
            {{ key.label }}
          </button>
        </div>
      </div>

      <footer class="osk-foot">
        <span><kbd>A</kbd><kbd>Enter</kbd> нажать</span>
        <span><kbd>D-pad</kbd> выбор клавиши</span>
        <span><kbd>B</kbd><kbd>Esc</kbd> отмена</span>
      </footer>
    </div>
  </div>
</template>
