<script setup lang="ts">
import { computed, nextTick, onMounted, onUnmounted, ref, watch } from 'vue';
import Icon from '@/components/Icon.vue';
import { imageUrl } from '@/lib/format';
import type { SessionView } from '@/lib/types';
import { useHandoffStore } from '@/stores/handoff';
import { usePlayerStore } from '@/stores/player';

const handoff = useHandoffStore();
const player = usePlayerStore();

const CX = 200;
const CY = 200;
const OUTER_R = 188;
const INNER_R = 104;

const picked = ref<string | null>(null);
const hovered = ref<string | null>(null);
const viewport = ref({ w: window.innerWidth, h: window.innerHeight });
let pointer = { x: 0, y: 0 };
let holdActive = false;
let pickTimer: number | null = null;
let returnFocus: HTMLElement | null = null;

function isTvUi(): boolean {
  return document.documentElement.classList.contains('platform-bigpicture');
}

function focusTvWheel(delta: number): void {
  const segs = Array.from(document.querySelectorAll<HTMLElement>('.wheel-seg'));
  if (!segs.length) {
    document.querySelector<HTMLElement>('.wheel-refresh')?.focus({ preventScroll: true });
    return;
  }
  const active = document.activeElement;
  let index = segs.indexOf(active as HTMLElement);
  if (index === -1) index = delta < 0 ? segs.length - 1 : 0;
  else index = (index + delta + segs.length) % segs.length;
  const seg = segs[index];
  seg.focus({ preventScroll: true });
  hovered.value = handoff.sessions[index]?.id ?? null;
}

watch(
  () => handoff.wheelOpen,
  (open) => {
    if (open) {
      if (isTvUi()) {
        returnFocus = document.activeElement instanceof HTMLElement ? document.activeElement : null;
        void nextTick(() => focusTvWheel(0));
      }
      return;
    }
    picked.value = null;
    hovered.value = null;
    if (pickTimer != null) {
      window.clearTimeout(pickTimer);
      pickTimer = null;
    }
    if (isTvUi()) {
      const target = returnFocus;
      returnFocus = null;
      void nextTick(() => {
        if (target && target.isConnected) target.focus({ preventScroll: true });
        else document.querySelector<HTMLElement>('.vp')?.focus({ preventScroll: true });
      });
    }
  },
);

function polar(radius: number, angle: number): [number, number] {
  return [CX + Math.cos(angle) * radius, CY + Math.sin(angle) * radius];
}

function fmt(n: number): string {
  return n.toFixed(2);
}

/** Annular sector with softly rounded corners, in the 400x400 wheel space. */
function sectorPath(start: number, end: number, corner: number): string {
  const deltaOuter = corner / OUTER_R;
  const deltaInner = corner / INNER_R;
  const a0 = start + deltaOuter;
  const a1 = end - deltaOuter;
  const i1 = end - deltaInner;
  const i0 = start + deltaInner;
  const outerSweep = end - start - deltaOuter * 2 > Math.PI ? 1 : 0;
  const innerSweep = end - start - deltaInner * 2 > Math.PI ? 1 : 0;

  const [oStartX, oStartY] = polar(OUTER_R, a0).map(fmt);
  const [oArcEndX, oArcEndY] = polar(OUTER_R, a1).map(fmt);
  const [oCtrlX, oCtrlY] = polar(OUTER_R, end).map(fmt);
  const [oInX, oInY] = polar(OUTER_R - corner, end).map(fmt);
  const [iInX, iInY] = polar(INNER_R + corner, end).map(fmt);
  const [iCtrlX, iCtrlY] = polar(INNER_R, end).map(fmt);
  const [iStartX, iStartY] = polar(INNER_R, i1).map(fmt);
  const [iEndX, iEndY] = polar(INNER_R, i0).map(fmt);
  const [iCtrl2X, iCtrl2Y] = polar(INNER_R, start).map(fmt);
  const [iOutX, iOutY] = polar(INNER_R + corner, start).map(fmt);
  const [oIn2X, oIn2Y] = polar(OUTER_R - corner, start).map(fmt);
  const [oCtrl2X, oCtrl2Y] = polar(OUTER_R, start).map(fmt);

  return [
    `M ${oStartX} ${oStartY}`,
    `A ${OUTER_R} ${OUTER_R} 0 ${outerSweep} 1 ${oArcEndX} ${oArcEndY}`,
    `Q ${oCtrlX} ${oCtrlY} ${oInX} ${oInY}`,
    `L ${iInX} ${iInY}`,
    `Q ${iCtrlX} ${iCtrlY} ${iStartX} ${iStartY}`,
    `A ${INNER_R} ${INNER_R} 0 ${innerSweep} 0 ${iEndX} ${iEndY}`,
    `Q ${iCtrl2X} ${iCtrl2Y} ${iOutX} ${iOutY}`,
    `L ${oIn2X} ${oIn2Y}`,
    `Q ${oCtrl2X} ${oCtrl2Y} ${oStartX} ${oStartY}`,
    'Z',
  ].join(' ');
}

