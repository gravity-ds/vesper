<script setup lang="ts">
import { computed } from 'vue';
import { formatTicks } from '@/lib/format';

const props = withDefaults(
  defineProps<{
    title: string;
    stage?: string;
    progress: number;
    kicker?: string;
    device?: string | null;
    leaving?: boolean;
    done?: boolean;
    positionTicks?: number;
    durationTicks?: number;
  }>(),
  {
    stage: '',
    kicker: 'ПЕРЕДАЧА',
    device: null,
    leaving: false,
    done: false,
    positionTicks: 0,
    durationTicks: 0,
  },
);

const clamped = computed(() =>
  Math.max(0, Math.min(100, Number.isFinite(props.progress) ? props.progress : 0)),
);
const rounded = computed(() => Math.round(clamped.value));
const progressStyle = computed(() => ({ width: `${clamped.value}%` }));
const positionLabel = computed(() => formatTicks(props.positionTicks ?? 0));
const durationLabel = computed(() => formatTicks(props.durationTicks ?? 0));
</script>

<template>
  <Teleport to="body">
    <div
      class="handoff-hud"
      :class="{ 'is-leaving': leaving, 'is-done': done }"
      role="status"
      aria-live="polite"
    >
      <div class="handoff-hud-top">
        <div class="handoff-hud-lead">
          <span class="handoff-hud-kicker">{{ kicker }}</span>
          <span class="handoff-hud-title">{{ title }}</span>
        </div>
        <span v-if="device" class="handoff-hud-device" :title="device">
          <span class="handoff-hud-arrow" aria-hidden="true">→</span>{{ device }}
        </span>
      </div>
      <div
        class="handoff-hud-track"
        role="progressbar"
        aria-label="Прогресс передачи"
        aria-valuemin="0"
        aria-valuemax="100"
        :aria-valuenow="rounded"
      >
        <span class="handoff-hud-fill" :style="progressStyle">
          <span v-if="clamped > 0" class="handoff-hud-head" aria-hidden="true" />
        </span>
      </div>
      <div class="handoff-hud-bottom">
        <span class="handoff-hud-time">{{ positionLabel }}</span>
        <span class="handoff-hud-stage">
          <span class="handoff-hud-dot" aria-hidden="true" />
          <span class="handoff-hud-stage-text">{{ stage || 'Передача…' }}</span>
          <span class="handoff-hud-percent">{{ rounded }}%</span>
        </span>
        <span class="handoff-hud-time is-total">{{ durationLabel }}</span>
      </div>
    </div>
  </Teleport>
</template>

<style scoped lang="scss">
.handoff-hud {
  position: fixed;
  top: calc(env(safe-area-inset-top, 0px) + 64px);
  left: 0;
  right: 0;
  z-index: 900;
  color: #fff;
  pointer-events: none;
  user-select: none;
  text-shadow: 0 1px 2px rgba(0, 0, 0, 0.65);
  animation: handoff-hud-in 0.42s cubic-bezier(0.22, 0.61, 0.36, 1);
  transition:
    opacity 0.22s ease,
    transform 0.22s ease;
}
@keyframes handoff-hud-in {
  from {
    opacity: 0;
    transform: translateY(-8px);
  }
  to {
    opacity: 1;
    transform: none;
  }
}
:global(html.platform-desktop .handoff-hud) {
  top: 92px;
}
:global(html.platform-bigpicture .handoff-hud) {
  top: var(--bp-header-h, 42px);
}
.handoff-hud.is-leaving {
  opacity: 0;
  transform: translateY(-5px);
}
.handoff-hud-top {
  display: flex;
  align-items: baseline;
  justify-content: space-between;
  gap: 12px;
  min-width: 0;
  padding: 0 18px;
}
.handoff-hud-lead {
  display: flex;
  align-items: baseline;
  gap: 9px;
  flex: 1 1 auto;
  min-width: 0;
}
.handoff-hud-kicker {
  flex: none;
  font-size: 9.5px;
  font-weight: 750;
  letter-spacing: 0.14em;
  text-transform: uppercase;
  line-height: 1.2;
  color: var(--accent-strong, #ffd84a);
}
.handoff-hud-title {
  min-width: 0;
  font-size: 13.5px;
  font-weight: 650;
  letter-spacing: -0.01em;
  line-height: 1.25;
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}
.handoff-hud-device {
  flex: 0 1 auto;
  max-width: 42%;
  font-size: 10.5px;
  font-weight: 500;
  line-height: 1.25;
  color: rgba(255, 255, 255, 0.68);
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}
.handoff-hud-arrow {
  margin-right: 4px;
  color: var(--accent, #f5c518);
}
.handoff-hud-track {
  position: relative;
  width: 100%;
  height: 2px;
  margin-top: 7px;
  background: rgba(255, 255, 255, 0.26);
}
.handoff-hud-fill {
  position: relative;
  display: block;
  height: 100%;
  width: 0;
  background: var(--accent, #f5c518);
  transition: width 0.5s cubic-bezier(0.22, 0.61, 0.36, 1);
}
.handoff-hud-head {
  position: absolute;
  top: 50%;
  right: -3px;
  width: 6px;
  height: 6px;
  margin-top: -3px;
  border-radius: 50%;
  background: var(--accent-strong, #ffd84a);
  animation: handoff-hud-pulse 1.2s ease-in-out infinite;
}
.handoff-hud.is-done .handoff-hud-head {
  animation: none;
}
.handoff-hud-bottom {
  display: flex;
  align-items: center;
  gap: 12px;
  min-width: 0;
  margin-top: 7px;
  padding: 0 18px;
}
.handoff-hud-time {
  flex: none;
  font-size: 10.5px;
  font-weight: 600;
  font-variant-numeric: tabular-nums;
  letter-spacing: 0.02em;
  line-height: 1.2;
  color: rgba(255, 255, 255, 0.86);
}
.handoff-hud-time.is-total {
  color: rgba(255, 255, 255, 0.64);
}
.handoff-hud-stage {
  flex: 1 1 auto;
  min-width: 0;
  display: flex;
  align-items: center;
  justify-content: center;
  gap: 6px;
  font-size: 11px;
  line-height: 1.25;
  color: rgba(255, 255, 255, 0.86);
}
.handoff-hud-dot {
  flex: none;
  width: 5px;
  height: 5px;
  border-radius: 50%;
  background: var(--accent, #f5c518);
  animation: handoff-hud-pulse 1.4s ease-in-out infinite;
}
.handoff-hud.is-done .handoff-hud-dot {
  animation: none;
}
.handoff-hud-stage-text {
  min-width: 0;
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}
.handoff-hud-percent {
  flex: none;
  font-size: 10px;
  font-weight: 650;
  font-variant-numeric: tabular-nums;
  color: var(--accent-strong, #ffd84a);
}
@keyframes handoff-hud-pulse {
  0%,
  100% {
    opacity: 0.45;
  }
  50% {
    opacity: 1;
  }
}
@media (prefers-reduced-motion: reduce) {
  .handoff-hud {
    animation: none;
  }
  .handoff-hud-dot,
  .handoff-hud-head {
    animation: none;
  }
  .handoff-hud-fill {
    transition: none;
  }
}
</style>
