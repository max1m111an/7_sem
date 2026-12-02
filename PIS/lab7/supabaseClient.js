// supabaseClient.js — клиенты Supabase для двух проектов (ЛР7).
//
// TASK  — сервер варианта 04 «Спортивный клуб Атлет» (task.js).
// ITOG  — итоговое приложение GameZone (server.js).

import { existsSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { createClient } from "@supabase/supabase-js";

const envPath = resolve(dirname(fileURLToPath(import.meta.url)), ".env");
if (existsSync(envPath)) {
  process.loadEnvFile(envPath);
}

export const supabase_task = createClient(
  process.env.SUPABASE_URL_TASK,
  process.env.SUPABASE_PUBLISHABLE_KEY_TASK,
  {
    auth: { persistSession: false, autoRefreshToken: false },
  }
);

export const supabase_itog = createClient(
  process.env.SUPABASE_URL_ITOG,
  process.env.SUPABASE_PUBLISHABLE_KEY_ITOG,
  {
    auth: { persistSession: false, autoRefreshToken: false },
  }
);

// Клиент, который выполняет запросы от имени пользователя: RLS увидит
// auth.uid() из access_token. Используется в getDb(req) для POST/PUT/DELETE.
function userClient(url, key, token) {
  return createClient(url, key, {
    auth: { persistSession: false, autoRefreshToken: false },
    global: { headers: { Authorization: `Bearer ${token}` } },
  });
}

export function forUserTask(token) {
  return userClient(
    process.env.SUPABASE_URL_TASK,
    process.env.SUPABASE_PUBLISHABLE_KEY_TASK,
    token
  );
}

export function forUserItog(token) {
  return userClient(
    process.env.SUPABASE_URL_ITOG,
    process.env.SUPABASE_PUBLISHABLE_KEY_ITOG,
    token
  );
}
