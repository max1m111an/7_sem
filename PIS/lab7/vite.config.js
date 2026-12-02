import react from '@vitejs/plugin-react'
import { defineConfig, loadEnv } from 'vite'

export default defineConfig(({ mode }) => {
  const env = loadEnv(mode, process.cwd(), '')
  const project = mode === 'itog' ? 'ITOG' : 'TASK'
  const apiTarget = env.VITE_API_TARGET || `http://localhost:${env.PORT || 3000}`

  const proxy = {
    '/api': {
      target: apiTarget,
      changeOrigin: true,
    },
  }

  return {
    define: {
      'import.meta.env.VITE_SUPABASE_URL': JSON.stringify(env[`SUPABASE_URL_${project}`] || ''),
      'import.meta.env.VITE_SUPABASE_PUBLISHABLE_KEY': JSON.stringify(env[`SUPABASE_PUBLISHABLE_KEY_${project}`] || ''),
    },
    plugins: [react()],
    server: {
      port: 5173,
      strictPort: true,
      proxy,
    },
    preview: {
      port: 4173,
      strictPort: true,
      proxy,
    },
  }
})
