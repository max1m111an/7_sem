import { existsSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { createClient } from "@supabase/supabase-js";

const envPath = resolve(dirname(fileURLToPath(import.meta.url)), ".env");
if (existsSync(envPath)) process.loadEnvFile(envPath);

export function projectDatabase(project) {
  const url = process.env[`SUPABASE_URL_${project}`];
  const key = process.env[`SUPABASE_PUBLISHABLE_KEY_${project}`];
  if (!url || !key) throw new Error(`Укажите SUPABASE_URL_${project} и SUPABASE_PUBLISHABLE_KEY_${project} в .env`);
  const auth = { persistSession: false, autoRefreshToken: false };
  const publicDb = createClient(url, key, { auth });

  async function requireUser(req, res, next) {
    if (["GET", "HEAD", "OPTIONS"].includes(req.method)) return next();
    const token = /^Bearer ([^\s]+)$/i.exec(req.get("Authorization") || "")?.[1];
    if (!token) return res.status(401).json({ error: "Требуется вход" });
    const { data, error } = await publicDb.auth.getUser(token);
    if (error || !data.user) {
      const status = error?.status >= 500 ? 503 : 401;
      return res.status(status).json({ error: status === 503 ? "Сервис авторизации недоступен" : "Сессия недействительна" });
    }
    req.userId = data.user.id;
    req.db = createClient(url, key, { auth, global: { headers: { Authorization: `Bearer ${token}` } } });
    next();
  }

  return { publicDb, requireUser };
}
