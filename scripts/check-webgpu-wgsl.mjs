#!/usr/bin/env node
// Validate every compiled OUT_DIR/*.wgsl shader module against real browser
// WebGPU (Chromium Dawn/Tint) via Chrome DevTools Protocol using only Node.js
// built-ins. Native wgpu/naga does not perform full W3C WGSL uniformity
// analysis, so this check is a mandatory pre-release gate.

import { execFileSync, spawn } from 'node:child_process';
import { mkdtempSync, readdirSync, readFileSync, rmSync } from 'node:fs';
import http from 'node:http';
import net from 'node:net';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const __filename = fileURLToPath(import.meta.url);
const __dirname = path.dirname(__filename);
const REPO_ROOT = path.resolve(__dirname, '..');

function parseArgs(argv) {
  const opts = {
    outDir: null,
    noBuild: false,
    headed: false,
    denyWarnings: false,
    chromium: process.env.CHROMIUM_BIN || process.env.CHROME_BIN || null,
  };
  for (let i = 0; i < argv.length; i++) {
    const arg = argv[i];
    if (arg === '--out-dir') {
      opts.outDir = argv[++i];
      if (!opts.outDir) throw new Error('--out-dir requires a path');
    } else if (arg === '--no-build') {
      opts.noBuild = true;
    } else if (arg === '--headed') {
      opts.headed = true;
    } else if (arg === '--deny-warnings') {
      opts.denyWarnings = true;
    } else if (arg === '--chromium') {
      opts.chromium = argv[++i];
      if (!opts.chromium) throw new Error('--chromium requires a path');
    } else if (arg === '-h' || arg === '--help') {
      console.log(
        [
          'Usage: node scripts/check-webgpu-wgsl.mjs [options]',
          '',
          'Options:',
          '  --out-dir <path>   Validate *.wgsl files in an existing OUT_DIR (implies --no-build)',
          '  --no-build         Skip running cargo check to discover OUT_DIR (requires --out-dir)',
          '  --headed           Prefer headed Chromium (X11/Vulkan) instead of trying headless first',
          '  --deny-warnings    Exit non-zero on WGSL compilation warnings as well as errors',
          '  --chromium <path>  Explicit Chromium/Chrome executable path (or set CHROMIUM_BIN)',
        ].join('\n'),
      );
      process.exit(0);
    } else {
      throw new Error(`Unknown option: ${arg}`);
    }
  }
  return opts;
}

function expectedArtifactsFromBuildRs() {
  const src = readFileSync(path.join(REPO_ROOT, 'build.rs'), 'utf8');
  const names = new Set();
  for (const match of src.matchAll(/build_artifact\([^,]+,\s*"([^"]+)"\)/g)) {
    names.add(`${match[1]}.wgsl`);
  }
  // Match tuple array items like `(false, "lens_1x"), (true, "lens_4x")`
  for (const match of src.matchAll(/\(\s*(?:true|false)\s*,\s*"([^"]+)"\s*\)/g)) {
    names.add(`${match[1]}.wgsl`);
  }
  return [...names].sort();
}

function discoverOutDirViaCargo() {
  const stdout = execFileSync(
    'cargo',
    ['check', '--locked', '--lib', '--message-format=json'],
    {
      cwd: REPO_ROOT,
      encoding: 'utf8',
      maxBuffer: 64 * 1024 * 1024,
      stdio: ['ignore', 'pipe', 'inherit'],
    },
  );
  let outDir = null;
  for (const line of stdout.split('\n')) {
    if (!line.trim()) continue;
    let msg;
    try {
      msg = JSON.parse(line);
    } catch {
      continue;
    }
    if (
      msg.reason === 'build-script-executed' &&
      typeof msg.package_id === 'string' &&
      msg.package_id.includes('icexiv-renderer') &&
      typeof msg.out_dir === 'string'
    ) {
      outDir = msg.out_dir;
    }
  }
  if (!outDir) {
    throw new Error('Could not discover OUT_DIR from cargo check --message-format=json');
  }
  return outDir;
}

function findChromium(explicit) {
  if (explicit) return explicit;
  const candidates = [
    'chromium',
    'chromium-browser',
    'google-chrome',
    'google-chrome-stable',
  ];
  for (const name of candidates) {
    try {
      const resolved = execFileSync('which', [name], {
        encoding: 'utf8',
        stdio: ['ignore', 'pipe', 'ignore'],
      }).trim();
      if (resolved) return resolved;
    } catch {
      // try next
    }
  }
  throw new Error(
    'No Chromium/Chrome binary found on PATH. Install Chromium or set CHROMIUM_BIN=/path/to/chromium.',
  );
}

