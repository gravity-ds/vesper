#!/usr/bin/env node
// Thin wrapper around the Tauri CLI. `dev` always picks free Vite and MCP
// ports first and overrides `build.devUrl`, so the Vesper dev stack does not
// collide with other projects' dev servers. Other subcommands pass through.
import { spawn } from 'node:child_process';
import { existsSync } from 'node:fs';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { findFreePort } from './free-port.mjs';

const root = resolve(dirname(fileURLToPath(import.meta.url)), '..');
const cli = join(root, 'node_modules', '@tauri-apps', 'cli', 'tauri.js');
const args = process.argv.slice(2);

function runTauri(cliArgs, env = process.env) {
  if (!existsSync(cli)) {
    console.error('[vesper] Tauri CLI not found. Run `pnpm install` first.');
    process.exit(1);
  }
  const child = spawn(process.execPath, [cli, ...cliArgs], {
    cwd: root,
    env,
    stdio: 'inherit',
  });
  child.on('error', (err) => {
    console.error(`[vesper] failed to start Tauri CLI: ${err.message}`);
    process.exit(1);
  });
  child.on('exit', (code, signal) => {
    if (signal) process.kill(process.pid, signal);
    else process.exit(code ?? 0);
  });
}

if (args[0] !== 'dev') {
  runTauri(args);
} else {
  const devArgs = args.slice(1);
  const env = { ...process.env };
  const viteStart = Number(env.VITE_PORT || env.VESPER_DEV_PORT || 5173);
  const mcpStart = Number(env.VESPER_MCP_PORT || 9323);
  const [vitePort, mcpPort] = await Promise.all([
    findFreePort(viteStart),
    findFreePort(mcpStart),
  ]);
  env.VITE_PORT = String(vitePort);
  env.VESPER_DEV_PORT = String(vitePort);
  env.VESPER_MCP_PORT = String(mcpPort);

  const config = JSON.stringify({ build: { devUrl: `http://localhost:${vitePort}` } });
  // Keep options before `--` so they reach the Tauri CLI, not the app/runner.
  const sep = devArgs.indexOf('--');
  const at = sep >= 0 ? sep : devArgs.length;
  const nextArgs = [...devArgs.slice(0, at), '--config', config, ...devArgs.slice(at)];

  console.log(`[vesper] dev ports: Vite http://localhost:${vitePort}, MCP ${mcpPort}`);
  runTauri(['dev', ...nextArgs], env);
}
