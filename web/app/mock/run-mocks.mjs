#!/usr/bin/env node
// Starts the Prism mock of openapi/openapi.yaml and, with --with-vite, the Vite dev server in MOCK mode.
// Usage: pnpm dev:mock   (then open http://localhost:5173)
import { spawn } from 'node:child_process';
import { fileURLToPath } from 'node:url';

const root = fileURLToPath(new URL('..', import.meta.url));
const port = process.env.MOCK_PRISM_PORT ?? '4010';
const children = [];
function run(cmd, args, env = {}) {
  const c = spawn(cmd, args, { cwd: root, stdio: 'inherit', env: { ...process.env, ...env } });
  children.push(c);
  c.on('exit', (code) => {
    for (const o of children) if (o !== c) o.kill();
    process.exit(code ?? 0);
  });
}
run('pnpm', ['exec', 'prism', 'mock', '../../openapi/openapi.yaml', '-h', '127.0.0.1', '-p', port]);
if (process.argv.includes('--with-vite')) {
  run('pnpm', ['exec', 'vite'], { MOCK: '1', MOCK_PRISM_URL: `http://127.0.0.1:${port}` });
}
for (const sig of ['SIGINT', 'SIGTERM']) process.on(sig, () => children.forEach((c) => c.kill(sig)));
