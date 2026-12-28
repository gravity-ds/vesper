<script setup lang="ts">
import { computed } from 'vue';

interface IconPath {
  d: string;
  fill?: boolean;
}

const icons: Record<string, IconPath[]> = {
  home: [{ d: 'M3 10.5 12 3l9 7.5V21h-6v-6H9v6H3z' }],
  search: [{ d: 'M18 11a7 7 0 1 1-14 0 7 7 0 0 1 14 0' }, { d: 'M16.5 16.5 21 21' }],
  library: [
    { d: 'M4 4h16v16H4z' },
    { d: 'M4 9h16' },
    { d: 'M4 15h16' },
    { d: 'M9 4v16' },
    { d: 'M15 4v16' },
  ],
  grid: [
    { d: 'M4 4h7v7H4z' },
    { d: 'M13 4h7v7h-7z' },
    { d: 'M4 13h7v7H4z' },
    { d: 'M13 13h7v7h-7z' },
  ],
  carousel: [{ d: 'M7 5h10v14H7z' }, { d: 'M3 8v8' }, { d: 'M21 8v8' }],
  download: [{ d: 'M12 3v12' }, { d: 'M7 10l5 5 5-5' }, { d: 'M4 21h16' }],
  remote: [
    { d: 'M3 6h18v12H3z' },
    { d: 'M8 21h8' },
    { d: 'M12 18v3' },
    { d: 'M7 12h2' },
    { d: 'M11 12h2' },
    { d: 'M15 12h2' },
  ],
  settings: [
    { d: 'M12 9a3 3 0 1 0 0 6 3 3 0 0 0 0-6' },
    {
      d: 'M19.4 15a1.7 1.7 0 0 0 .34 1.87l.06.06a2 2 0 1 1-2.83 2.83l-.06-.06a1.7 1.7 0 0 0-1.87-.34 1.7 1.7 0 0 0-1 1.55V21a2 2 0 1 1-4 0v-.09A1.7 1.7 0 0 0 9 19.4a1.7 1.7 0 0 0-1.87.34l-.06.06a2 2 0 1 1-2.83-2.83l.06-.06a1.7 1.7 0 0 0 .34-1.87 1.7 1.7 0 0 0-1.55-1H3a2 2 0 1 1 0-4h.09A1.7 1.7 0 0 0 4.6 9a1.7 1.7 0 0 0-.34-1.87l-.06-.06a2 2 0 1 1 2.83-2.83l.06.06a1.7 1.7 0 0 0 1.87.34H9a1.7 1.7 0 0 0 1-1.55V3a2 2 0 1 1 4 0v.09a1.7 1.7 0 0 0 1 1.55 1.7 1.7 0 0 0 1.87-.34l.06-.06a2 2 0 1 1 2.83 2.83l-.06.06a1.7 1.7 0 0 0-.34 1.87V9a1.7 1.7 0 0 0 1.55 1H21a2 2 0 1 1 0 4h-.09a1.7 1.7 0 0 0-1.51 1z',
    },
  ],
  play: [{ d: 'M8 5v14l11-7z', fill: true }],
  clock: [{ d: 'M12 22a10 10 0 1 0 0-20 10 10 0 0 0 0 20z' }, { d: 'M12 6v6l4 2' }],
  heart: [
    {
      d: 'M19 14c1.49-1.46 3-3.21 3-5.5A5.5 5.5 0 0 0 16.5 3c-1.76 0-3 .5-4.5 2-1.5-1.5-2.74-2-4.5-2A5.5 5.5 0 0 0 2 8.5c0 2.3 1.5 4.05 3 5.5l7 7Z',
    },
  ],
  'heart-fill': [
    {
      d: 'M19 14c1.49-1.46 3-3.21 3-5.5A5.5 5.5 0 0 0 16.5 3c-1.76 0-3 .5-4.5 2-1.5-1.5-2.74-2-4.5-2A5.5 5.5 0 0 0 2 8.5c0 2.3 1.5 4.05 3 5.5l7 7Z',
      fill: true,
    },
  ],
  shuffle: [
    { d: 'M16 3h5v5' },
    { d: 'M4 20 21 3' },
    { d: 'M21 16v5h-5' },
    { d: 'M15 15l6 6' },
    { d: 'M4 4l5 5' },
  ],
  pause: [
    { d: 'M7 5h4v14H7z', fill: true },
    { d: 'M13 5h4v14h-4z', fill: true },
  ],
  stop: [{ d: 'M6 6h12v12H6z', fill: true }],
  next: [
    { d: 'M5 5l9 7-9 7z', fill: true },
    { d: 'M16 5h3v14h-3z', fill: true },
  ],
  prev: [
    { d: 'M19 5l-9 7 9 7z', fill: true },
    { d: 'M5 5h3v14H5z', fill: true },
  ],
  volume: [
    { d: 'M4 9h4l5-4v14l-5-4H4z' },
    { d: 'M16 9a4 4 0 0 1 0 6' },
    { d: 'M18.5 6.5a8 8 0 0 1 0 11' },
  ],
  mute: [{ d: 'M4 9h4l5-4v14l-5-4H4z' }, { d: 'M16 9l5 6' }, { d: 'M21 9l-5 6' }],
  queue: [{ d: 'M4 6h12' }, { d: 'M4 12h12' }, { d: 'M4 18h8' }, { d: 'M17 14v6l5-3z', fill: true }],
  cast: [
    { d: 'M2 8V6a2 2 0 0 1 2-2h16a2 2 0 0 1 2 2v12a2 2 0 0 1-2 2h-6' },
    { d: 'M2 12a10 10 0 0 1 10 10' },
    { d: 'M2 16a6 6 0 0 1 6 6' },
    { d: 'M2 20h.01' },
  ],
  repeat: [
    { d: 'M17 2l4 4-4 4' },
    { d: 'M3 11V9a4 4 0 0 1 4-4h14' },
    { d: 'M7 22l-4-4 4-4' },
    { d: 'M21 13v2a4 4 0 0 1-4 4H3' },
  ],
  fullscreen: [
    { d: 'M8 3H5a2 2 0 0 0-2 2v3' },
    { d: 'M16 3h3a2 2 0 0 1 2 2v3' },
    { d: 'M8 21H5a2 2 0 0 1-2-2v-3' },
    { d: 'M16 21h3a2 2 0 0 0 2-2v-3' },
  ],
  'fullscreen-exit': [
    { d: 'M8 3v3a2 2 0 0 1-2 2H3' },
    { d: 'M16 3v3a2 2 0 0 0 2 2h3' },
    { d: 'M8 21v-3a2 2 0 0 0-2-2H3' },
    { d: 'M16 21v-3a2 2 0 0 1 2-2h3' },
  ],
  plus: [{ d: 'M12 5v14' }, { d: 'M5 12h14' }],
  trash: [
    { d: 'M3 6h18' },
    { d: 'M8 6V4h8v2' },
    { d: 'M19 6l-1 14H6L5 6' },
    { d: 'M10 11v6' },
    { d: 'M14 11v6' },
  ],
  refresh: [{ d: 'M21 12a9 9 0 1 1-3-6.7L21 8' }, { d: 'M21 3v5h-5' }],
  close: [{ d: 'M6 6l12 12' }, { d: 'M18 6 6 18' }],
  music: [
    { d: 'M9 18V5l12-2v13' },
    { d: 'M6 21a3 3 0 1 0 0-6 3 3 0 0 0 0 6' },
    { d: 'M18 19a3 3 0 1 0 0-6 3 3 0 0 0 0 6' },
  ],
  mic: [
    { d: 'M12 3a3 3 0 0 0-3 3v6a3 3 0 0 0 6 0V6a3 3 0 0 0-3-3z' },
    { d: 'M5 11a7 7 0 0 0 14 0' },
    { d: 'M12 18v3' },
    { d: 'M8 21h8' },
  ],
  skip: [{ d: 'M5 5l9 7-9 7z', fill: true }, { d: 'M17 5h2v14h-2z', fill: true }],
  subtitles: [
    { d: 'M4 5h16a1 1 0 0 1 1 1v12a1 1 0 0 1-1 1H4a1 1 0 0 1-1-1V6a1 1 0 0 1 1-1z' },
    { d: 'M6 11h5' },
    { d: 'M13 11h5' },
    { d: 'M6 15h3' },
    { d: 'M11 15h7' },
  ],
  left: [{ d: 'M15 18l-6-6 6-6' }],
  right: [{ d: 'M9 18l6-6-6-6' }],
  'chevron-down': [{ d: 'M6 9l6 6 6-6' }],
  link: [
    { d: 'M10 13a5 5 0 0 0 7 0l3-3a5 5 0 0 0-7-7l-1 1' },
    { d: 'M14 11a5 5 0 0 0-7 0l-3 3a5 5 0 0 0 7 7l1-1' },
  ],
  sync: [
    { d: 'M3 12a9 9 0 0 1 9-9 9.75 9.75 0 0 1 6.74 2.74L21 8' },
    { d: 'M21 3v5h-5' },
    { d: 'M21 12a9 9 0 0 1-9 9 9.75 9.75 0 0 1-6.74-2.74L3 16' },
    { d: 'M8 21H3v-5' },
  ],
  check: [{ d: 'M5 12l5 5 9-10' }],
  tv: [{ d: 'M3 5h18v12H3z' }, { d: 'M8 21h8' }, { d: 'M12 17v4' }],
  star: [
    {
      d: 'M12 3l2.9 5.9 6.5.9-4.7 4.6 1.1 6.5L12 17.8 6.2 20.9l1.1-6.5L2.6 9.8l6.5-.9z',
    },
  ],
  info: [{ d: 'M12 22a10 10 0 1 0 0-20 10 10 0 0 0 0 20z' }, { d: 'M12 16v-5' }, { d: 'M12 8h.01' }],
  alert: [
    { d: 'M12 3l9 16H3z' },
    { d: 'M12 9v4' },
    { d: 'M12 17h.01' },
  ],
  film: [{ d: 'M4 4h16v16H4z' }, { d: 'M4 9h16' }, { d: 'M4 15h16' }, { d: 'M8 4v16' }, { d: 'M16 4v16' }],
  magnet: [
    { d: 'M6 15a6 6 0 0 0 12 0V4h-4v11a2 2 0 0 1-4 0V4H6z' },
    { d: 'M6 8h4' },
    { d: 'M14 8h4' },
  ],
  power: [{ d: 'M12 2v10' }, { d: 'M18.4 6.6a9 9 0 1 1-12.8 0' }],
};

const props = withDefaults(defineProps<{ name: string; size?: number; strokeWidth?: number }>(), {
  size: 20,
  strokeWidth: 1.8,
});

const icon = computed(() => icons[props.name] ?? icons.info);
</script>

<template>
  <svg
    :width="size"
    :height="size"
    viewBox="0 0 24 24"
    :stroke-width="strokeWidth"
    stroke-linecap="round"
    stroke-linejoin="round"
    aria-hidden="true"
    class="icon"
  >
    <path
      v-for="(path, index) in icon"
      :key="index"
      :d="path.d"
      :fill="path.fill ? 'currentColor' : 'none'"
      :stroke="path.fill ? 'none' : 'currentColor'"
    />
  </svg>
</template>

<style scoped>
.icon {
  flex: none;
  display: block;
}
</style>