function getFreePort() {
  return new Promise((resolve, reject) => {
    const srv = net.createServer();
    srv.unref();
    srv.on('error', reject);
    srv.listen(0, '127.0.0.1', () => {
      const { port } = srv.address();
      srv.close(() => resolve(port));
    });
  });
}

function startLocalOriginServer() {
  return new Promise((resolve, reject) => {
    const server = http.createServer((_req, res) => {
      res.writeHead(200, { 'Content-Type': 'text/html; charset=utf-8' });
      res.end('<!doctype html><meta charset="utf-8"><title>WebGPU WGSL Check</title>');
    });
    server.on('error', reject);
    server.listen(0, '127.0.0.1', () => {
      const { port } = server.address();
      resolve({ server, url: `http://127.0.0.1:${port}/` });
    });
  });
}

async function waitForPageTarget(debugPort, child, stderrChunks, timeoutMs = 20000) {
  const deadline = Date.now() + timeoutMs;
  while (Date.now() < deadline) {
    if (child.exitCode !== null) {
      throw new Error(
        `Chromium exited early (code ${child.exitCode}):\n${stderrChunks.join('')}`,
      );
    }
    try {
      const res = await fetch(`http://127.0.0.1:${debugPort}/json/list`);
      if (res.ok) {
        const targets = await res.json();
        const page = targets.find(
          (t) => t.type === 'page' && typeof t.webSocketDebuggerUrl === 'string',
        );
        if (page) return page.webSocketDebuggerUrl;
      }
    } catch {
      // retry until Chrome opens debugging port
    }
    await new Promise((r) => setTimeout(r, 150));
  }
  throw new Error(
    `Timed out waiting for Chromium DevTools endpoint on port ${debugPort}:\n${stderrChunks.join('')}`,
  );
}

class CdpClient {
  constructor(ws) {
    this.ws = ws;
    this.nextId = 1;
    this.pending = new Map();
    this.listeners = new Map();
    ws.addEventListener('message', (event) => {
      const msg = JSON.parse(String(event.data));
      if (typeof msg.id === 'number') {
        const entry = this.pending.get(msg.id);
        if (entry) {
          this.pending.delete(msg.id);
          if (msg.error) {
            entry.reject(new Error(`CDP error ${msg.error.code}: ${msg.error.message}`));
          } else {
            entry.resolve(msg.result);
          }
        }
      } else if (typeof msg.method === 'string') {
        const handlers = this.listeners.get(msg.method);
        if (handlers) {
          for (const fn of handlers) fn(msg.params);
        }
      }
    });
    ws.addEventListener('close', () => {
      for (const entry of this.pending.values()) {
        entry.reject(new Error('CDP WebSocket closed'));
      }
      this.pending.clear();
    });
  }

  static connect(wsUrl) {
    return new Promise((resolve, reject) => {
      const ws = new WebSocket(wsUrl);
      const onError = (err) => reject(new Error(`CDP connect failed: ${err.message || err}`));
      ws.addEventListener('error', onError, { once: true });
      ws.addEventListener(
        'open',
        () => {
          ws.removeEventListener('error', onError);
          resolve(new CdpClient(ws));
        },
        { once: true },
      );
    });
  }

  send(method, params = {}) {
    const id = this.nextId++;
    return new Promise((resolve, reject) => {
      this.pending.set(id, { resolve, reject });
      this.ws.send(JSON.stringify({ id, method, params }));
    });
  }

  once(method) {
    return new Promise((resolve) => {
      let set = this.listeners.get(method);
      if (!set) {
        set = new Set();
        this.listeners.set(method, set);
      }
      const wrapper = (params) => {
        set.delete(wrapper);
        resolve(params);
      };
      set.add(wrapper);
    });
  }

  close() {
    try {
      this.ws.close();
    } catch {
      // ignore
    }
  }
}

