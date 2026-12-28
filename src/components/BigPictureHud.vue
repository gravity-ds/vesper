<script setup lang="ts">
import Icon from '@/components/Icon.vue';
import OnScreenKeyboard from '@/components/OnScreenKeyboard.vue';
import QuickAccess from '@/components/QuickAccess.vue';
import { bp } from '@/lib/bigpicture';
</script>

<template>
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
  top: calc(var(--bp-header-h, 42px) + 14px);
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
