// Build settings. base './' makes every asset path relative, so the built folder works from
// any path (it is served at /graduate/). The shared module ../client/gradmarket.ts sits
// outside this folder: 'dedupe' makes it use this folder's copy of @solana/web3.js and of
// the browser 'buffer' package, so the page carries one copy of each.

import { defineConfig } from 'vite';
import react from '@vitejs/plugin-react';

export default defineConfig({
  base: './',
  plugins: [react()],
  resolve: {
    dedupe: ['@solana/web3.js', 'buffer', 'react', 'react-dom'],
  },
  server: {
    fs: { allow: ['..'] },
  },
  build: {
    outDir: 'dist',
    emptyOutDir: true,
    target: 'es2022',
    sourcemap: false,
    chunkSizeWarningLimit: 900,
  },
});
