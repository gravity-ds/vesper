#!/usr/bin/env node
// Bundles the native mpv engine into src-tauri/resources/mpv so Vesper ships
// with its own player (no external mpv installation needed by users).
//
//   macOS: copies mpv + every non-system dylib, rewrites install names to
//          @loader_path and re-signs everything ad-hoc (arm64 requirement).
//   Windows: copies mpv.exe (+ any DLLs next to it).
//   Linux: copies mpv; system libraries are expected to be packaged by the
//          AppImage/deb tooling (run this before `tauri build`).
//
// Usage: node scripts/bundle-mpv.mjs [--out <dir>] [--from <path-to-mpv>]
// Source resolution: VESPER_MPV_PATH / --from, then PATH, then common Homebrew paths.

import { execFileSync } from 'node:child_process';
import {
  chmodSync,
  copyFileSync,
  existsSync,
  mkdirSync,
  readdirSync,
  realpathSync,
  rmSync,
  statSync,
} from 'node:fs';
import { basename, dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const root = resolve(dirname(fileURLToPath(import.meta.url)), '..');
const args = process.argv.slice(2);
function argValue(flag) {
  const i = args.indexOf(flag);
  return i >= 0 ? args[i + 1] : undefined;
}
const outDir = resolve(argValue('--out') || process.env.VESPER_MPV_OUT || join(root, 'src-tauri', 'resources', 'mpv'));
const platform = process.platform;

function normalizeArch(value) {
  const first = String(value || '').split('-')[0].trim().toLowerCase();
  if (first === 'arm64' || first === 'aarch64') return 'arm64';
  if (first === 'x64' || first === 'x86_64' || first === 'amd64') return 'x64';
  if (first) return first;
  return process.arch;
}

const hostArch = normalizeArch(process.arch);
// Target architecture allows cross-compiling an Apple Silicon build on an
// Intel macOS runner: the bundled mpv/libmpv and their self-checks must match
// the target, not the build host.
const targetArch = normalizeArch(
  argValue('--arch') || process.env.VESPER_TARGET_ARCH || process.env.CARGO_BUILD_TARGET || process.arch,
);
const exeName = platform === 'win32' ? 'mpv.exe' : 'mpv';

function run(cmd, cmdArgs, options = {}) {
  return execFileSync(cmd, cmdArgs, { encoding: 'utf8', stdio: ['ignore', 'pipe', 'pipe'], ...options });
}

function isSystemPath(p) {
  return p.startsWith('/System/') || p.startsWith('/usr/lib/') || p.startsWith('/System/Library/');
}

function findMpv() {
  const explicit = argValue('--from') || process.env.VESPER_MPV_PATH || process.env.VESPER_MPV_BIN;
  const candidates = [];
  if (explicit) candidates.push(explicit);
  for (const dir of (process.env.PATH || '').split(platform === 'win32' ? ';' : ':')) {
    if (dir) candidates.push(join(dir, exeName));
  }
  if (platform === 'darwin') candidates.push('/opt/homebrew/bin/mpv', '/usr/local/bin/mpv');
  if (platform === 'linux') candidates.push('/usr/bin/mpv', '/usr/local/bin/mpv');
  for (const candidate of candidates) {
    try {
      const real = realpathSync(candidate);
      if (statSync(real).isFile()) return real;
    } catch {
      /* keep looking */
    }
  }
  return null;
}

// libmpv is used by Vesper's in-process playback engine (render API).
// It lives next to mpv in Homebrew's Cellar or in the system lib dir.
function findLibmpv(mpvExe) {
  const candidates = [];
  if (process.env.VESPER_LIBMPV_PATH) candidates.push(process.env.VESPER_LIBMPV_PATH);
  if (platform === 'darwin') {
    const mpvDir = dirname(mpvExe);
    candidates.push(join(mpvDir, '..', 'lib', 'libmpv.2.dylib'));
    candidates.push(join(mpvDir, '..', 'lib', 'libmpv.dylib'));
    candidates.push('/opt/homebrew/opt/mpv/lib/libmpv.2.dylib');
    candidates.push('/opt/homebrew/lib/libmpv.2.dylib');
    candidates.push('/usr/local/opt/mpv/lib/libmpv.2.dylib');
    candidates.push('/usr/local/lib/libmpv.2.dylib');
  } else if (platform === 'win32') {
    // A dev copy downloaded once (e.g. the mpv-dev archive) can live in the
    // ignored `.dev/mpv-dev` folder so `prepare:mpv` keeps finding libmpv even
    // when the system mpv install only ships mpv.exe.
    candidates.push(join(dirname(mpvExe), 'libmpv-2.dll'));
    candidates.push(join(root, '.dev', 'mpv-dev', 'libmpv-2.dll'));
    candidates.push(join(root, '.dev', 'mpv-dev', 'lib', 'libmpv-2.dll'));
  } else {
    for (const p of [
      '/usr/lib/x86_64-linux-gnu/libmpv.so.2',
      '/usr/lib/aarch64-linux-gnu/libmpv.so.2',
      '/usr/lib/libmpv.so.2',
      '/usr/local/lib/libmpv.so.2',
    ]) candidates.push(p);
  }
  for (const candidate of candidates) {
    try {
      const real = realpathSync(candidate);
      if (statSync(real).isFile()) return real;
    } catch {
      /* keep looking */
    }
  }
  return null;
}

function humanSize(bytes) {
  if (bytes > 1024 * 1024) return `${(bytes / 1024 / 1024).toFixed(1)} MB`;
  if (bytes > 1024) return `${(bytes / 1024).toFixed(1)} KB`;
  return `${bytes} B`;
}

function binaryArchs(file) {
  try {
    return run('lipo', ['-archs', file]).trim().split(/\s+/).filter(Boolean);
  } catch {
    return [];
  }
}

function hasMacArch(file, arch) {
  const wanted = arch === 'arm64' ? ['arm64', 'arm64e'] : ['x86_64', 'x86_64h'];
  const archs = binaryArchs(file);
  return archs.some((entry) => wanted.includes(entry));
}

// ---------------------------------------------------------------------------
// macOS
// ---------------------------------------------------------------------------

function otoolDeps(file) {
  const output = run('otool', ['-L', file]);
  const deps = [];
  for (const line of output.split('\n').slice(1)) {
    const trimmed = line.trim();
    if (!trimmed) continue;
    const cut = trimmed.lastIndexOf(' (compatibility');
    const dep = cut >= 0 ? trimmed.slice(0, cut) : trimmed.split(' (')[0];
    if (dep && dep !== file) deps.push(dep);
  }
  return deps;
}

function otoolRpaths(file) {
  const output = run('otool', ['-l', file]);
  const rpaths = [];
  const lines = output.split('\n');
  for (let i = 0; i < lines.length; i += 1) {
    if (lines[i].trim() === 'cmd LC_RPATH') {
      for (let j = i + 1; j < Math.min(i + 6, lines.length); j += 1) {
        const m = lines[j].trim().match(/^path (.+) \(offset \d+\)$/);
        if (m) {
          rpaths.push(m[1]);
          break;
        }
      }
    }
  }
  return rpaths;
}

function expandLoaderTokens(p, ownerFile, mainExe) {
  return p
    .replace(/^@loader_path/, dirname(ownerFile))
    .replace(/^@executable_path/, dirname(mainExe));
}

function resolveMacDep(dep, ownerFile, mainExe) {
  if (dep.startsWith('@rpath/')) {
    const rest = dep.slice('@rpath/'.length);
    for (const rpath of otoolRpaths(ownerFile)) {
      const candidate = join(expandLoaderTokens(rpath, ownerFile, mainExe), rest);
      try {
        return realpathSync(candidate);
      } catch {
        /* try next rpath */
      }
    }
    // Relocatable prebuilt bundles (e.g. media-kit's libmpv) ship all dylibs
    // side by side but may keep stale build-time @rpath entries (nix store).
    try {
      return realpathSync(join(dirname(ownerFile), rest));
    } catch {
      /* keep looking */
    }
    // Common fallback for Homebrew-built libraries that lost their rpaths.
    for (const fallback of ['/opt/homebrew/lib', '/usr/local/lib']) {
      try {
        return realpathSync(join(fallback, rest));
      } catch {
        /* keep looking */
      }
    }
    return null;
  }
  const expanded = expandLoaderTokens(dep, ownerFile, mainExe);
  try {
    return realpathSync(expanded);
  } catch {
    return null;
  }
}

function cleanOutput() {
  mkdirSync(outDir, { recursive: true });
  for (const entry of readdirSync(outDir)) {
    if (entry === 'README.md' || entry === '.gitkeep') continue;
    rmSync(join(outDir, entry), { recursive: true, force: true });
  }
}

function bundleMac(mpvExe, libmpv) {
  cleanOutput();
  mkdirSync(join(outDir, 'lib'), { recursive: true });

  /** realpath -> { file, base } */
  const libs = new Map();
  const roots = [mpvExe];
  // libmpv itself must be copied even when the mpv CLI does not link it
  // (e.g. the first-party mpv.app binary shipped next to a prebuilt libmpv).
  if (libmpv) {
    libs.set(libmpv, { file: libmpv, base: basename(libmpv) });
    roots.push(libmpv);
  }
  const queue = roots.map((file) => ({ file, deps: otoolDeps(file) }));
  const depMaps = new Map(); // realpath -> Map<originalDep, resolvedRealpath>

  while (queue.length) {
    const { file, deps } = queue.shift();
    const map = new Map();
    for (const dep of deps) {
      if (isSystemPath(dep)) continue;
      if (dep.startsWith('@') && !dep.startsWith('@rpath/') && !dep.startsWith('@loader_path/') && !dep.startsWith('@executable_path/')) {
        continue; // @loader_path of system frameworks etc.
      }
      const resolved = resolveMacDep(dep, file, mpvExe);
      if (!resolved || isSystemPath(resolved)) {
        if (/^(\/opt\/|\/usr\/local\/)/.test(dep)) {
          console.warn(`  ! unresolved dependency: ${dep} (from ${basename(file)})`);
        }
        continue;
      }
      map.set(dep, resolved);
      if (!libs.has(resolved)) {
        const base = basename(resolved);
        libs.set(resolved, { file: resolved, base });
        queue.push({ file: resolved, deps: otoolDeps(resolved) });
      }
    }
    depMaps.set(file, map);
  }

  // Copy files.
  const outExe = join(outDir, 'mpv');
  copyFileSync(mpvExe, outExe);
  chmodSync(outExe, 0o755);
  for (const { file, base } of libs.values()) {
    copyFileSync(file, join(outDir, 'lib', base));
    chmodSync(join(outDir, 'lib', base), 0o755);
  }

  // Rewrite install names:
  //   mpv       -> @loader_path/lib/<base>
  //   lib/*     -> siblings via @loader_path/<base>, own id @loader_path/<base>
  const modified = [outExe];
  const change = (target, oldDep, newDep) => {
    run('install_name_tool', ['-change', oldDep, newDep, target]);
  };
  for (const [dep, resolved] of depMaps.get(mpvExe) || []) {
    change(outExe, dep, `@loader_path/lib/${libs.get(resolved).base}`);
  }
  for (const { file, base } of libs.values()) {
    const copied = join(outDir, 'lib', base);
    modified.push(copied);
    run('install_name_tool', ['-id', `@loader_path/${base}`, copied]);
    for (const [dep, resolved] of depMaps.get(file) || []) {
      change(copied, dep, `@loader_path/${libs.get(resolved).base}`);
    }
  }

  // arm64 requires a valid signature; ad-hoc re-signing after install_name_tool.
  for (const file of modified) {
    try {
      run('codesign', ['--force', '--sign', '-', '--timestamp=none', file], { stdio: ['ignore', 'pipe', 'pipe'] });
    } catch (error) {
      console.warn(`  ! codesign failed for ${file}: ${error.message}`);
    }
  }
  return { files: modified.length, libs: libs.size };
}

function bundleWindows(mpvExe, libmpv) {
  cleanOutput();
  const dest = join(outDir, 'mpv.exe');
  copyFileSync(mpvExe, dest);
  let extra = 0;
  // Some Windows builds ship helper DLLs next to mpv.exe; take them along.
  for (const name of readdirSync(dirname(mpvExe))) {
    if (!/\.dll$/i.test(name)) continue;
    copyFileSync(join(dirname(mpvExe), name), join(outDir, name));
    extra += 1;
  }
  if (libmpv) {
    const libDest = join(outDir, 'libmpv-2.dll');
    if (!existsSync(libDest) || realpathSync(libDest) !== libmpv) {
      copyFileSync(libmpv, libDest);
      extra += 1;
    }
  }
  return { files: 1 + extra, libs: extra };
}

function bundleLinux(mpvExe, libmpv) {
  cleanOutput();
  const dest = join(outDir, 'mpv');
  copyFileSync(mpvExe, dest);
  chmodSync(dest, 0o755);
  let files = 1;
  let libs = 0;
  if (libmpv) {
    mkdirSync(join(outDir, 'lib'), { recursive: true });
    copyFileSync(libmpv, join(outDir, 'lib', 'libmpv.so.2'));
    files += 1;
    libs += 1;
  }
  return { files, libs };
}

// ---------------------------------------------------------------------------

function directorySize(dir) {
  let total = 0;
  for (const entry of readdirSync(dir, { withFileTypes: true })) {
    const p = join(dir, entry.name);
    total += entry.isDirectory() ? directorySize(p) : statSync(p).size;
  }
  return total;
}

const mpv = findMpv();
if (!mpv) {
  console.error(
    'mpv not found. Install it first (macOS: brew install mpv; Windows: mpv.exe in PATH or VESPER_MPV_PATH; Linux: apt install mpv) or pass --from <path>.',
  );
  process.exit(1);
}

const crossArch = platform === 'darwin' && targetArch !== hostArch;
console.log(`Bundling native player from: ${mpv} (target ${targetArch}${crossArch ? `, host ${hostArch}` : ''})`);
if (platform === 'darwin' && !hasMacArch(mpv, targetArch)) {
  console.error(
    `mpv binary architecture mismatch: expected ${targetArch}, got "${binaryArchs(mpv).join(' ') || 'unknown'}" (${mpv})`,
  );
  process.exit(1);
}
const libmpv = findLibmpv(mpv);
if (libmpv) {
  console.log(`Bundling libmpv from: ${libmpv}`);
  if (platform === 'darwin' && !hasMacArch(libmpv, targetArch)) {
    console.error(
      `libmpv architecture mismatch: expected ${targetArch}, got "${binaryArchs(libmpv).join(' ') || 'unknown'}" (${libmpv})`,
    );
    process.exit(1);
  }
} else {
  console.warn('  ! libmpv not found; the in-process render engine will be unavailable (external mpv fallback).');
}
const result =
  platform === 'darwin'
    ? bundleMac(mpv, libmpv)
    : platform === 'win32'
      ? bundleWindows(mpv, libmpv)
      : bundleLinux(mpv, libmpv);

// Quick self-check: the bundled binary must start.
const bundledExe = join(outDir, exeName);
if (!existsSync(bundledExe)) {
  console.error(`Bundled binary missing: ${bundledExe}`);
  process.exit(1);
}
try {
  if (crossArch) {
    console.log(`Self-check skipped: bundled mpv is ${targetArch}, build host is ${hostArch}`);
  } else {
    const cleanEnv = { ...process.env };
    delete cleanEnv.DYLD_LIBRARY_PATH;
    delete cleanEnv.DYLD_FALLBACK_LIBRARY_PATH;
    delete cleanEnv.LD_LIBRARY_PATH;
    const version = run(bundledExe, ['--version'], { env: cleanEnv, timeout: 30000 })
      .split('\n')[0]
      .trim();
    console.log(`Self-check OK: ${version}`);
  }
} catch (error) {
  console.error(`Bundled mpv failed to start: ${error.message}`);
  process.exit(1);
}

if (platform === 'darwin' && libmpv) {
  const bundledLibmpv = [join(outDir, 'lib', 'libmpv.2.dylib'), join(outDir, 'lib', basename(libmpv))]
    .find((candidate) => existsSync(candidate));
  if (!bundledLibmpv) {
    console.error('Bundled libmpv missing');
    process.exit(1);
  }
  if (!hasMacArch(bundledLibmpv, targetArch)) {
    console.error(`Bundled libmpv is not ${targetArch}`);
    process.exit(1);
  }
  if (crossArch) {
    console.log(`Self-check skipped: bundled libmpv is ${targetArch}, build host is ${hostArch}`);
  } else {
    try {
      const cleanEnv = { ...process.env };
      delete cleanEnv.DYLD_LIBRARY_PATH;
      delete cleanEnv.DYLD_FALLBACK_LIBRARY_PATH;
      run('python3', ['-c', 'import ctypes, sys; ctypes.CDLL(sys.argv[1])', bundledLibmpv], {
        env: cleanEnv,
        timeout: 30000,
      });
      console.log('Self-check OK: bundled libmpv loads');
    } catch (error) {
      console.error(`Bundled libmpv failed to load: ${error.message}`);
      process.exit(1);
    }
  }
}

if (platform === 'darwin') {
  try {
    const leaks = run('otool', ['-L', bundledExe])
      .split('\n')
      .filter((l) => l.includes('/opt/homebrew/') || l.includes('/usr/local/'));
    if (leaks.length) console.warn(`  ! external references remain:\n${leaks.join('\n')}`);
  } catch {
    /* ignore */
  }
}

console.log(
  `Bundled mpv → ${outDir} (${result.files} files, ${result.libs} libs, ${humanSize(directorySize(outDir))})`,
);
