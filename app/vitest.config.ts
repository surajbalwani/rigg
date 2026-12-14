import react from '@vitejs/plugin-react';
import { defineConfig } from 'vitest/config';

export default defineConfig({
  plugins: [react()],
  test: {
    environment: 'jsdom',
    setupFiles: ['src/test/setup.ts'],
    include: ['src/**/*.test.{ts,tsx}'],
    coverage: {
      provider: 'v8',
      include: ['src/**'],
      exclude: ['src/api/fixtures/**', 'src/test/**', 'src/main.tsx', 'src/vite-env.d.ts', 'src/**/*.test.{ts,tsx}'],
      reporter: ['text', 'html'],
      thresholds: { lines: 80 },
    },
  },
});
