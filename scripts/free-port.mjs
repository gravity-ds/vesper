#!/usr/bin/env node
// Finds a free TCP port so several dev stacks (Vite, MCP bridge) from
// different projects can run side by side without colliding.
import { createServer } from 'node:net';
import { pathToFileURL } from 'node:url';

function canBind(port, host) {
  return new Promise((resolve) => {
    const server = createServer();
    server.unref();
    server.once('error', (err) => {
      // Unsupported address family means nothing is bound there.
      if (err && (err.code === 'EADDRNOTAVAIL' || err.code === 'EAFNOSUPPORT')) resolve(true);
      else resolve(false);
    });
    try {
      server.listen({ port, host, exclusive: true }, () => server.close(() => resolve(true)));
    } catch {
      resolve(false);
    }
  });
}

export async function isPortFree(port) {
  const [v4, v6] = await Promise.all([canBind(port, '127.0.0.1'), canBind(port, '::1')]);
  return v4 && v6;
}

export async function findFreePort(start = 5173, attempts = 200) {
  const base = Number.isFinite(Number(start)) && Number(start) > 0 ? Math.floor(Number(start)) : 5173;
  for (let port = base; port < base + attempts && port <= 65535; port += 1) {
    if (await isPortFree(port)) return port;
  }
  throw new Error(`No free port found starting at ${base}`);
}

if (process.argv[1] && pathToFileURL(process.argv[1]).href === import.meta.url) {
  // CLI: node scripts/free-port.mjs [startPort] -> prints a free port.
  const start = Number(process.argv[2] || 5173);
  findFreePort(start)
    .then((port) => console.log(port))
    .catch((err) => {
      console.error(err.message);
      process.exit(1);
    });
}
