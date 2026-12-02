// server.js — API итогового приложения GameZone (ЛР7).
//
// Два независимых объекта: games (каталог игр) и services (услуги клуба).
// Дополнительно — game_services (связка «игра входит в услугу») с двумя
// внешними ключами.
//
// Данные хранятся в облачной базе Supabase (проект ITOG). Все операции идут
// через @supabase/supabase-js: чтение — анонимным клиентом, запись — клиентом
// от имени пользователя (Bearer-токен), чтобы RLS проверял auth.uid() = user_id.

import express from "express";
import cors from "cors";
import { supabase_itog, forUserItog } from "./supabaseClient.js";

const PORT = Number(process.env.PORT) || 3000;

const app = express();
app.use(cors());
app.use(express.json());

// ---------- вспомогательные функции ----------

class HttpError extends Error {
  constructor(status, message) {
    super(message);
    this.status = status;
  }
}

const asyncHandler = (handler) => (req, res, next) =>
  Promise.resolve(handler(req, res, next)).catch(next);

const GAME_FIELDS = [
  { name: "title", type: "text" },
  { name: "genre", type: "text" },
  { name: "price", type: "int" },
  { name: "rating", type: "decimal" },
  { name: "match_format", type: "text" },
  { name: "is_hot", type: "bool" },
];

const SERVICE_FIELDS = [
  { name: "title", type: "text" },
  { name: "icon", type: "text" },
  { name: "description", type: "text" },
  { name: "price", type: "int" },
  { name: "duration_min", type: "int" },
  { name: "is_active", type: "bool" },
];

const GAME_SERVICE_FIELDS = [
  { name: "game_id", type: "int" },
  { name: "service_id", type: "int" },
  { name: "session_time", type: "time" },
  { name: "room", type: "text" },
];

function parseValue(type, raw, field) {
  if (type === "text") {
    const value = String(raw ?? "").trim();
    if (!value) throw new HttpError(400, `Поле "${field}" обязательно`);
    return value;
  }

  if (type === "int") {
    if (raw === "" || raw === null || raw === undefined) {
      throw new HttpError(400, `Поле "${field}" обязательно`);
    }
    const value = Number(raw);
    if (!Number.isInteger(value)) {
      throw new HttpError(400, `Поле "${field}" должно быть целым числом`);
    }
    return value;
  }

  if (type === "decimal") {
    if (raw === "" || raw === null || raw === undefined) {
      throw new HttpError(400, `Поле "${field}" обязательно`);
    }
    const value = Number(raw);
    if (!Number.isFinite(value)) {
      throw new HttpError(400, `Поле "${field}" должно быть числом`);
    }
    return value;
  }

  if (type === "bool") {
    if (typeof raw === "boolean") return raw;
    const value = String(raw ?? "").trim().toLowerCase();
    if (["true", "1", "on", "yes"].includes(value)) return true;
    if (["false", "0", "off", "no", ""].includes(value)) return false;
    throw new HttpError(400, `Поле "${field}" должно быть логическим значением`);
  }

  if (type === "time") {
    const value = String(raw ?? "").trim();
    if (!/^([01]\d|2[0-3]):[0-5]\d(:[0-5]\d)?$/.test(value)) {
      throw new HttpError(400, `Поле "${field}" должно содержать время (ЧЧ:ММ)`);
    }
    return value.length === 5 ? `${value}:00` : value;
  }

  throw new HttpError(500, `Неизвестный тип поля "${type}"`);
}

// Объект для insert/update: ключи совпадают с колонками Supabase.
function payloadFromBody(body, fields) {
  const payload = {};
  for (const { name, type } of fields) {
    payload[name] = parseValue(type, body?.[name], name);
  }
  return payload;
}

function parseId(req) {
  const id = Number(req.params.id);
  if (!Number.isInteger(id) || id <= 0) {
    throw new HttpError(400, "Некорректный id");
  }
  return id;
}

// ---------- Supabase: клиент от имени пользователя ----------

function bearerToken(req) {
  const header = req.headers.authorization || "";
  const [scheme, token] = header.split(" ");
  return scheme?.toLowerCase() === "bearer" && token ? token.trim() : "";
}

// Если токен передан, запросы идут от имени пользователя и RLS видит
// auth.uid(). Без токена остаётся анонимный клиент — тогда RLS-политика
// сама решит, можно ли читать/изменять строку.
function getDb(req) {
  const token = bearerToken(req);
  return (token && forUserItog(token)) || supabase_itog;
}

// userId из access_token нужен, только если клиент не прислал user_id.
// Токен всё равно проверяет сама база (RLS), поэтому декодирование без
// проверки подписи здесь безопасно.
function userIdFromToken(token) {
  try {
    const payload = JSON.parse(
      Buffer.from(token.split(".")[1], "base64url").toString("utf8")
    );
    return payload.sub || null;
  } catch {
    return null;
  }
}

function insertUser(req) {
  const fromBody = String(req.body?.user_id ?? "").trim();
  if (fromBody) return fromBody;
  return userIdFromToken(bearerToken(req));
}

// ---------- ошибки Supabase ----------

function supabaseStatus(code) {
  if (code === "23505") return 409; // нарушение UNIQUE
  if (code === "42501") return 403; // RLS: недостаточно прав
  if (["23503", "23514", "22P02", "22007", "22001", "PGRST204"].includes(code)) {
    return 400; // FK / CHECK / тип / длина / неизвестная колонка
  }
  return 500;
}

