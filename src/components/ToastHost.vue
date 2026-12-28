<script setup lang="ts">
import Icon from '@/components/Icon.vue';
import { useUiStore, type Toast, type ToastAction } from '@/stores/ui';

const ui = useUiStore();

function iconFor(toast: Toast): string {
  if (toast.tone === 'success') return 'check';
  if (toast.tone === 'error') return 'alert';
  return 'info';
}

function runAction(toast: Toast, action: ToastAction) {
  ui.dismiss(toast.id);
  action.onClick();
}
</script>

<template>
  <TransitionGroup tag="div" name="toast" class="toasts" aria-live="polite">
    <div
      v-for="toast in ui.toasts"
      :key="toast.id"
      class="toast"
      :class="toast.tone"
      role="status"
    >
      <span class="toast-icon" aria-hidden="true">
        <Icon :name="iconFor(toast)" :size="21" />
      </span>
      <div class="toast-body">
        <div class="toast-head">
          <span class="toast-title">{{ toast.title }}</span>
          <span class="toast-sep" aria-hidden="true">|</span>
          <span class="toast-source">{{ toast.source }}</span>
          <button
            class="toast-close"
            type="button"
            title="Закрыть"
            aria-label="Закрыть уведомление"
            tabindex="-1"
            @click.stop="ui.dismiss(toast.id)"
          >
            <Icon name="close" :size="18" />
          </button>
        </div>
        <p class="toast-message">{{ toast.message }}</p>
        <div class="toast-actions">
          <template v-if="toast.actions.length">
            <button
              v-for="(action, index) in toast.actions"
              :key="index"
              class="toast-btn"
              :class="{ primary: action.primary }"
              type="button"
              tabindex="-1"
              @click.stop="runAction(toast, action)"
            >
              {{ action.label }}
              <Icon v-if="action.primary" name="right" :size="15" />
            </button>
          </template>
          <button
            v-else
            class="toast-btn primary"
            type="button"
            tabindex="-1"
            @click.stop="ui.dismiss(toast.id)"
          >
            Понятно
          </button>
        </div>
      </div>
    </div>
  </TransitionGroup>
</template>

<style scoped lang="scss">
.toasts {
  position: fixed;
  top: 14px;
  top: calc(env(safe-area-inset-top, 0px) + 12px);
  left: 50%;
  transform: translateX(-50%);
  z-index: 1000;
  display: flex;
  flex-direction: column;
  align-items: stretch;
  gap: 10px;
  width: calc(100vw - 24px);
  max-width: 520px;
  pointer-events: none;
}
.toast {
  --tone: var(--accent);
  position: relative;
  display: flex;
  align-items: flex-start;
  gap: 14px;
  width: 100%;
  padding: 16px 16px 16px 16px;
  border-radius: 16px;
  border: 1px solid rgba(255, 255, 255, 0.1);
  background: #14161f;
  color: var(--text);
  box-shadow: none;
  pointer-events: auto;
  text-align: left;
  overflow: hidden;
}
.toast.success {
  --tone: var(--success);
}
.toast.error {
  --tone: var(--danger);
}
.toast-icon {
  width: 44px;
  height: 44px;
  flex: none;
  display: grid;
  place-items: center;
  border-radius: 50%;
  background: #1d2231;
  border: 1px solid rgba(255, 255, 255, 0.14);
  box-shadow: 0 0 0 3px rgba(255, 255, 255, 0.045);
  color: var(--tone);
}
.toast-body {
  flex: 1;
  min-width: 0;
  display: flex;
  flex-direction: column;
  gap: 8px;
}
.toast-head {
  display: flex;
  align-items: center;
  gap: 8px;
  min-height: 24px;
  min-width: 0;
}
.toast-title {
  font-size: 15px;
  font-weight: 700;
  letter-spacing: -0.01em;
  color: #fff;
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}
.toast-sep {
  flex: none;
  color: rgba(255, 255, 255, 0.24);
  font-size: 15px;
  line-height: 1;
}
.toast-source {
  font-size: 14px;
  color: var(--muted);
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}
.toast-close {
  margin-left: auto;
  width: 32px;
  height: 32px;
  flex: none;
  display: grid;
  place-items: center;
  padding: 0;
  border: none;
  border-radius: 8px;
  background: transparent;
  color: rgba(255, 255, 255, 0.58);
  cursor: pointer;
  -webkit-tap-highlight-color: transparent;
  transition:
    background-color 0.15s ease,
    color 0.15s ease;
}
.toast-close:hover {
  background: rgba(255, 255, 255, 0.08);
  color: #fff;
}
.toast-message {
  margin: 0;
  color: var(--text-dim);
  font-size: 14px;
  line-height: 1.45;
  overflow-wrap: anywhere;
  white-space: pre-line;
}
.toast-actions {
  display: flex;
  align-items: center;
  flex-wrap: wrap;
  gap: 8px;
  margin-top: 2px;
}
.toast-btn {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  gap: 6px;
  min-height: 38px;
  padding: 0 18px;
  border-radius: 12px;
  border: 1px solid rgba(255, 255, 255, 0.09);
  background: rgba(255, 255, 255, 0.055);
  color: rgba(255, 255, 255, 0.78);
  font-size: 14px;
  font-weight: 500;
  line-height: 1.1;
  cursor: pointer;
  touch-action: manipulation;
  -webkit-tap-highlight-color: transparent;
  transition:
    background-color 0.15s ease,
    border-color 0.15s ease,
    color 0.15s ease;
}
.toast-btn:hover {
  background: rgba(255, 255, 255, 0.1);
  border-color: rgba(255, 255, 255, 0.16);
  color: #fff;
}
.toast-btn.primary {
  background: #262a35;
  border-color: rgba(255, 255, 255, 0.16);
  color: #fff;
  font-weight: 700;
}
.toast-btn.primary:hover {
  background: #303545;
}
.toast-enter-active {
  animation: toast-in 0.28s var(--ease-out) both;
}
.toast-leave-active {
  transition:
    opacity 0.18s ease,
    transform 0.18s ease;
}
.toast-leave-to {
  opacity: 0;
  transform: translateY(-12px) scale(0.97);
}
.toast-move {
  transition: transform 0.24s var(--ease-out);
}
@keyframes toast-in {
  from {
    opacity: 0;
    transform: translate3d(0, -18px, 0) scale(0.96);
  }
  to {
    opacity: 1;
    transform: none;
  }
}

@media (max-width: 560px) {
  .toasts {
    gap: 8px;
  }
  .toast {
    gap: 11px;
    padding: 13px 12px 13px 13px;
    border-radius: 15px;
  }
  .toast-icon {
    width: 40px;
    height: 40px;
  }
  .toast-title {
    font-size: 14.5px;
  }
  .toast-source {
    font-size: 13px;
  }
  .toast-message {
    font-size: 13.5px;
  }
  .toast-btn {
    min-height: 36px;
    padding: 0 16px;
    font-size: 13.5px;
    border-radius: 11px;
  }
}
</style>
