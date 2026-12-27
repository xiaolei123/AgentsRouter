import { fileURLToPath, URL } from 'node:url';
import { defineConfig } from 'vite';
import react from '@vitejs/plugin-react';
import tailwindcss from '@tailwindcss/vite';

const host = process.env.TAURI_DEV_HOST;

// https://vitejs.dev/config/
export default defineConfig({
  plugins: [react(), tailwindcss()],
  resolve: {
    alias: { '@': fileURLToPath(new URL('./src', import.meta.url)) },
  },

  // Tauri 期望固定端口；端口被占用时直接失败，而不是悄悄换端口。
  clearScreen: false,
  server: {
    port: 1420,
    strictPort: true,
    // 固定监听回环地址，和 tauri.conf.json 的 devUrl 保持一致。
    host: host || '127.0.0.1',
    hmr: host
      ? {
          protocol: 'ws',
          host,
          port: 1421,
        }
      : undefined,
    watch: {
      // 告诉 Vite 忽略 Rust 侧的构建输出。
      ignored: ['**/src-tauri/**', '**/target/**'],
    },
  },
  envPrefix: ['VITE_', 'TAURI_ENV_*'],
  build: {
    // Windows WebView2 上调试符号过大，且涉及源码；用 sourcemap 代替。
    sourcemap: process.env.TAURI_ENV_DEBUG ? 'inline' : false,
    target: process.env.TAURI_ENV_PLATFORM == 'windows' ? 'chrome105' : 'safari13',
    minify: !process.env.TAURI_ENV_DEBUG ? 'esbuild' : false,
    outDir: 'dist',
  },
});
