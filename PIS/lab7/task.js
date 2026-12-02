// task.js — сервер варианта 04: спортивный клуб «Атлет» (ЛР7).
//
// Два независимых объекта:
//   trains   — тренировки (name, day, duration_min, level, max_participants, hall);
//   trainers — тренеры (name, specialty, experience_years, phone, rating, photo_url).
// Дополнительно — связывающая таблица trains_trainers (расписание) с двумя
// внешними ключами.
//
// Данные хранятся в облачной базе Supabase, поэтому pg и SQL-строк здесь
// больше нет: все операции идут через @supabase/supabase-js. Чтение
// выполняется анонимным клиентом, запись — клиентом от имени пользователя
// (Bearer-токен), чтобы RLS проверял auth.uid() = user_id.

import express from "express";
import cors from "cors";
import { supabase_task, forUserTask } from "./supabaseClient.js";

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

// Express 5 сам ловит отклонённые промисы, но обёртка делает код явным
// и сохраняет совместимость с прежними версиями Express.
const asyncHandler = (handler) => (req, res, next) =>
  Promise.resolve(handler(req, res, next)).catch(next);

// Поля описываем типом, чтобы одна проверка работала для всех таблиц.
const TRAIN_FIELDS = [
  { name: "name", type: "text" },
  { name: "day", type: "text" },
  { name: "duration_min", type: "int" },
  { name: "level", type: "text" },
  { name: "max_participants", type: "int" },
  { name: "hall", type: "text" },
];

const TRAINER_FIELDS = [
  { name: "name", type: "text" },
  { name: "specialty", type: "text" },
  { name: "experience_years", type: "int" },
  { name: "phone", type: "text" },
  { name: "rating", type: "int" },
  { name: "photo_url", type: "text" },
];

const SCHEDULE_FIELDS = [
  { name: "workout_id", type: "int" },
  { name: "trainer_id", type: "int" },
  { name: "time", type: "time" },
  { name: "room", type: "text" },
];

// Базовая таблица из ЛР6, которую ЛР7 переносит в облако (TODO 8-9).
const PRODUCT_FIELDS = [
  { name: "name", type: "text" },
  { name: "price", type: "decimal" },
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
  return (token && forUserTask(token)) || supabase_task;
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
      const { data, error } = await supabase_task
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
      const { data, error } = await supabase_task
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

// ---------- products: базовая таблица ЛР6 (/products) ----------

const productsRouter = createCrudRouter({
  table: "products",
  fields: PRODUCT_FIELDS,
  label: "Товар",
});

// ---------- ОБЪЕКТ 1: тренировки (/trains) ----------

const trainsRouter = createCrudRouter({
  table: "trains",
  fields: TRAIN_FIELDS,
  label: "Тренировка",
});

// ---------- ОБЪЕКТ 2: тренеры (/trainers) ----------

const trainersRouter = createCrudRouter({
  table: "trainers",
  fields: TRAINER_FIELDS,
  label: "Тренер",
});

// ---------- БОНУС: расписание (/schedule) ----------

// Вместо "голых" внешних ключей Supabase отдаёт связанные названия через
// вложенный select. Поля переименовываем так же, как в прежнем JOIN.
const SCHEDULE_SELECT =
  "id,workout_id,trains(name),trainer_id,trainers(name),time,room";

function mapSchedule(row) {
  return {
    id: row.id,
    workout_id: row.workout_id,
    workout_name: row.trains?.name ?? null,
    trainer_id: row.trainer_id,
    trainer_name: row.trainers?.name ?? null,
    time: row.time,
    room: row.room,
  };
}

const scheduleRouter = createCrudRouter({
  table: "trains_trainers",
  fields: SCHEDULE_FIELDS,
  label: "Запись расписания",
  select: SCHEDULE_SELECT,
  map: mapSchedule,
});

// ---------- подключение маршрутов ----------

// Одинаковые роутеры доступны и без префикса /api, и с ним —
// чтобы фронтенд на React мог использовать любой из этих адресов.
for (const path of ["/products", "/api/products"]) app.use(path, productsRouter);
for (const path of ["/trains", "/api/trains"]) app.use(path, trainsRouter);
for (const path of ["/trainers", "/api/trainers"]) app.use(path, trainersRouter);
for (const path of ["/schedule", "/api/schedule"]) app.use(path, scheduleRouter);

app.get("/", (_req, res) => {
  res.json({
    message: "Сервер спортивного клуба «Атлет» работает",
    routes: ["/products", "/trains", "/trainers", "/schedule"],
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

if (!supabase_task) {
  console.error(
    "Не заданы SUPABASE_URL_TASK и SUPABASE_PUBLISHABLE_KEY_TASK в .env — сервер не может подключиться к Supabase."
  );
  process.exit(1);
}

app.listen(PORT, () => {
  console.log(
    `Сервер спортивного клуба «Атлет» запущен на http://localhost:${PORT}`
  );
});