function splitDevice(session: SessionView): { primary: string; secondary: string } {
  const parts = session.deviceName
    .split('·')
    .map((part) => part.trim())
    .filter(Boolean);
  const state = !session.nowPlaying ? 'свободен' : session.isPaused ? 'пауза' : 'играет';
  if (parts.length >= 2) {
    const primary = parts[parts.length - 1];
    const platform = parts.length >= 3 ? parts.slice(1, -1).join(' · ') : parts[0];
    return { primary, secondary: `${platform} · ${state}` };
  }
  return { primary: session.deviceName, secondary: state };
}

const radius = computed(() => {
  const min = Math.min(viewport.value.w, viewport.value.h);
  return Math.min(132, Math.max(92, min / 2 - 96));
});

const wheelItems = computed(() => {
  const list = handoff.sessions.slice(0, 6);
  const n = list.length;
  if (!n) return [];
  const gap = 0.095;
  const span = (Math.PI * 2 - gap * n) / n;
  const corner = n <= 2 ? 24 : n <= 4 ? 20 : 16;
  const midRadius = (OUTER_R + INNER_R) / 2;
  const labelRadius = midRadius + 2;
  return list.map((session, index) => {
    const center = -Math.PI / 2 + (index * Math.PI * 2) / n;
    const start = center - span / 2;
    const end = center + span / 2;
    const [lx, ly] = polar(labelRadius, center);
    const { primary, secondary } = splitDevice(session);
    return {
      session,
      key: session.id,
      path: sectorPath(start, end, corner),
      labelX: Math.round(lx),
      labelY: Math.round(ly),
      primary,
      secondary,
    };
  });
});

watch(wheelItems, (items) => {
  if (!handoff.wheelOpen || !isTvUi() || !items.length) return;
  const active = document.activeElement;
  if (active instanceof HTMLElement && active.closest('.wheel')) return;
  void nextTick(() => focusTvWheel(0));
});

const artUrl = computed(() => {
  const current = player.current;
  if (!current?.imageItemId || !current.imageTag) return '';
  return imageUrl(current.imageItemId, 'Primary', { tag: current.imageTag, max: 160 });
});

const centerHint = computed(() => {
  if (handoff.sessionsLoading && !handoff.sessions.length) return 'Ищем клиентов…';
  if (handoff.sessions.length) return 'T · удерживайте и кликните';
  if (handoff.sessionsError) return 'Нет связи с Jellyfin';
  return 'Нет других клиентов';
});

function isPlaying(session: SessionView): boolean {
  return !!session.nowPlaying && !session.isPaused;
}

function editableTarget(event: KeyboardEvent): boolean {
  const target = event.target as HTMLElement | null;
  if (!target) return false;
  return (
    target.tagName === 'INPUT' ||
    target.tagName === 'TEXTAREA' ||
    target.tagName === 'SELECT' ||
    target.isContentEditable
  );
}

function onKeyDown(event: KeyboardEvent) {
  if (handoff.wheelOpen) {
    if (event.key === 'Escape') {
      event.preventDefault();
      dismiss();
      return;
    }
    if (
      event.key === 'ArrowRight' ||
      event.key === 'ArrowDown' ||
      event.key === 'ArrowLeft' ||
      event.key === 'ArrowUp'
    ) {
      event.preventDefault();
      event.stopPropagation();
      focusTvWheel(event.key === 'ArrowRight' || event.key === 'ArrowDown' ? 1 : -1);
      return;
    }
  }
  if (event.code !== 'KeyT' || event.repeat || event.metaKey || event.ctrlKey || event.altKey) {
    return;
  }
  if (editableTarget(event)) return;
  if (handoff.wheelOpen || handoff.busy || !player.current) return;
  event.preventDefault();
  holdActive = true;
  const x = pointer.x || window.innerWidth / 2;
  const y = pointer.y || window.innerHeight / 2;
  handoff.openWheel({ mode: 'hold', x, y });
}

function onKeyUp(event: KeyboardEvent) {
  if (event.code !== 'KeyT' || !holdActive) return;
  holdActive = false;
  if (handoff.wheelOpen && handoff.wheelMode === 'hold' && !picked.value) {
    handoff.closeWheel();
  }
}

function onPointerMove(event: PointerEvent) {
  pointer = { x: event.clientX, y: event.clientY };
}

function onBlur() {
  holdActive = false;
  if (handoff.wheelOpen && handoff.wheelMode === 'hold' && !picked.value) {
    handoff.closeWheel();
  }
}

function onResize() {
  viewport.value = { w: window.innerWidth, h: window.innerHeight };
}

