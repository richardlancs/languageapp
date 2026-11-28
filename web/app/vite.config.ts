import react from '@vitejs/plugin-react';
import { defineConfig, loadEnv, type ProxyOptions } from 'vite';
import { createMock } from './mock/vite-mock-plugin.ts';

export default defineConfig(({ mode }) => {
  const env = { ...loadEnv(mode, process.cwd(), ''), ...process.env };
  const mocking = env.MOCK === '1';
  const apiUrl = env.VITE_API_URL || 'http://localhost:8080';
  const mock = mocking ? createMock(env.MOCK_PRISM_URL || 'http://127.0.0.1:4010') : null;

  const proxy: Record<string, ProxyOptions> = mock
    ? { '/v1': mock.proxy }
    : { '/v1': { target: apiUrl, changeOrigin: true, ws: true } };

  return {
    plugins: [react(), ...(mock ? [mock.plugin] : [])],
    server: {
      port: Number(env.PORT || 5173),
      strictPort: true,
      proxy,
      // tokens.css lives in ../design (single source of truth).
      fs: { allow: ['..'] },
    },
    preview: { proxy },
    build: { sourcemap: true },
  };
});