async function runInChromium({ chromiumPath, url, shaders, mode }) {
  const debugPort = await getFreePort();
  const userDataDir = mkdtempSync(path.join(os.tmpdir(), 'icexiv-webgpu-wgsl-'));
  const baseArgs = [
    `--remote-debugging-port=${debugPort}`,
    `--user-data-dir=${userDataDir}`,
    '--no-first-run',
    '--no-default-browser-check',
    '--enable-unsafe-webgpu',
    '--enable-features=Vulkan',
    '--use-angle=vulkan',
  ];
  const modeArgs =
    mode === 'headless'
      ? ['--headless=new']
      : ['--ozone-platform=x11', '--window-size=200,200'];
  const args = [...modeArgs, ...baseArgs, url];

  const child = spawn(chromiumPath, args, {
    stdio: ['ignore', 'ignore', 'pipe'],
  });
  const stderrChunks = [];
  child.stderr.setEncoding('utf8');
  child.stderr.on('data', (chunk) => stderrChunks.push(chunk));

  let cdp = null;
  try {
    const wsUrl = await waitForPageTarget(debugPort, child, stderrChunks);
    cdp = await CdpClient.connect(wsUrl);
    await cdp.send('Page.enable');
    await cdp.send('Runtime.enable');
    const loaded = cdp.once('Page.loadEventFired');
    await cdp.send('Page.navigate', { url });
    await Promise.race([
      loaded,
      new Promise((_, reject) =>
        setTimeout(() => reject(new Error('Timed out waiting for local page load')), 10000),
      ),
    ]);

    const expression = `(async (shaderList) => {
      if (!navigator.gpu) {
        return { fatal: 'navigator.gpu is unavailable in this Chromium session' };
      }
      let adapter = await navigator.gpu.requestAdapter();
      if (!adapter) {
        adapter = await navigator.gpu.requestAdapter({ forceFallbackAdapter: true });
      }
      if (!adapter) {
        return { fatal: 'navigator.gpu.requestAdapter() returned null' };
      }
      const rawInfo = adapter.info || (adapter.requestAdapterInfo ? await adapter.requestAdapterInfo() : {});
      const adapterInfo = {
        vendor: rawInfo.vendor || '',
        architecture: rawInfo.architecture || '',
        device: rawInfo.device || '',
        description: rawInfo.description || '',
        isFallbackAdapter: Boolean(adapter.isFallbackAdapter),
      };
      const device = await adapter.requestDevice();
      const results = [];
      for (const s of shaderList) {
        device.pushErrorScope('validation');
        const mod = device.createShaderModule({ label: s.name, code: s.code });
        const info = await mod.getCompilationInfo();
        const err = await device.popErrorScope();
        results.push({
          name: s.name,
          messages: info.messages.map((m) => ({
            type: m.type,
            lineNum: m.lineNum,
            linePos: m.linePos,
            offset: m.offset,
            length: m.length,
            message: m.message,
          })),
          validationError: err ? err.message : null,
        });
      }
      device.destroy();
      return { adapterInfo, results };
    })(${JSON.stringify(shaders)})`;

    const evalRes = await cdp.send('Runtime.evaluate', {
      expression,
      awaitPromise: true,
      returnByValue: true,
    });
    if (evalRes.exceptionDetails) {
      const desc =
        evalRes.exceptionDetails.exception?.description ||
        evalRes.exceptionDetails.text ||
        'Unknown browser evaluation exception';
      throw new Error(`Browser evaluation failed: ${desc}`);
    }
    return evalRes.result.value;
  } finally {
    if (cdp) cdp.close();
    if (child.exitCode === null) {
      child.kill('SIGTERM');
      await new Promise((resolve) => {
        const timer = setTimeout(() => {
          try {
            child.kill('SIGKILL');
          } catch {
            // ignore
          }
          resolve();
        }, 3000);
        child.once('exit', () => {
          clearTimeout(timer);
          resolve();
        });
      });
    }
    rmSync(userDataDir, { recursive: true, force: true });
  }
}

function formatCodeContext(code, lineNum, linePos) {
  if (!lineNum || lineNum < 1) return '';
  const lines = code.split('\n');
  const start = Math.max(1, lineNum - 2);
  const end = Math.min(lines.length, lineNum + 2);
  const width = String(end).length;
  const out = [];
  for (let n = start; n <= end; n++) {
    const prefix = n === lineNum ? '>' : ' ';
    out.push(`    ${prefix} ${String(n).padStart(width)} | ${lines[n - 1]}`);
    if (n === lineNum && linePos && linePos > 0) {
      const pad = ' '.repeat(width + 5 + Math.max(0, linePos - 1));
      out.push(`    ${pad}^`);
    }
  }
  return out.join('\n');
}

