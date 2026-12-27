/// <reference types="vitest/config" />
import { defineConfig } from 'vite'
import react from '@vitejs/plugin-react'
import tailwindcss from '@tailwindcss/vite'
import { fileURLToPath, URL } from 'node:url'

// Tests run in India's time zone, as the app's people do.
process.env.TZ = 'Asia/Kolkata'

// `npm run dev` serves the screens at http://localhost:5173 and sends the API to the Rust
// server on port 8000 (DHANBOARD_API names another); `npm run build` writes dist/, which the server embeds.
// For a server on this computer only: the token would cross the network unencrypted otherwise.
const api = process.env.DHANBOARD_API ?? 'http://127.0.0.1:8000'

export default defineConfig({
  plugins: [react(), tailwindcss()],
  resolve: { alias: { '@': fileURLToPath(new URL('./src', import.meta.url)) } },
  server: {
    proxy: {
      // The Host header stays localhost:5173, which the server accepts as one of its names.
      '/api': { target: api, changeOrigin: false },
      '/health': { target: api },
    },
  },
  build: {
    outDir: 'dist',
    emptyOutDir: true,
    sourcemap: false,
    chunkSizeWarningLimit: 1200,
    // Fonts stay files: the server's policy loads fonts from itself only, never data: addresses.
    assetsInlineLimit: (file) => (file.endsWith('.woff2') || file.endsWith('.woff') ? false : undefined),
  },
  test: { globals: true, environment: 'jsdom', setupFiles: ['./src/test-setup.ts'], css: false },
})