function throwIfError(error, fallback = "Ошибка Supabase") {
  if (!error) return;
  const err = new Error(error.message || fallback);
  err.status = supabaseStatus(error.code);
  err.code = error.code;
  err.details = error.details;
  err.hint = error.hint;
  // Сообщение Supabase полезно в ответе API (например, нарушение RLS).
  err.expose = true;
  throw err;
}

// ---------- универсальный CRUD-роутер поверх Supabase ----------

function createCrudRouter({ table, fields, label, select = "*", map = (row) => row }) {
  const router = express.Router();

  router.get(
    "/",
    asyncHandler(async (_req, res) => {
      const { data, error } = await supabase_itog
        .from(table)
        .select(select)
        .order("id");
      throwIfError(error, `Не удалось получить список (${table})`);
      res.json((data ?? []).map(map));
    })
  );

  router.get(
    "/:id",
    asyncHandler(async (req, res) => {
      const id = parseId(req);
      const { data, error } = await supabase_itog
        .from(table)
        .select(select)
        .eq("id", id)
        .maybeSingle();
      throwIfError(error, `Не удалось получить запись (${table})`);
      if (!data) throw new HttpError(404, `${label}: запись с id=${id} не найдена`);
      res.json(map(data));
    })
  );

  router.post(
    "/",
    asyncHandler(async (req, res) => {
      const payload = payloadFromBody(req.body, fields);
      const userId = insertUser(req);
      if (userId) payload.user_id = userId;

      const { data, error } = await getDb(req)
        .from(table)
        .insert([payload])
        .select(select);
      throwIfError(error, `Не удалось добавить запись (${table})`);
      res.status(201).json(map(data?.[0] ?? payload));
    })
  );

  router.put(
    "/:id",
    asyncHandler(async (req, res) => {
      const id = parseId(req);
      const payload = payloadFromBody(req.body, fields);

      const { data, error } = await getDb(req)
        .from(table)
        .update(payload)
        .eq("id", id)
        .select(select);
      throwIfError(error, `Не удалось изменить запись (${table})`);
      if (!data?.length) {
        throw new HttpError(404, `${label}: запись с id=${id} не найдена`);
      }
      res.json(map(data[0]));
    })
  );

  router.delete(
    "/:id",
    asyncHandler(async (req, res) => {
      const id = parseId(req);

      const { data, error } = await getDb(req)
        .from(table)
        .delete()
        .eq("id", id)
        .select(select);
      throwIfError(error, `Не удалось удалить запись (${table})`);
      if (!data?.length) {
        throw new HttpError(404, `${label}: запись с id=${id} не найдена`);
      }
      res.json(map(data[0]));
    })
  );

  return router;
}

// ---------- объект 1: игры ----------

const gamesRouter = createCrudRouter({
  table: "games",
  fields: GAME_FIELDS,
  label: "Игра",
});

// ---------- объект 2: услуги ----------

const servicesRouter = createCrudRouter({
  table: "services",
  fields: SERVICE_FIELDS,
  label: "Услуга",
});

// ---------- бонус: связка игр и услуг ----------

// Вложенный select заменяет JOIN и возвращает названия игры и услуги.
const GAME_SERVICE_SELECT =
  "id,game_id,games(title),service_id,services(title),session_time,room";

function mapGameService(row) {
  return {
    id: row.id,
    game_id: row.game_id,
    game_title: row.games?.title ?? null,
    service_id: row.service_id,
    service_title: row.services?.title ?? null,
    session_time: row.session_time,
    room: row.room,
  };
}

const gameServicesRouter = createCrudRouter({
  table: "game_services",
  fields: GAME_SERVICE_FIELDS,
  label: "Связка",
  select: GAME_SERVICE_SELECT,
  map: mapGameService,
});

// ---------- подключение маршрутов ----------

// Одинаковые адреса доступны и с префиксом /api, и без него:
// vite проксирует /api, а напрямую можно обращаться и к /games и т.д.
for (const path of ["/games", "/api/games"]) app.use(path, gamesRouter);
for (const path of ["/services", "/api/services"]) app.use(path, servicesRouter);
for (const path of ["/game-services", "/api/game-services"]) {
  app.use(path, gameServicesRouter);
}

app.get("/", (_req, res) => {
  res.json({
    message: "API GameZone работает",
    routes: ["/games", "/services", "/game-services"],
  });
});

app.use((_req, res) => {
  res.status(404).json({ error: "Маршрут не найден" });
});

app.use((err, _req, res, _next) => {
  const status = err.status || 500;
  if (status >= 500) console.error(err);
  res.status(status).json({
    // Ошибки Supabase помечены expose: их сообщение полезно пользователю.
    error:
      status >= 500 && !err.expose ? "Внутренняя ошибка сервера" : err.message,
  });
});

// ---------- запуск ----------

if (!supabase_itog) {
  console.error(
    "Не заданы SUPABASE_URL_ITOG и SUPABASE_PUBLISHABLE_KEY_ITOG в .env — сервер GameZone не может подключиться к Supabase."
  );
  process.exit(1);
}

app.listen(PORT, () => {
  console.log(`Сервер GameZone запущен на http://localhost:${PORT}`);
});