function dismiss() {
  if (picked.value) return;
  holdActive = false;
  handoff.closeWheel();
}

function choose(session: SessionView) {
  if (picked.value) return;
  picked.value = session.id;
  void handoff.transferTo(session);
  pickTimer = window.setTimeout(() => {
    pickTimer = null;
    picked.value = null;
    if (handoff.wheelOpen) handoff.closeWheel();
  }, 280);
}

onMounted(() => {
  pointer = { x: window.innerWidth / 2, y: window.innerHeight / 2 };
  window.addEventListener('pointermove', onPointerMove, { passive: true });
  window.addEventListener('keydown', onKeyDown);
  window.addEventListener('keyup', onKeyUp);
  window.addEventListener('blur', onBlur);
  window.addEventListener('resize', onResize);
});

onUnmounted(() => {
  window.removeEventListener('pointermove', onPointerMove);
  window.removeEventListener('keydown', onKeyDown);
  window.removeEventListener('keyup', onKeyUp);
  window.removeEventListener('blur', onBlur);
  window.removeEventListener('resize', onResize);
  if (pickTimer != null) window.clearTimeout(pickTimer);
});
</script>

<template>
  <Teleport to="body">
    <Transition name="wheel">
      <div
        v-if="handoff.wheelOpen"
        class="wheel-layer"
        :style="{
          '--wx': `${handoff.wheelPos.x}px`,
          '--wy': `${handoff.wheelPos.y}px`,
        }"
        @pointerdown="dismiss"
        @contextmenu.prevent="dismiss"
      >
        <div class="wheel" :style="{ '--wheel-radius': `${radius}px` }" @pointerdown.stop>
          <div v-if="!wheelItems.length" class="wheel-empty-ring" aria-hidden="true" />

          <button
            v-for="item in wheelItems"
            :key="item.key"
            class="wheel-seg"
            :class="{ active: hovered === item.session.id || picked === item.session.id, picked: picked === item.session.id }"
            type="button"
            :style="{
              clipPath: `path('${item.path}')`,
              WebkitClipPath: `path('${item.path}')`,
            }"
            :aria-label="`Передать на ${item.session.deviceName}`"
            @click.stop="choose(item.session)"
            @pointerenter="hovered = item.session.id"
            @pointerleave="hovered = picked === item.session.id ? picked : null"
            @focus="hovered = item.session.id"
            @blur="hovered = null"
          >
            <span class="seg-label" :style="{ left: `${item.labelX}px`, top: `${item.labelY}px` }">
              <span class="seg-name">{{ item.primary }}</span>
              <span class="seg-meta">
                <i class="pdot" :class="{ on: isPlaying(item.session) }" aria-hidden="true" />
                {{ item.secondary }}
              </span>
            </span>
          </button>

          <svg class="wheel-outline" viewBox="0 0 400 400" aria-hidden="true">
            <path
              v-for="item in wheelItems"
              :key="item.key"
              :d="item.path"
              class="seg-outline"
              :class="{ active: hovered === item.session.id || picked === item.session.id, picked: picked === item.session.id }"
            />
          </svg>

          <div class="wheel-center">
            <div class="center-art" :class="{ audio: player.current?.isAudio }">
              <img v-if="artUrl" :src="artUrl" alt="" />
              <Icon v-else :name="player.current?.isAudio ? 'music' : 'film'" :size="20" />
            </div>
            <div class="center-title">{{ player.current?.title ?? 'Ничего не играет' }}</div>
            <div class="center-hint">{{ centerHint }}</div>
          </div>

          <button
            v-if="!wheelItems.length && !handoff.sessionsLoading"
            class="wheel-refresh"
            type="button"
            @click.stop="handoff.refreshSessions()"
          >
            Обновить
          </button>
        </div>
      </div>
    </Transition>
  </Teleport>
</template>

<style scoped lang="scss">
.wheel-layer {
  position: fixed;
  inset: 0;
  z-index: 600;
  /* Blur only the full-screen layer: backdrop-filter on clipped wedges leaks
     outside the clip-path in WebKit (blurred rectangle in the center hole). */
  background: rgba(4, 5, 10, 0.72);
}
.wheel {
  position: absolute;
  left: var(--wx);
  top: var(--wy);
  width: 400px;
  height: 400px;
  transform: translate(-50%, -50%);
}
.wheel-empty-ring {
  position: absolute;
  left: 50%;
  top: 50%;
  width: 264px;
  height: 264px;
  margin: -132px 0 0 -132px;
  border-radius: 50%;
  border: 1px dashed rgba(255, 255, 255, 0.16);
  background: rgba(255, 255, 255, 0.025);
}

