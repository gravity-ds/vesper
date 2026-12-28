import { fileURLToPath, URL } from 'node:url';
import { defineConfig } from 'vite';
import vue from '@vitejs/plugin-vue';
import { legacyCssPlugin } from './scripts/legacyCss.ts';

export default defineConfig({
  plugins: [vue()],
  resolve: {
    alias: {
      '@': fileURLToPath(new URL('./src', import.meta.url)),
    },
  },
  css: {
    postcss: {
      plugins: [legacyCssPlugin()],
    },
  },
  clearScreen: false,
  server: {
    // The Tauri dev wrapper (scripts/tauri-cli.mjs) passes a known free port
    // via VITE_PORT and matches build.devUrl to it. Without it (plain
    // `pnpm dev`) Vite auto-increments from 5173 when the port is taken.
    port: Number(process.env.VITE_PORT) || 5173,
    strictPort: Boolean(process.env.VITE_PORT),
  },
  build: {
    // Android TV 9 devices often ship an old system WebView (Chromium 66 on
    // API 28 emulator); keep the production bundle compatible with it.
    target: ['chrome66'],
    cssTarget: ['chrome66'],
    outDir: 'dist',
  },
});
