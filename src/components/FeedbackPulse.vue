<script setup lang="ts">
import { computed } from 'vue';
import Icon from '@/components/Icon.vue';
import { useUiStore } from '@/stores/ui';

const ui = useUiStore();
const pulse = computed(() => ui.pulse);
</script>

<template>
  <div class="bp-pulse-wrap" aria-live="polite">
    <Transition name="bp-pulse">
      <div
        v-if="pulse"
        :key="pulse.id"
        class="bp-pulse"
        :class="pulse.tone"
        role="status"
        :title="pulse.label"
        :aria-label="pulse.label || 'Готово'"
      >
        <Icon :name="pulse.icon" :size="22" />
      </div>
    </Transition>
  </div>
</template>

<style scoped lang="scss">
.bp-pulse-wrap {
  position: fixed;
  top: calc(var(--bp-header-h, 84px) + 10px);
  right: 24px;
  z-index: 120;
  pointer-events: none;
}
.bp-pulse {
  display: grid;
  place-items: center;
  width: 44px;
  height: 44px;
  border-radius: 14px;
  background: var(--accent, #f5c518);
  color: var(--accent-ink, #151105);
  border: 1px solid rgba(20, 17, 10, 0.25);
  box-sizing: border-box;
}
.bp-pulse.error {
  background: #e5484d;
  color: #fff;
  border-color: rgba(255, 255, 255, 0.25);
}
.bp-pulse.info {
  background: #141926;
  color: var(--accent, #f5c518);
  border-color: rgba(255, 255, 255, 0.16);
}
.bp-pulse-enter-active {
  animation: bp-pulse-in 0.22s var(--ease-spring, ease-out) both;
}
.bp-pulse-leave-active {
  transition:
    opacity 0.22s ease,
    transform 0.22s ease;
}
.bp-pulse-leave-to {
  opacity: 0;
  transform: translateY(-6px) scale(0.9);
}
@keyframes bp-pulse-in {
  from {
    opacity: 0;
    transform: translateY(-8px) scale(0.82);
  }
  to {
    opacity: 1;
    transform: none;
  }
}
@media (prefers-reduced-motion: reduce) {
  .bp-pulse-enter-active {
    animation: none;
  }
}
</style>