/* Pie segments: glass wedges clipped to rounded annular sectors */
.wheel-seg {
  position: absolute;
  inset: 0;
  z-index: 1;
  width: 400px;
  height: 400px;
  margin: 0;
  padding: 0;
  border: 0;
  background: #1b1f2c;
  cursor: pointer;
  transform-origin: 200px 200px;
  transition:
    transform 0.32s var(--ease-spring),
    background 0.22s ease;
  -webkit-tap-highlight-color: transparent;
}
.wheel-seg:hover,
.wheel-seg:focus-visible,
.wheel-seg.active {
  z-index: 3;
  background: #262c3e;
}
.wheel-seg:focus-visible {
  outline: none;
}
.wheel-seg.picked {
  background: #3a341a;
}
@keyframes seg-pick {
  0% {
    transform: scale(1.028);
  }
  45% {
    transform: scale(1.06);
  }
  100% {
    transform: scale(1.03);
  }
}
.seg-label {
  position: absolute;
  z-index: 2;
  display: flex;
  flex-direction: column;
  align-items: center;
  gap: 2px;
  width: 96px;
  transform: translate(-50%, -50%);
  pointer-events: none;
  text-align: center;
  color: #f4f4fb;
}
.seg-name {
  display: block;
  max-width: 100%;
  font-size: 14px;
  font-weight: 720;
  letter-spacing: -0.01em;
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}
.seg-meta {
  display: flex;
  align-items: center;
  justify-content: center;
  gap: 4px;
  max-width: 100%;
  font-size: 9px;
  font-weight: 550;
  color: rgba(255, 255, 255, 0.72);
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}
.wheel-seg:hover .seg-meta,
.wheel-seg.active .seg-meta {
  color: rgba(255, 255, 255, 0.92);
}
.pdot {
  width: 5px;
  height: 5px;
  border-radius: 50%;
  background: rgba(255, 255, 255, 0.45);
  flex: none;
}
.pdot.on {
  background: #86efac;
}

/* Edge highlights drawn above the glass wedges */
.wheel-outline {
  position: absolute;
  inset: 0;
  z-index: 4;
  width: 400px;
  height: 400px;
  pointer-events: none;
  overflow: visible;
}
.seg-outline {
  fill: none;
  stroke: rgba(255, 255, 255, 0.24);
  stroke-width: 1.2;
  stroke-linejoin: round;
  transition:
    stroke 0.22s ease,
    stroke-width 0.22s ease;
}
.seg-outline.active {
  stroke: rgba(255, 255, 255, 0.66);
  stroke-width: 1.6;
}
.seg-outline.picked {
  stroke: rgba(220, 255, 250, 0.9);
}

.wheel-center {
  position: absolute;
  left: 50%;
  top: 50%;
  z-index: 5;
  transform: translate(-50%, -50%);
  width: 144px;
  height: 144px;
  padding: 12px 12px 10px;
  border-radius: 50%;
  display: flex;
  flex-direction: column;
  align-items: center;
  justify-content: center;
  gap: 4px;
  text-align: center;
  background: #10131c;
  border: 1px solid rgba(255, 255, 255, 0.24);
  pointer-events: none;
  overflow: hidden;
}
.center-art {
  width: 42px;
  height: 42px;
  border-radius: 13px;
  overflow: hidden;
  flex: none;
  display: grid;
  place-items: center;
  background: var(--bg-elev-2);
  color: var(--text-dim);
  border: 1px solid var(--border-strong);
}
.center-art.audio {
  border-radius: 50%;
}
.center-art img {
  width: 100%;
  height: 100%;
  object-fit: cover;
  display: block;
}
.center-title {
  font-size: 10.5px;
  font-weight: 700;
  max-width: 112px;
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}
.center-hint {
  font-size: 8.5px;
  color: var(--text-dim);
  max-width: 108px;
  line-height: 1.25;
}
.wheel-refresh {
  position: absolute;
  left: 50%;
  top: calc(50% + var(--bp-header-h, 42px));
  transform: translateX(-50%);
  z-index: 6;
  padding: 5px 11px;
  border-radius: 999px;
  border: 1px solid rgba(255, 255, 255, 0.14);
  background: rgba(255, 255, 255, 0.06);
  color: var(--text-dim);
  font: inherit;
  font-size: 10px;
  font-weight: 600;
  cursor: pointer;
  transition: background 0.2s ease;
}
.wheel-refresh:hover {
  background: rgba(255, 255, 255, 0.12);
  color: var(--text);
}

.wheel-enter-active,
.wheel-leave-active {
  transition: opacity 0.24s ease;
}
.wheel-enter-active .wheel,
.wheel-leave-active .wheel {
  transition:
    transform 0.38s var(--ease-spring),
    opacity 0.24s ease;
}
.wheel-enter-from,
.wheel-leave-to {
  opacity: 0;
}
.wheel-enter-from .wheel,
.wheel-leave-to .wheel {
  transform: translate(-50%, -50%) scale(0.86);
  opacity: 0;
}
</style>