async function main() {
  const opts = parseArgs(process.argv.slice(2));
  const outDir = opts.outDir
    ? path.resolve(opts.outDir)
    : opts.noBuild
      ? (() => {
          throw new Error('--no-build requires --out-dir <path>');
        })()
      : discoverOutDirViaCargo();

  const wgslFiles = readdirSync(outDir)
    .filter((f) => f.endsWith('.wgsl'))
    .sort();
  if (wgslFiles.length === 0) {
    throw new Error(`No *.wgsl artifacts found in ${outDir}`);
  }

  const materials = readFileSync(path.join(outDir, 'materials.txt'), 'utf8').trim().split(/\r?\n/);
  const models = wgslFiles.filter((name) => name.startsWith('model_'));
  const production = materials.filter((name) => !name.endsWith('_debug.wgsl'));
  if (models.length !== 32 || materials.length !== 32 || production.length !== 16 ||
      production.some((name) => !materials.includes(name.replace('.wgsl', '_debug.wgsl')))) {
    throw new Error("Expected 16 production and 16 debug model modules");
  }
  const expected = [...expectedArtifactsFromBuildRs(), 'vertical_fog.wgsl', ...materials];
  const missing = expected.filter((f) => !wgslFiles.includes(f));
  if (missing.length > 0) {
    throw new Error(
      `OUT_DIR (${outDir}) is missing compiled WGSL artifacts declared in build.rs: ${missing.join(', ')}`,
    );
  }

  const shaders = wgslFiles.map((name) => ({
    name,
    code: readFileSync(path.join(outDir, name), 'utf8'),
  }));
  const shaderMap = new Map(shaders.map((s) => [s.name, s.code]));

  const chromiumPath = findChromium(opts.chromium);
  const { server, url } = await startLocalOriginServer();

  const modes = opts.headed
    ? ['headed', 'headless']
    : process.env.DISPLAY
      ? ['headless', 'headed']
      : ['headless'];

  let runResult = null;
  let usedMode = null;
  const attempts = [];
  try {
    for (const mode of modes) {
      try {
        const res = await runInChromium({ chromiumPath, url, shaders, mode });
        if (res && !res.fatal) {
          runResult = res;
          usedMode = mode;
          break;
        }
        attempts.push(`${mode}: ${res?.fatal || 'empty result'}`);
      } catch (err) {
        attempts.push(`${mode}: ${err.message}`);
      }
    }
  } finally {
    await new Promise((resolve) => server.close(resolve));
  }

  if (!runResult) {
    console.error('Failed to acquire a Chromium WebGPU device:');
    for (const a of attempts) console.error(`  - ${a}`);
    process.exit(2);
  }

  const { adapterInfo, results } = runResult;
  console.log(
    `WebGPU WGSL check (${usedMode}, chromium=${chromiumPath}, out_dir=${outDir})`,
  );
  console.log(
    `Adapter: vendor=${adapterInfo.vendor || 'unknown'} architecture=${adapterInfo.architecture || 'unknown'} device=${adapterInfo.device || 'unknown'} fallback=${adapterInfo.isFallbackAdapter}`,
  );

  let totalErrors = 0;
  let totalWarnings = 0;

  for (const r of results) {
    const errors = r.messages.filter((m) => m.type === 'error');
    const warnings = r.messages.filter((m) => m.type === 'warning');
    const hasValidationErr = Boolean(r.validationError);
    totalErrors += errors.length + (hasValidationErr && errors.length === 0 ? 1 : 0);
    totalWarnings += warnings.length;

    const status =
      errors.length > 0 || hasValidationErr
        ? 'FAIL'
        : warnings.length > 0
          ? 'WARN'
          : 'PASS';
    console.log(
      `  [${status}] ${r.name} (errors=${errors.length}, warnings=${warnings.length})`,
    );

    const code = shaderMap.get(r.name) || '';
    for (const m of r.messages) {
      console.error(`    (${m.type}) ${r.name}:${m.lineNum}:${m.linePos}: ${m.message}`);
      const ctx = formatCodeContext(code, m.lineNum, m.linePos);
      if (ctx) console.error(ctx);
    }
    if (hasValidationErr && errors.length === 0) {
      console.error(`    (validation) ${r.validationError}`);
    }
  }

  console.log(
    `Summary: ${results.length} WGSL modules checked, ${totalErrors} error(s), ${totalWarnings} warning(s).`,
  );

  if (totalErrors > 0 || (opts.denyWarnings && totalWarnings > 0)) {
    process.exit(1);
  }
}

main().catch((err) => {
  console.error(err.stack || err.message || String(err));
  process.exit(1);
});
