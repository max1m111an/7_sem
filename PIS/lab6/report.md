# Лабораторная работа №6

PostgreSQL, Express и React. Вариант 04. Отчёт по проделанной работе.

В лабораторной работе изучено построение клиент-серверного приложения с хранением данных в `PostgreSQL`. Серверная часть выполнена на `Express` с пулом подключений `pg`, клиентская – на React и Vite. Вариант 04 относится к спортивному клубу «Атлет», а итоговое приложение использует собственную тему GameZone.

## Задание 1. Подготовка базы и тренировки (task.js)

В первом задании изучена настройка `Express`-сервера и подключение к `PostgreSQL` через пул `pg`. Файл `task.js` загружает `.env`, создаёт `Pool`, подключает `cors` и `express.json`, а функция `initDb` создаёт таблицы `trains`, `trainers` и `trains_trainers`. Для тренировок описаны поля `name`, `day`, `duration_min`, `level`, `max_participants` и `hall`.

Маршруты `trainsRouter` реализуют `GET`, `POST`, `PUT` и `DELETE`. Значения проходят через `valuesFromBody`: целые поля приводятся к числу, пустые строки отклоняются, а идентификатор из адреса проверяет `parseId`. В SQL используются только параметры `$1`, `$2`, ...; имена таблиц и колонок заданы константами файла.

На рис. 1 показан список тренировок и результат добавления записи.

На листинге 1 показано: настройка пула, создание таблиц, проверка полей и CRUD-маршруты для тренировок.

**Листинг 1 - Задание №1 (task.js)**

```js
// task.js — сервер варианта 04: спортивный клуб «Атлет»
//
// Два независимых объекта:
//   trains   — тренировки (name, day, duration_min, level, max_participants, hall);
//   trainers — тренеры (name, specialty, experience_years, phone, rating, photo_url).
// Дополнительно реализована связывающая таблица trains_trainers (расписание)
// с двумя внешними ключами и JOIN-запросами.
//
// Все обращения к PostgreSQL идут только через параметры $1, $2, ... —
// склейка строк в SQL не используется.

import express from "express";
import cors from "cors";
import pg from "pg";
import { existsSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";

// Загружаем .env из папки с task.js (Node 20.12+ / 21.7+).
// Переменные, уже заданные в окружении, имеют приоритет над файлом.
const envPath = resolve(dirname(fileURLToPath(import.meta.url)), ".env");
if (existsSync(envPath)) {
  process.loadEnvFile(envPath);
}

const { Pool } = pg;

const PORT = Number(process.env.PORT) || 3000;

const pool = new Pool({
  host: process.env.PGHOST || "localhost",
  port: Number(process.env.PGPORT) || 5432,
  database: process.env.PGDATABASE_TASK || "mydb",
  user: process.env.PGUSER || "postgres",
  password: process.env.PGPASSWORD || "",
});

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

const TRAIN_FIELDS = [
  "name",
  "day",
  "duration_min",
  "level",
  "max_participants",
  "hall",
];
const TRAINER_FIELDS = [
  "name",
  "specialty",
  "experience_years",
  "phone",
  "rating",
  "photo_url",
];
const SCHEDULE_FIELDS = ["workout_id", "trainer_id", "time", "room"];

const INT_FIELDS = new Set([
  "duration_min",
  "max_participants",
  "experience_years",
  "rating",
  "workout_id",
  "trainer_id",
]);

// Возвращает значения полей в том порядке, в каком они пойдут в $1, $2, ...
function valuesFromBody(body, fields) {
  // body: db obj, fields: string[]
  return fields.map((field) => {
    const raw = body?.[field];
    const value = INT_FIELDS.has(field) ? Number(raw) : String(raw ?? "").trim();

    if (INT_FIELDS.has(field) && !Number.isInteger(value)) {
      throw new HttpError(400, `Поле "${field}" должно быть целым числом`);
    }
    if (!INT_FIELDS.has(field) && !value) {
      throw new HttpError(400, `Поле "${field}" обязательно`);
    }

    return value;
  });
}

function parseId(req) {
  const id = Number(req.params.id);
  if (!Number.isInteger(id) || id <= 0) {
    throw new HttpError(400, "Некорректный id");
  }
  return id;
}

// ---------- создание таблиц ----------

async function initDb() {
  await pool.query(`
    CREATE TABLE IF NOT EXISTS trains (
     id SERIAL PRIMARY KEY,
     name varchar(255) NOT NULL,
     day varchar(255) NOT NULL,
     duration_min integer NOT NULL,
     level varchar(255) NOT NULL,
     max_participants integer NOT NULL,
     hall varchar(255) NOT NULL
    );
  `);

  await pool.query(`
    CREATE TABLE IF NOT EXISTS trainers (
      id SERIAL PRIMARY KEY,
      name VARCHAR(50) NOT NULL,
      specialty VARCHAR(50) NOT NULL,
      experience_years INTEGER NOT NULL,
      phone VARCHAR(20) NOT NULL,
      rating INTEGER NOT NULL,
      photo_url VARCHAR(255) NOT NULL,
      CONSTRAINT "phone-photo" UNIQUE (phone, photo_url)
    );
  `);

  await pool.query(`
    CREATE TABLE IF NOT EXISTS trains_trainers (
      id SERIAL PRIMARY KEY,
      workout_id INTEGER NOT NULL,
      trainer_id INTEGER NOT NULL,
      "time" time NOT NULL,
      room VARCHAR(255) NOT NULL,
      CONSTRAINT workout_id FOREIGN KEY (workout_id) REFERENCES trains(id),
      CONSTRAINT trainer_id FOREIGN KEY (trainer_id) REFERENCES trainers(id)
    );

  `);
}

// ---------- ОБЪЕКТ 1: тренировки (/trains) ----------

const trainsRouter = express.Router();

trainsRouter.get(
  "/",
  asyncHandler(async (_req, res) => {
    const { rows } = await pool.query("SELECT * FROM trains ORDER BY id");
    res.json(rows);
  })
);

trainsRouter.post(
  "/",
  asyncHandler(async (req, res) => {
    const values = valuesFromBody(req.body, TRAIN_FIELDS);
    const { rows } = await pool.query(
      `INSERT INTO trains (name, day, duration_min, level, max_participants, hall)
       VALUES ($1, $2, $3, $4, $5, $6)
       RETURNING *`,
      values
    );
    res.status(201).json(rows[0]);
  })
);

trainsRouter.put(
  "/:id",
  asyncHandler(async (req, res) => {
    const id = parseId(req);
    const values = valuesFromBody(req.body, TRAIN_FIELDS);
    const { rows } = await pool.query(
      `UPDATE trains
       SET name = $1, day = $2, duration_min = $3,
           level = $4, max_participants = $5, hall = $6
       WHERE id = $7
       RETURNING *`,
      [...values, id]
    );
    if (!rows[0]) throw new HttpError(404, `Тренировка с id=${id} не найдена`);
    res.json(rows[0]);
  })
);

trainsRouter.delete(
  "/:id",
  asyncHandler(async (req, res) => {
    const id = parseId(req);
    const { rows } = await pool.query(
      "DELETE FROM trains WHERE id = $1 RETURNING *",
      [id]
    );
    if (!rows[0]) throw new HttpError(404, `Тренировка с id=${id} не найдена`);
    res.json(rows[0]);
  })
);
```

Рисунок 1 - Результат выполнения программы task.js

Маршруты тренировок образуют полный цикл: `POST` добавляет строку, `PUT` изменяет её по `id`, `DELETE` удаляет, а `GET` возвращает актуальный список. Параметризованные запросы отделяют данные от текста SQL, поэтому кавычки и специальные символы в названии не ломают запрос.

Данные хранятся в `PostgreSQL`, поэтому после обновления страницы список остаётся прежним. Проверка обязательных полей и целых чисел не пропускает пустые и некорректные значения, а обработчик ошибок возвращает клиенту понятный статус и сообщение.

## Задание 2. Тренеры (task.js)

Второе задание добавляет независимый объект «Тренеры». Таблица `trainers` содержит `name`, `specialty`, `experience_years`, `phone`, `rating` и `photo_url`, а ограничение `UNIQUE` проверяет пару `phone` и `photo_url`. Своя таблица и свой роутер не связаны внешними ключами с тренировками.

Маршруты `trainersRouter` повторяют набор операций: список, добавление, изменение по `id` и удаление. Для отсутствующей записи возвращается `404`, для повторяющейся пары телефона и фото – `409`. Поля проверяются тем же общим механизмом, что и у тренировок.

На рис. 2 показан список тренеров и редактирование строки.

На листинге 2 показано: таблица тренеров и полный набор CRUD-маршрутов для независимого объекта.

**Листинг 2 - Задание №2 (task.js)**

```js
// ---------- ОБЪЕКТ 2: тренеры (/trainers) ----------

const trainersRouter = express.Router();

trainersRouter.get(
  "/",
  asyncHandler(async (_req, res) => {
    const { rows } = await pool.query("SELECT * FROM trainers ORDER BY id");
    res.json(rows);
  })
);

trainersRouter.post(
  "/",
  asyncHandler(async (req, res) => {
    const values = valuesFromBody(req.body, TRAINER_FIELDS);
    const { rows } = await pool.query(
      `INSERT INTO trainers
         (name, specialty, experience_years, phone, rating, photo_url)
       VALUES ($1, $2, $3, $4, $5, $6)
       RETURNING *`,
      values
    );
    res.status(201).json(rows[0]);
  })
);

trainersRouter.put(
  "/:id",
  asyncHandler(async (req, res) => {
    const id = parseId(req);
    const values = valuesFromBody(req.body, TRAINER_FIELDS);
    const { rows } = await pool.query(
      `UPDATE trainers
       SET name = $1, specialty = $2, experience_years = $3,
           phone = $4, rating = $5, photo_url = $6
       WHERE id = $7
       RETURNING *`,
      [...values, id]
    );
    if (!rows[0]) throw new HttpError(404, `Тренер с id=${id} не найден`);
    res.json(rows[0]);
  })
);

trainersRouter.delete(
  "/:id",
  asyncHandler(async (req, res) => {
    const id = parseId(req);
    const { rows } = await pool.query(
      "DELETE FROM trainers WHERE id = $1 RETURNING *",
      [id]
    );
    if (!rows[0]) throw new HttpError(404, `Тренер с id=${id} не найден`);
    res.json(rows[0]);
  })
);
```

Рисунок 2 - Результат выполнения программы task.js

Объект «Тренеры» полностью независим от тренировок: добавление, изменение и удаление выполняются в своей таблице и не затрагивают расписание. Ограничение `UNIQUE` защищает от дублей, а проверка `id` не позволяет обратиться к несуществующей строке.

Редактирование получает строку по `id` и возвращает изменённую запись, поэтому интерфейс может сразу обновить таблицу без повторного чтения всей базы. Данные сохраняются после перезагрузки страницы, так как хранятся в `PostgreSQL`, а не в состоянии React.

## Задание 3. Расписание и запуск сервера (task.js)

Третье задание – бонусная связующая таблица `trains_trainers`. Она содержит `workout_id`, `trainer_id`, `time` и `room`, а внешние ключи ссылаются на `trains` и `trainers`. Одна запись означает, что конкретная тренировка связана с конкретным тренером.

Список расписания собирается запросом `SCHEDULE_SELECT` с двумя `JOIN`: вместо идентификаторов возвращаются читаемые названия тренировки и тренера. Маршруты расписания доступны по `/schedule` и `/api/schedule`, а после инициализации таблиц сервер начинает слушать порт из `.env`.

На рис. 3 показано расписание с названиями тренировки и тренера, временем и зоной.

На листинге 3 показано: связующая таблица, JOIN-запросы, CRUD-маршруты расписания, подключение роутеров и запуск сервера.

**Листинг 3 - Задание №3 (task.js)**

```js
// ---------- БОНУС: расписание (/schedule) ----------

// В списке вместо "голых" внешних ключей подставляем читаемые названия.
const SCHEDULE_SELECT = `
  SELECT tt.id,
         tt.workout_id,
         t.name AS workout_name,
         tt.trainer_id,
         tr.name AS trainer_name,
         tt."time" AS time,
         tt.room
  FROM trains_trainers AS tt
  JOIN trains AS t ON t.id = tt.workout_id
  JOIN trainers AS tr ON tr.id = tt.trainer_id
`;

const scheduleRouter = express.Router();

scheduleRouter.get(
  "/",
  asyncHandler(async (_req, res) => {
    const { rows } = await pool.query(`${SCHEDULE_SELECT} ORDER BY tt.id`);
    res.json(rows);
  })
);

scheduleRouter.get(
  "/:id",
  asyncHandler(async (req, res) => {
    const id = parseId(req);
    const { rows } = await pool.query(`${SCHEDULE_SELECT} WHERE tt.id = $1`, [id]);
    if (!rows[0]) throw new HttpError(404, `Запись расписания с id=${id} не найдена`);
    res.json(rows[0]);
  })
);

scheduleRouter.post(
  "/",
  asyncHandler(async (req, res) => {
    const [workout_id, trainer_id, time, room] = valuesFromBody(
      req.body,
      SCHEDULE_FIELDS
    );
    const { rows } = await pool.query(
      `INSERT INTO trains_trainers (workout_id, trainer_id, "time", room)
       VALUES ($1, $2, $3, $4)
       RETURNING *`,
      [workout_id, trainer_id, time, room]
    );
    res.status(201).json(rows[0]);
  })
);

scheduleRouter.put(
  "/:id",
  asyncHandler(async (req, res) => {
    const id = parseId(req);
    const [workout_id, trainer_id, time, room] = valuesFromBody(
      req.body,
      SCHEDULE_FIELDS
    );
    const { rows } = await pool.query(
      `UPDATE trains_trainers
       SET workout_id = $1, trainer_id = $2, "time" = $3, room = $4
       WHERE id = $5
       RETURNING *`,
      [workout_id, trainer_id, time, room, id]
    );
    if (!rows[0]) throw new HttpError(404, `Запись расписания с id=${id} не найдена`);
    res.json(rows[0]);
  })
);

scheduleRouter.delete(
  "/:id",
  asyncHandler(async (req, res) => {
    const id = parseId(req);
    const { rows } = await pool.query(
      "DELETE FROM trains_trainers WHERE id = $1 RETURNING *",
      [id]
    );
    if (!rows[0]) throw new HttpError(404, `Запись расписания с id=${id} не найдена`);
    res.json(rows[0]);
  })
);

// ---------- подключение маршрутов ----------

// Одинаковые роутеры доступны и без префикса /api, и с ним —
// чтобы фронтенд на React мог использовать любой из этих адресов.
for (const path of ["/trains", "/api/trains"]) app.use(path, trainsRouter);
for (const path of ["/trainers", "/api/trainers"]) app.use(path, trainersRouter);
for (const path of ["/schedule", "/api/schedule"]) app.use(path, scheduleRouter);

app.get("/", (_req, res) => {
  res.json({
    message: 'Сервер спортивного клуба «Атлет» работает',
    routes: ["/trains", "/trainers", "/schedule"],
  });
});

app.use((_req, res) => {
  res.status(404).json({ error: "Маршрут не найден" });
});

app.use((err, _req, res, _next) => {
  let status = err.status || 500;
  // типичные ошибки PostgreSQL: нарушение UNIQUE / FK / неверный тип
  if (!err.status && ["23505", "23503", "22P02", "22007"].includes(err.code)) {
    status = err.code === "23505" ? 409 : 400;
  }
  if (status === 500) console.error(err);
  res.status(status).json({
    error: status === 500 ? "Внутренняя ошибка сервера" : err.message,
  });
});

// ---------- запуск ----------

initDb()
  .then(() => {
    app.listen(PORT, () => {
      console.log(`Сервер запущен на http://localhost:${PORT}`);
    });
  })
  .catch((err) => {
    console.error("Ошибка инициализации базы данных:", err);
    process.exit(1);
  });
```

Рисунок 3 - Результат выполнения программы task.js

Связка показывает практическую пользу внешних ключей: расписание нельзя создать для несуществующей тренировки или тренера, а `JOIN` избавляет клиент от дополнительных запросов за названиями. Параметризованные условия `WHERE` и `VALUES` сохраняют безопасность при работе с пользовательскими данными.

После запуска сервер сначала создаёт недостающие таблицы, затем подключает маршруты и обработчик ошибок. Такой порядок позволяет запускать приложение на чистой базе и получать согласованные ответы при нарушении ограничений `PostgreSQL`.

## Итоговое задание

В итоговом задании тема GameZone реализована как связка `Express`-сервера и React-приложения. Файл `server.js` создаёт таблицы `games`, `services` и `game_services` и использует фабрику `createCrudRouter`, которая по описанию полей строит однотипные маршруты `GET`, `GET /:id`, `POST`, `PUT` и `DELETE`. Значения проверяются по типам `text`, `int`, `decimal`, `bool` и `time`.

Таблица `games` хранит название, жанр, цену, рейтинг, формат матча и признак хита; `services` – название, иконку, описание, цену, длительность и признак активности; `game_services` – внешние ключи игры и услуги, время сеанса и зону.

Клиент `task_itog.jsx` получает данные через `fetch` в хуке `useCrud`. Хук хранит список, состояние загрузки и ошибку, обновляет данные каждые пять секунд и повторяет запрос при возврате фокуса в окно. Компонент `EntityPage` выводит форму добавления, таблицу, инлайн-редактирование и кнопки удаления; для связки `game_services` выпадающие списки игр и услуг строятся по данным справочников, а список приходит с `JOIN`.

Маршруты `/games`, `/services` и `/game-services` открывают страницы управления, а `/` и `/about` остаются публичной частью сайта. В `main.jsx` приложение выбирается по режиму Vite: `task` загружает учебный `task.jsx`, `itog` – итоговый `task_itog.jsx`; `BrowserRouter` и `Suspense` подключены на верхнем уровне. На рис. 4 показана страница управления играми с формой, таблицей и действиями.

Учебный `task.jsx` относится к приложению ЛР5 и оставлен для режима `task`; CRUD-страницы ЛР6 реализованы в `task_itog.jsx`.

На листинге 4 показано: точка входа с выбором приложения по режиму Vite, `BrowserRouter` и ленивой загрузкой.

**Листинг 4 - Итоговое задание (main.jsx)**

```jsx
import { StrictMode, Suspense, lazy } from 'react'
import { createRoot } from 'react-dom/client'
import { BrowserRouter } from 'react-router-dom'

// Only the app selected by --mode is loaded, so the other app's CSS is
// never injected into the page. This lets `task` and `itog` run side by
// side without their global styles (body, header, h1, ...) overlaying.
const App = lazy(() =>
  import.meta.env.MODE === 'itog'
    ? import('./task_itog.jsx').then((m) => ({ default: m.App }))
    : import('./task.jsx').then((m) => ({ default: m.App })),
)

createRoot(document.getElementById('root')).render(
  <StrictMode>
    <BrowserRouter>
      <Suspense fallback={<div style={{ padding: 24 }}>Загрузка…</div>}>
        <App />
      </Suspense>
    </BrowserRouter>
  </StrictMode>,
)
```

На листинге 5 показано: Express-сервер GameZone с созданием таблиц, фабрикой CRUD-роутеров, проверкой типов и JOIN-запросами для связки.

**Листинг 5 - Итоговое задание (server.js)**

```js
// server.js — API итогового приложения GameZone (ЛР6).
//
// Два независимых объекта: games (каталог игр) и services (услуги клуба).
// Дополнительно — game_services (связка «игра входит в услугу») с двумя
// внешними ключами и JOIN-запросами.
//
// Настройки подключения — как заготовка в task.js: параметры PG берутся
// из .env, но имя базы для itog фиксированное (gamezone_db).
// Все запросы к PostgreSQL параметризованы: $1, $2, ...

import express from "express";
import cors from "cors";
import pg from "pg";
import { existsSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";

// Загружаем .env из папки с server.js (Node 20.12+ / 21.7+).
// Переменные, уже заданные в окружении, имеют приоритет над файлом.
const envPath = resolve(dirname(fileURLToPath(import.meta.url)), ".env");
if (existsSync(envPath)) {
  process.loadEnvFile(envPath);
}

const { Pool } = pg;

const PORT = Number(process.env.PORT) || 3000;

const pool = new Pool({
  host: process.env.PGHOST || "localhost",
  port: Number(process.env.PGPORT) || 5432,
  database: process.env.PGDATABASE_ITOG,
  user: process.env.PGUSER || "postgres",
  password: process.env.PGPASSWORD || "",
});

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

function valuesFromBody(body, fields) {
  return fields.map(({ name, type }) => parseValue(type, body?.[name], name));
}

function parseId(req) {
  const id = Number(req.params.id);
  if (!Number.isInteger(id) || id <= 0) {
    throw new HttpError(400, "Некорректный id");
  }
  return id;
}

// ---------- создание таблиц ----------

async function initDb() {
  await pool.query(`
    CREATE TABLE IF NOT EXISTS games (
      id SERIAL PRIMARY KEY,
      title VARCHAR(100) NOT NULL UNIQUE,
      genre VARCHAR(30) NOT NULL,
      price INTEGER NOT NULL CHECK (price >= 0),
      rating NUMERIC(3,1) NOT NULL CHECK (rating BETWEEN 0 AND 5),
      match_format VARCHAR(20) NOT NULL,
      is_hot BOOLEAN NOT NULL DEFAULT FALSE
    );
  `);

  await pool.query(`
    CREATE TABLE IF NOT EXISTS services (
      id SERIAL PRIMARY KEY,
      title VARCHAR(100) NOT NULL,
      icon VARCHAR(30) NOT NULL,
      description TEXT NOT NULL,
      price INTEGER NOT NULL CHECK (price >= 0),
      duration_min INTEGER NOT NULL,
      is_active BOOLEAN NOT NULL DEFAULT TRUE
    );
  `);

  await pool.query(`
    CREATE TABLE IF NOT EXISTS game_services (
      id SERIAL PRIMARY KEY,
      game_id INTEGER NOT NULL REFERENCES games(id) ON DELETE CASCADE,
      service_id INTEGER NOT NULL REFERENCES services(id) ON DELETE CASCADE,
      session_time TIME NOT NULL,
      room VARCHAR(100) NOT NULL
    );
  `);
}

// ---------- универсальный CRUD-роутер ----------
// Имена таблиц/колонок берутся только из констант этого файла,
// поэтому их подстановка в SQL безопасна. Значения идут через $1, $2, ...

function createCrudRouter({ table, fields, listSql, getSql }) {
  const router = express.Router();
  const names = fields.map((field) => field.name);
  const columns = names.join(", ");
  const placeholders = names.map((_, index) => `$${index + 1}`).join(", ");
  const assignments = names
    .map((name, index) => `${name} = $${index + 1}`)
    .join(", ");

  router.get(
    "/",
    asyncHandler(async (_req, res) => {
      const { rows } = await pool.query(listSql ?? `SELECT * FROM ${table} ORDER BY id`);
      res.json(rows);
    })
  );

  router.get(
    "/:id",
    asyncHandler(async (req, res) => {
      const id = parseId(req);
      const { rows } = await pool.query(
        getSql ?? `SELECT * FROM ${table} WHERE id = $1`,
        [id]
      );
      if (!rows[0]) throw new HttpError(404, `Запись с id=${id} не найдена`);
      res.json(rows[0]);
    })
  );

  router.post(
    "/",
    asyncHandler(async (req, res) => {
      const values = valuesFromBody(req.body, fields);
      const { rows } = await pool.query(
        `INSERT INTO ${table} (${columns}) VALUES (${placeholders}) RETURNING *`,
        values
      );
      res.status(201).json(rows[0]);
    })
  );

  router.put(
    "/:id",
    asyncHandler(async (req, res) => {
      const id = parseId(req);
      const values = valuesFromBody(req.body, fields);
      const { rows } = await pool.query(
        `UPDATE ${table} SET ${assignments} WHERE id = $${fields.length + 1} RETURNING *`,
        [...values, id]
      );
      if (!rows[0]) throw new HttpError(404, `Запись с id=${id} не найдена`);
      res.json(rows[0]);
    })
  );

  router.delete(
    "/:id",
    asyncHandler(async (req, res) => {
      const id = parseId(req);
      const { rows } = await pool.query(
        `DELETE FROM ${table} WHERE id = $1 RETURNING *`,
        [id]
      );
      if (!rows[0]) throw new HttpError(404, `Запись с id=${id} не найдена`);
      res.json(rows[0]);
    })
  );

  return router;
}

// ---------- объект 1: игры ----------

const gamesRouter = createCrudRouter({ table: "games", fields: GAME_FIELDS });

// ---------- объект 2: услуги ----------

const servicesRouter = createCrudRouter({ table: "services", fields: SERVICE_FIELDS });

// ---------- бонус: связка игр и услуг ----------

const GAME_SERVICE_SELECT = `
  SELECT gs.id,
         gs.game_id,
         g.title AS game_title,
         gs.service_id,
         s.title AS service_title,
         gs.session_time,
         gs.room
  FROM game_services AS gs
  JOIN games AS g ON g.id = gs.game_id
  JOIN services AS s ON s.id = gs.service_id
`;

const gameServicesRouter = createCrudRouter({
  table: "game_services",
  fields: GAME_SERVICE_FIELDS,
  listSql: `${GAME_SERVICE_SELECT} ORDER BY gs.id`,
  getSql: `${GAME_SERVICE_SELECT} WHERE gs.id = $1`,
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
  let status = err.status || 500;

  // типичные ошибки PostgreSQL: нарушение UNIQUE / FK / CHECK / неверный тип
  if (!err.status && ["23505", "23503", "23514", "22P02", "22007"].includes(err.code)) {
    status = err.code === "23505" ? 409 : 400;
  }
  if (status === 500) console.error(err);

  res.status(status).json({
    error: status === 500 ? "Внутренняя ошибка сервера" : err.message,
  });
});

// ---------- запуск ----------

initDb()
  .then(() => {
    app.listen(PORT, () => {
      console.log(`Сервер GameZone запущен на http://localhost:${PORT}`);
    });
  })
  .catch((err) => {
    console.error("Ошибка инициализации базы данных:", err);
    process.exit(1);
  });
```

На листинге 6 показано: React-приложение с API-клиентом, хуком `useCrud`, универсальной страницей `EntityPage`, формами и маршрутами управления данными.

**Листинг 6 - Итоговое задание (task_itog.jsx)**

```jsx
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { Link, Route, Routes, useLocation, useNavigate } from "react-router-dom";
import Header from "./components/Header.jsx";
import Hero from "./components/Hero.jsx";
import Features from "./components/Features.jsx";
import Catalog, { GENRES } from "./components/Catalog.jsx";
import Favorites from "./components/Favorites.jsx";
import Stats from "./components/Stats.jsx";
import Promo from "./components/Promo.jsx";
import Review from "./components/Review.jsx";
import Faq from "./components/Faq.jsx";
import RequestForm from "./components/RequestForm.jsx";
import Footer from "./components/Footer.jsx";
import Modal from "./components/Modal.jsx";
import AboutPage from "./components/AboutPage.jsx";
import Background from "./components/Background.jsx";
import ScrollUI from "./components/ScrollUI.jsx";
import Toasts from "./components/Toasts.jsx";
import Confetti from "./components/Confetti.jsx";
import Reveal from "./components/Reveal.jsx";
import useLocalStorage from "./hooks/useLocalStorage.js";
import "./task_itog.css";

const NAV_ITEMS = [
  { label: "Главная", target: "home", to: "/" },
  { label: "О нас", target: "about", to: "/about" },
  { label: "Услуги", target: "features", to: "/#features" },
  { label: "Игры", target: "catalog", to: "/#catalog" },
  { label: "Контакты", target: "contacts", to: "/#contacts" },
  { label: "Игры (БД)", target: "games", to: "/games" },
  { label: "Услуги (БД)", target: "services", to: "/services" },
  { label: "Связки (БД)", target: "game-services", to: "/game-services" },
];

const SCROLL_TOP = "top";

// Секции главной страницы, за которыми следит «scroll spy»
const SPY_TARGETS = ["home", "features", "catalog", "contacts"];

const KONAMI = [
  "ArrowUp", "ArrowUp", "ArrowDown", "ArrowDown",
  "ArrowLeft", "ArrowRight", "ArrowLeft", "ArrowRight", "KeyB", "KeyA",
];

const TOAST_MS = 3200;

// Как часто переспрашиваем API, чтобы подхватывать изменения в БД
// без ручного F5 (в том числе сделанные в pgAdmin/psql).
const REFRESH_MS = 5000;

// Время для связки выбираем из выпадающего списка с шагом 30 минут.
const TIME_OPTIONS = Array.from({ length: 48 }, (_, index) => {
  const hours = String(Math.floor(index / 2)).padStart(2, "0");
  const minutes = index % 2 === 0 ? "00" : "30";
  return { value: `${hours}:${minutes}`, label: `${hours}:${minutes}` };
});

// Зоны клуба — фиксированный перечень, а не свободный текст.
const ZONE_OPTIONS = ["Зона A", "Зона B", "Зона C", "VIP-зона"].map((zone) => ({
  value: zone,
  label: zone,
}));

// Иконки услуг — только те имена, которые реально есть в components/Icon.jsx.
const SERVICE_ICON_OPTIONS = [
  { value: "star", label: "★ Звезда" },
  { value: "bolt", label: "⚡ Молния" },
  { value: "heart", label: "♥ Сердце" },
  { value: "gamepad", label: "🎮 Геймпад" },
  { value: "trophy", label: "🏆 Кубок" },
  { value: "users", label: "👥 Люди" },
  { value: "clock", label: "🕐 Часы" },
  { value: "check", label: "✓ Галочка" },
  { value: "info", label: "ℹ Информация" },
  { value: "eye", label: "👁 Глаз" },
];

// ============================================================
// ДАННЫЕ С СЕРВЕРА (ЛР6): /api/games, /api/services,
// /api/game-services. Vite проксирует /api на Express (server.js).
// ============================================================

const API_BASE = import.meta.env.VITE_API_BASE || "/api";

async function api(path, options = {}) {
  const { headers, ...rest } = options;
  let response;

  try {
    response = await fetch(`${API_BASE}${path}`, {
      ...rest,
      headers: { "Content-Type": "application/json", ...headers },
    });
  } catch (err) {
    throw new Error(
      `Нет связи с API (${API_BASE}). Запустите "make server" (или "make all-itog"). ${err.message}`
    );
  }

  let data = null;
  try {
    data = await response.json();
  } catch {
    // сервер может вернуть пустое тело
  }

  if (!response.ok) {
    if (data?.error) throw new Error(data.error);
    if (response.status >= 500) {
      throw new Error(
        `API недоступен (HTTP ${response.status}). Запустите "make server" — сервер должен слушать порт 3000.`
      );
    }
    throw new Error(`Ошибка запроса: ${response.status}`);
  }
  return data;
}

function useCrud(path) {
  const [items, setItems] = useState([]);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState("");

  // silent=true — фоновое обновление: не показываем «Загрузка...»,
  // чтобы карточки и таблицы не мигали каждые 5 секунд.
  const refresh = useCallback(async (options = {}) => {
    const silent = options?.silent === true;
    if (!silent) setLoading(true);
    setError("");
    try {
      setItems(await api(path));
    } catch (err) {
      setError(err.message);
    } finally {
      if (!silent) setLoading(false);
    }
  }, [path]);

  useEffect(() => {
    refresh();

    const intervalId = setInterval(() => refresh({ silent: true }), REFRESH_MS);

    // Дополнительно обновляемся, когда пользователь возвращается во вкладку.
    function handleFocus() {
      refresh({ silent: true });
    }
    window.addEventListener("focus", handleFocus);

    return () => {
      clearInterval(intervalId);
      window.removeEventListener("focus", handleFocus);
    };
  }, [refresh]);

  async function create(values) {
    await api(path, { method: "POST", body: JSON.stringify(values) });
    await refresh();
  }

  async function update(id, values) {
    await api(`${path}/${id}`, { method: "PUT", body: JSON.stringify(values) });
    await refresh();
  }

  async function remove(id) {
    await api(`${path}/${id}`, { method: "DELETE" });
    await refresh();
  }

  return { items, loading, error, refresh, create, update, remove };
}

function toFormValues(item, fields) {
  return Object.fromEntries(
    fields.map(({ name, type }) => {
      const value = item?.[name];
      if (value === undefined || value === null) {
        return [name, type === "bool" ? false : ""];
      }
      if (type === "bool") return [name, Boolean(value)];
      if (type === "time") return [name, String(value).slice(0, 5)];
      return [name, String(value)];
    })
  );
}

function buildPayload(form, fields) {
  const payload = {};

  for (const field of fields) {
    const raw = form[field.name];

    if (field.type === "bool") {
      payload[field.name] = Boolean(raw);
      continue;
    }

    const text = String(raw ?? "").trim();
    if (!text) throw new Error(`Заполните поле «${field.label}»`);

    if (field.type === "time") {
      if (!/^([01]\d|2[0-3]):[0-5]\d$/.test(text)) {
        throw new Error(
          `Поле «${field.label}» должно быть временем в формате ЧЧ:ММ (00:00–23:59)`
        );
      }
      payload[field.name] = `${text}:00`;
      continue;
    }

    if (field.type === "int") {
      const number = Number(text);
      if (!Number.isInteger(number)) {
        throw new Error(`Поле «${field.label}» должно быть целым числом`);
      }
      payload[field.name] = number;
    } else if (field.type === "decimal") {
      const number = Number(text);
      if (!Number.isFinite(number)) {
        throw new Error(`Поле «${field.label}» должно быть числом`);
      }
      payload[field.name] = number;
    } else {
      payload[field.name] = text;
    }
  }

  return payload;
}

function FieldInput({ field, value, onChange }) {
  // Обычный select и время — оба выпадающих списка; время всегда 24-часовое.
  const options =
    field.type === "select"
      ? field.options
      : field.type === "time"
        ? TIME_OPTIONS
        : null;

  if (options) {
    return (
      <label className="admin-field">
        <span>{field.label}</span>
        <select
          value={value}
          onChange={(event) => onChange(field.name, event.target.value)}
          required
        >
          <option value="">Выберите...</option>
          {options.map((option) => (
            <option key={option.value} value={option.value}>
              {option.label}
            </option>
          ))}
        </select>
      </label>
    );
  }

  if (field.type === "bool") {
    return (
      <label className="admin-field admin-field--check">
        <input
          type="checkbox"
          checked={Boolean(value)}
          onChange={(event) => onChange(field.name, event.target.checked)}
        />
        <span>{field.label}</span>
      </label>
    );
  }

  if (field.type === "textarea") {
    return (
      <label className="admin-field">
        <span>{field.label}</span>
        <textarea
          rows={3}
          value={value ?? ""}
          onChange={(event) => onChange(field.name, event.target.value)}
          required
        />
      </label>
    );
  }

  const inputType =
    field.type === "int" || field.type === "decimal" ? "number" : "text";

  return (
    <label className="admin-field">
      <span>{field.label}</span>
      <input
        type={inputType}
        step={field.type === "decimal" ? "0.1" : undefined}
        value={value ?? ""}
        onChange={(event) => onChange(field.name, event.target.value)}
        required
      />
    </label>
  );
}

function EntityPage({ title, description, path, fields, empty, columns, hint }) {
  const { items, loading, error, refresh, create, update, remove } = useCrud(path);
  const [form, setForm] = useState(empty);
  const [editingId, setEditingId] = useState(null);
  const [editForm, setEditForm] = useState(empty);
  const [actionError, setActionError] = useState("");

  function fieldSetter(setter) {
    return (name, value) => setter((current) => ({ ...current, [name]: value }));
  }

  const changeForm = fieldSetter(setForm);
  const changeEditForm = fieldSetter(setEditForm);

  async function handleAdd(event) {
    event.preventDefault();
    setActionError("");
    try {
      await create(buildPayload(form, fields));
      setForm(empty);
    } catch (err) {
      setActionError(err.message);
    }
  }

  function startEdit(item) {
    setActionError("");
    setEditingId(item.id);
    setEditForm(toFormValues(item, fields));
  }

  async function handleSave(id) {
    setActionError("");
    try {
      await update(id, buildPayload(editForm, fields));
      setEditingId(null);
    } catch (err) {
      setActionError(err.message);
    }
  }

  async function handleDelete(id) {
    setActionError("");
    try {
      await remove(id);
      if (editingId === id) setEditingId(null);
    } catch (err) {
      setActionError(err.message);
    }
  }

  return (
    <div className="section-block admin-page">
      <Reveal className="section-head">
        <span className="section-kicker">База данных</span>
        <h2>{title}</h2>
        <p>{description}</p>
      </Reveal>

      {hint && <p className="catalog-note">{hint}</p>}

      <section className="admin-card">
        <h3>Добавить запись</h3>
        <form className="admin-form" onSubmit={handleAdd}>
          {fields.map((field) => (
            <FieldInput
              key={field.name}
              field={field}
              value={form[field.name]}
              onChange={changeForm}
            />
          ))}
          <button type="submit" className="btn">
            Добавить
          </button>
        </form>
        {actionError && <p className="status-error">{actionError}</p>}
      </section>

      <section className="admin-card">
        <h3>Список</h3>
        {loading && <p className="catalog-note">Загрузка...</p>}
        {error && (
          <p className="status-error">
            {error}{" "}
            <button type="button" className="link-button" onClick={refresh}>
              Повторить
            </button>
          </p>
        )}
        {!loading && !error && items.length === 0 && (
          <p className="catalog-note">Записей пока нет.</p>
        )}

        {items.length > 0 && (
          <div className="admin-table-wrap">
            <table className="admin-table">
              <thead>
                <tr>
                  {columns.map((column) => (
                    <th key={column.name}>{column.label}</th>
                  ))}
                  <th>Действия</th>
                </tr>
              </thead>
              <tbody>
                {items.map((item) =>
                  editingId === item.id ? (
                    <tr key={item.id}>
                      {fields.map((field) => (
                        <td key={field.name}>
                          <FieldInput
                            field={field}
                            value={editForm[field.name]}
                            onChange={changeEditForm}
                          />
                        </td>
                      ))}
                      <td className="admin-actions">
                        <button
                          type="button"
                          className="btn btn--small"
                          onClick={() => handleSave(item.id)}
                        >
                          Сохранить
                        </button>
                        <button
                          type="button"
                          className="btn btn--small btn--ghost"
                          onClick={() => setEditingId(null)}
                        >
                          Отмена
                        </button>
                      </td>
                    </tr>
                  ) : (
                    <tr key={item.id}>
                      {columns.map((column) => (
                        <td key={column.name}>
                          {column.format
                            ? column.format(item[column.name])
                            : item[column.name]}
                        </td>
                      ))}
                      <td className="admin-actions">
                        <button
                          type="button"
                          className="btn btn--small btn--ghost"
                          onClick={() => startEdit(item)}
                        >
                          Изменить
                        </button>
                        <button
                          type="button"
                          className="btn btn--small btn--danger"
                          onClick={() => handleDelete(item.id)}
                        >
                          Удалить
                        </button>
                      </td>
                    </tr>
                  )
                )}
              </tbody>
            </table>
          </div>
        )}
      </section>
    </div>
  );
}

const GAME_ADMIN_FIELDS = [
  { name: "title", label: "Название" },
  {
    name: "genre",
    label: "Жанр",
    type: "select",
    options: GENRES.filter((genre) => genre.id !== "all").map((genre) => ({
      value: genre.id,
      label: genre.label,
    })),
  },
  { name: "price", label: "Цена, ₽/час", type: "int" },
  { name: "rating", label: "Рейтинг (0–5)", type: "decimal" },
  { name: "match_format", label: "Формат матча" },
  { name: "is_hot", label: "Хит", type: "bool" },
];

const EMPTY_GAME = {
  title: "",
  genre: "",
  price: "",
  rating: "",
  match_format: "",
  is_hot: false,
};

const GAME_COLUMNS = [
  { name: "title", label: "Название" },
  {
    name: "genre",
    label: "Жанр",
    format: (value) => GENRES.find((genre) => genre.id === value)?.label ?? value,
  },
  { name: "price", label: "Цена, ₽" },
  { name: "rating", label: "Рейтинг", format: (value) => Number(value).toFixed(1) },
  { name: "match_format", label: "Формат" },
  { name: "is_hot", label: "Хит", format: (value) => (value ? "Да" : "Нет") },
];

function GamesAdminPage() {
  return (
    <EntityPage
      title="Игры"
      description="Каталог игр хранится в PostgreSQL. Добавление, редактирование и удаление идут через API."
      path="/games"
      fields={GAME_ADMIN_FIELDS}
      empty={EMPTY_GAME}
      columns={GAME_COLUMNS}
    />
  );
}

const SERVICE_ADMIN_FIELDS = [
  { name: "title", label: "Название" },
  {
    name: "icon",
    label: "Иконка",
    type: "select",
    options: SERVICE_ICON_OPTIONS,
  },
  { name: "description", label: "Описание", type: "textarea" },
  { name: "price", label: "Цена, ₽", type: "int" },
  { name: "duration_min", label: "Длительность, мин", type: "int" },
  { name: "is_active", label: "Активна", type: "bool" },
];

const EMPTY_SERVICE = {
  title: "",
  icon: "",
  description: "",
  price: "",
  duration_min: "",
  is_active: true,
};

const SERVICE_COLUMNS = [
  { name: "title", label: "Название" },
  { name: "icon", label: "Иконка" },
  { name: "price", label: "Цена, ₽" },
  { name: "duration_min", label: "Мин." },
  { name: "is_active", label: "Активна", format: (value) => (value ? "Да" : "Нет") },
];

function ServicesAdminPage() {
  return (
    <EntityPage
      title="Услуги"
      description="Услуги — независимая таблица. На главной показываются только активные."
      path="/services"
      fields={SERVICE_ADMIN_FIELDS}
      empty={EMPTY_SERVICE}
      columns={SERVICE_COLUMNS}
    />
  );
}

const GAME_SERVICE_FIELDS = [
  { name: "game_id", label: "Игра", type: "select" },
  { name: "service_id", label: "Услуга", type: "select" },
  { name: "session_time", label: "Время", type: "time" },
  { name: "room", label: "Зона", type: "select", options: ZONE_OPTIONS },
];

const EMPTY_GAME_SERVICE = { game_id: "", service_id: "", session_time: "", room: "" };

const GAME_SERVICE_COLUMNS = [
  { name: "game_title", label: "Игра" },
  { name: "service_title", label: "Услуга" },
  {
    name: "session_time",
    label: "Время",
    format: (value) => (value ? String(value).slice(0, 5) : ""),
  },
  { name: "room", label: "Зона" },
];

function GameServicesAdminPage() {
  const games = useCrud("/games");
  const services = useCrud("/services");

  if (games.loading || services.loading) {
    return (
      <div className="section-block admin-page">
        <p className="catalog-note">Загрузка игр и услуг...</p>
      </div>
    );
  }

  if (games.error || services.error) {
    return (
      <div className="section-block admin-page">
        <p className="status-error">
          Не удалось загрузить справочники: {games.error || services.error}
        </p>
      </div>
    );
  }

  const fields = GAME_SERVICE_FIELDS.map((field) => ({
    ...field,
    options:
      field.name === "game_id"
        ? games.items.map((item) => ({ value: String(item.id), label: item.title }))
        : field.name === "service_id"
          ? services.items.map((item) => ({ value: String(item.id), label: item.title }))
          : field.options ?? [],
  }));

  const hint =
    games.items.length === 0 || services.items.length === 0
      ? "Сначала добавьте хотя бы одну игру и одну услугу."
      : "";

  return (
    <EntityPage
      title="Связки игр и услуг"
      description="Связка игры и услуги: время и зона. Список приходит с сервера через JOIN."
      path="/game-services"
      fields={fields}
      empty={EMPTY_GAME_SERVICE}
      columns={GAME_SERVICE_COLUMNS}
      hint={hint}
    />
  );
}

function NotFoundPage() {
  return (
    <main className="page-enter">
      <section className="hero hero--compact">
        <div className="hero-glow" aria-hidden="true" />
        <h2 className="hero-title">
          404 — <span className="gradient-text">страница не найдена</span>
        </h2>
        <p>Похоже, такой страницы в GameZone нет.</p>
        <div className="hero-actions">
          <Link to="/" className="btn">
            Вернуться на главную
          </Link>
        </div>
      </section>
    </main>
  );
}

export function App() {
  const navigate = useNavigate();
  const location = useLocation();

  const [activeItem, setActiveItem] = useState(NAV_ITEMS[0].label);

  const [selectedFeatureIds, setSelectedFeatureIds] = useState([]);
  const [favorites, setFavorites] = useLocalStorage("gamezone-favorites", []);

  const [couponGranted, setCouponGranted] = useState(false);
  const [isModalOpen, setIsModalOpen] = useState(false);

  const [scrollRequest, setScrollRequest] = useState(null);
  const [toasts, setToasts] = useState([]);
  const [partyMode, setPartyMode] = useState(false);
  const [konamiBurst, setKonamiBurst] = useState(0);

  const toastId = useRef(0);
  const isAutoScrolling = useRef(false);
  const partyRef = useRef(false);

  // ---------- данные с сервера ----------
  const gamesCrud = useCrud("/games");
  const servicesCrud = useCrud("/services");

  // БД хранит match_format / is_hot, а карточки ждут format / hot.
  const games = useMemo(
    () =>
      gamesCrud.items.map((row) => ({
        id: row.id,
        title: row.title,
        genre: row.genre,
        price: Number(row.price),
        rating: Number(row.rating),
        format: row.match_format,
        hot: Boolean(row.is_hot),
      })),
    [gamesCrud.items]
  );

  const features = useMemo(
    () =>
      servicesCrud.items
        .filter((row) => row.is_active)
        .map((row) => ({
          id: String(row.id),
          icon: row.icon,
          title: row.title,
          text: row.description,
        })),
    [servicesCrud.items]
  );

  // ---------- уведомления ----------
  const dismissToast = useCallback((id) => {
    setToasts((prev) =>
      prev.map((toast) => (toast.id === id ? { ...toast, leaving: true } : toast))
    );
    setTimeout(() => {
      setToasts((prev) => prev.filter((toast) => toast.id !== id));
    }, 300);
  }, []);

  const notify = useCallback(
    (message, type = "info") => {
      toastId.current += 1;
      const id = toastId.current;
      setToasts((prev) => [...prev.slice(-3), { id, message, type }]);
      setTimeout(() => dismissToast(id), TOAST_MS);
    },
    [dismissToast]
  );

  // ---------- прокрутка ----------
  useEffect(() => {
    if (!scrollRequest) return undefined;

    isAutoScrolling.current = true;
    const timeoutId = setTimeout(() => {
      isAutoScrolling.current = false;
    }, 900);

    if (scrollRequest.target === SCROLL_TOP) {
      window.scrollTo({ top: 0, behavior: "smooth" });
    } else {
      document
        .getElementById(scrollRequest.target)
        ?.scrollIntoView({ behavior: "smooth", block: "start" });
    }

    return () => clearTimeout(timeoutId);
  }, [scrollRequest]);

  // Подсвечиваем пункт меню той секции, которая сейчас на экране
  useEffect(() => {
    if (location.pathname !== "/" || !("IntersectionObserver" in window)) return undefined;

    const observer = new IntersectionObserver(
      (entries) => {
        if (isAutoScrolling.current) return;
        const visible = entries
          .filter((entry) => entry.isIntersecting)
          .sort((a, b) => b.intersectionRatio - a.intersectionRatio)[0];
        if (!visible) return;
        const item = NAV_ITEMS.find((nav) => nav.target === visible.target.id);
        if (item) setActiveItem(item.label);
      },
      { rootMargin: "-35% 0px -55% 0px", threshold: [0, 0.25, 0.5] }
    );

    SPY_TARGETS.forEach((id) => {
      const node = document.getElementById(id);
      if (node) observer.observe(node);
    });

    return () => observer.disconnect();
  }, [location.pathname]);

  // Синхронизируем активный пункт меню с адресом (прямой заход,
  // кнопки браузера «назад/вперёд», переход по хэшу).
  useEffect(() => {
    const routeItem = NAV_ITEMS.find((nav) => nav.to === location.pathname);
    if (routeItem) {
      setActiveItem(routeItem.label);
      return;
    }

    if (location.pathname === "/") {
      const hash = location.hash.replace("#", "");
      const item = NAV_ITEMS.find((nav) => nav.target === hash);
      setActiveItem(item ? item.label : "Главная");
    }
  }, [location.pathname, location.hash]);

  // Если открыли адрес с хэшем (например, /#catalog), прокручиваем к секции.
  useEffect(() => {
    if (location.pathname !== "/" || !location.hash) return;
    const target = location.hash.replace("#", "");
    if (document.getElementById(target)) {
      setScrollRequest({ target });
    }
  }, [location.pathname, location.hash]);

  // ---------- пасхалка: код Konami ----------
  // Общая функция: вызывается и с клавиатуры, и по клику на стрелки в подвале
  const triggerSecret = useCallback(() => {
    setKonamiBurst((prev) => prev + 1);
    partyRef.current = !partyRef.current;
    setPartyMode(partyRef.current);
    notify(
      partyRef.current ? "🎉 Секретный режим вечеринки!" : "Режим вечеринки выключен",
      "info"
    );
  }, [notify]);

  useEffect(() => {
    // Последние нажатые клавиши — сравниваем их «хвост» с кодом
    let history = [];

    function handleKey(event) {
      // event.code — физическая клавиша, поэтому код работает и на русской раскладке
      if (event.repeat) return;
      history = [...history, event.code].slice(-KONAMI.length);

      if (history.join() === KONAMI.join()) {
        history = [];
        triggerSecret();
      }
    }

    window.addEventListener("keydown", handleKey);
    return () => window.removeEventListener("keydown", handleKey);
  }, [triggerSecret]);

  useEffect(() => {
    document.body.classList.toggle("party-mode", partyMode);
  }, [partyMode]);

  // Конфетти на весь экран после ввода кода — само исчезает через 4 секунды
  useEffect(() => {
    if (!konamiBurst) return undefined;
    const timeoutId = setTimeout(() => setKonamiBurst(0), 4000);
    return () => clearTimeout(timeoutId);
  }, [konamiBurst]);

  const requestScroll = useCallback((target) => {
    setScrollRequest({ target });
  }, []);

  // Ссылки в Header сами меняют маршрут через <Link>; здесь только
  // обновляем подсветку и прокручиваем: к секции — для хэшей,
  // к верху страницы — для обычных маршрутов (/games, /about и т.д.).
  const handleNavigate = useCallback(
    (item) => {
      setActiveItem(item.label);
      requestScroll(item.to.includes("#") ? item.target : SCROLL_TOP);
    },
    [requestScroll]
  );

  const handleShowAbout = useCallback(() => {
    setActiveItem("О нас");
    requestScroll(SCROLL_TOP);
    navigate("/about");
  }, [navigate, requestScroll]);

  const handleBackHome = useCallback(() => {
    setActiveItem("Главная");
    requestScroll(SCROLL_TOP);
    navigate("/");
  }, [navigate, requestScroll]);

  const goToSection = useCallback(
    (target) => {
      const item = NAV_ITEMS.find((nav) => nav.target === target);
      if (item) setActiveItem(item.label);

      if (location.pathname !== "/") {
        navigate(`/#${target}`);
        return;
      }

      requestScroll(target);
    },
    [location.pathname, navigate, requestScroll]
  );

  // Стабильные ссылки на секции: инлайн-стрелки в JSX ломали бы memo
  // у дочерних компонентов при каждом рендере App.
  const goToCatalog = useCallback(() => goToSection("catalog"), [goToSection]);
  const goToFavorites = useCallback(() => goToSection("favorites"), [goToSection]);
  const goToForm = useCallback(() => goToSection("contacts"), [goToSection]);

  // ---------- услуги и избранное ----------
  const handleSelectFeature = useCallback((id) => {
    setSelectedFeatureIds((prev) =>
      prev.includes(id) ? prev.filter((item) => item !== id) : [...prev, id]
    );
  }, []);

  const handleToggleFavorite = useCallback(
    (title) => {
      if (favorites.includes(title)) {
        setFavorites((prev) => prev.filter((item) => item !== title));
        notify(`«${title}» убрано из избранного`, "info");
      } else {
        setFavorites((prev) => (prev.includes(title) ? prev : [...prev, title]));
        notify(`«${title}» добавлено в избранное`, "fav");
      }
    },
    [favorites, notify, setFavorites]
  );

  const handleRemoveFavorite = useCallback(
    (title) => {
      setFavorites((prev) => prev.filter((item) => item !== title));
    },
    [setFavorites]
  );

  const handleClearFavorites = useCallback(() => {
    setFavorites([]);
    notify("Избранное очищено", "info");
  }, [notify, setFavorites]);

  // Подпись типа элемента в списке избранного (данные приходят с сервера)
  const favoriteKinds = useMemo(() => {
    const kinds = {};
    servicesCrud.items.forEach((service) => {
      kinds[service.title] = "услуга";
    });
    games.forEach((game) => {
      kinds[game.title] = "игра";
    });
    return kinds;
  }, [games, servicesCrud.items]);

  const handleRequestSuccess = useCallback(() => setCouponGranted(true), []);

  const openModal = useCallback(() => setIsModalOpen(true), []);
  const closeModal = useCallback(() => setIsModalOpen(false), []);

  return (
    <>
      <Background />
      <ScrollUI />

      <Header
        title="GameZone"
        navItems={NAV_ITEMS}
        activeItem={activeItem}
        onNavigate={handleNavigate}
        favoritesCount={favorites.length}
        onFavoritesClick={goToFavorites}
      />

      <Routes>
        <Route
          path="/"
          element={
            <main className="page-enter" key="home">
              <Hero
                onShowAbout={handleShowAbout}
                onOpenModal={openModal}
                onExplore={goToCatalog}
              />

              <Stats />

              <Features
                features={features}
                selectedIds={selectedFeatureIds}
                favorites={favorites}
                onSelect={handleSelectFeature}
                onToggleFavorite={handleToggleFavorite}
                loading={servicesCrud.loading}
                error={servicesCrud.error}
                onRetry={servicesCrud.refresh}
              />

              <Catalog
                games={games}
                favorites={favorites}
                onToggleFavorite={handleToggleFavorite}
                loading={gamesCrud.loading}
                error={gamesCrud.error}
                onRetry={gamesCrud.refresh}
              />

              <Favorites
                favorites={favorites}
                kinds={favoriteKinds}
                onRemove={handleRemoveFavorite}
                onClear={handleClearFavorites}
              />

              <Promo
                couponGranted={couponGranted}
                onOpenModal={openModal}
                onNotify={notify}
                onGoToForm={goToForm}
              />

              <Review />

              <Faq />

              <RequestForm
                onRequestSuccess={handleRequestSuccess}
                onNotify={notify}
              />
            </main>
          }
        />

        <Route
          path="/about"
          element={
            <AboutPage
              key="about"
              onBack={handleBackHome}
              onOpenModal={openModal}
            />
          }
        />

        <Route path="/games" element={<GamesAdminPage />} />
        <Route path="/services" element={<ServicesAdminPage />} />
        <Route path="/game-services" element={<GameServicesAdminPage />} />

        <Route path="*" element={<NotFoundPage />} />
      </Routes>

      <Footer onSecret={triggerSecret} />

      <Toasts toasts={toasts} onDismiss={dismissToast} />

      {konamiBurst > 0 && (
        <div className="confetti-screen" aria-hidden="true">
          <Confetti key={konamiBurst} count={140} />
        </div>
      )}

      <Modal
        isOpen={isModalOpen}
        title="Правила акции"
        onClose={closeModal}
      >
        <p>
          Оставьте заявку на главной странице, пока идёт таймер, и получите
          купон.
        </p>
        <ul className="modal-steps">
          <li>Заполните все поля формы заявки.</li>
          <li>Дождитесь сообщения об успешной отправке.</li>
          <li>Назовите купон при оформлении заказа.</li>
        </ul>
        <p>Одно нажатие на «Понятно» — и можно играть дальше.</p>
        <button type="button" className="btn" onClick={closeModal}>
          Понятно
        </button>
      </Modal>
    </>
  );
}

export default App;
```

На листинге 7 показано: ключевые стили страниц базы данных – переменные темы, кнопки, сообщения об ошибках, заголовки секций, карточки, поля формы, таблица и кнопки действий.

**Листинг 7 - Итоговое задание (task_itog.css)**

```css
:root {
    --cyan: #00e5ff;
    --pink: #ff2e88;
    --violet: #8b5cf6;
    --green: #4ade80;
    --yellow: #facc15;
    --red: #f87171;
    --bg: #0d1020;
    --panel: rgba(23, 27, 49, 0.72);
    --panel-solid: #171b31;
    --line: #2c3566;
    --text: #e8ecff;
    --muted: #a9b1d9;
    --ease-out: cubic-bezier(0.2, 0.7, 0.2, 1);
    --ease-spring: cubic-bezier(0.34, 1.56, 0.64, 1);
    --font-display: 'Russo One', 'Segoe UI', Tahoma, sans-serif;
    --font-body: 'Rubik', 'Segoe UI', Tahoma, sans-serif;
}

/* ... */

.btn {
    position: relative;
    display: inline-flex;
    align-items: center;
    justify-content: center;
    gap: 10px;
    width: 100%;
    margin-top: 6px;
    padding: 16px 24px;
    overflow: hidden;
    font-family: inherit;
    font-size: 17px;
    font-weight: 600;
    color: #0d1020;
    background-color: #00e5ff;
    border: none;
    border-radius: 10px;
    letter-spacing: 1px;
    text-transform: uppercase;
    cursor: pointer;
    isolation: isolate;
    transition: color 0.25s ease, background-color 0.25s ease,
                transform 0.25s ease, box-shadow 0.25s ease;
}

.btn:hover {
    color: #ffffff;
    background-color: #ff2e88;
    transform: translateY(-2px);
    box-shadow: 0 10px 26px rgba(255, 46, 136, 0.45);
}

#form-status {
    display: flex;

/* ... */

.status-error {
    color: #f87171;
}

/* ... */

.section-block {
    margin-bottom: 56px;
}

.section-head {
    margin-bottom: 28px;
    text-align: center;
}

.section-head p {
    margin: 0;
    color: var(--muted);
}

.section-kicker {
    display: inline-block;
    margin-bottom: 10px;
    padding: 4px 14px;
    font-size: 13px;
    font-weight: 600;
    color: var(--cyan);
    letter-spacing: 2px;
    text-transform: uppercase;
    background: rgba(0, 229, 255, 0.08);
    border: 1px solid rgba(0, 229, 255, 0.3);
    border-radius: 999px;
}


/* ... */

/* ===== ЛР6: страницы базы данных и статусы загрузки ===== */

.catalog-note {
    margin: 0 0 20px;
    color: var(--muted);
    text-align: center;
}

.link-button {
    padding: 0;
    color: var(--cyan);
    font-family: inherit;
    font-size: inherit;
    background: none;
    border: none;
    cursor: pointer;
    text-decoration: underline;
}

.admin-page {
    max-width: 1200px;
    margin: 0 auto;
    padding: 80px 24px 40px;
}

.admin-card {
    margin-bottom: 28px;
    padding: 24px;
    background: rgba(13, 16, 32, 0.82);
    border: 1px solid rgba(0, 229, 255, 0.22);
    border-radius: 16px;
    box-shadow: 0 12px 40px rgba(0, 0, 0, 0.35);
}

.admin-card h3 {
    margin: 0 0 20px;
    color: var(--cyan);
    letter-spacing: 2px;
    text-transform: uppercase;
}

.admin-form {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(220px, 1fr));
    gap: 16px;
    max-width: none;
    margin: 0;
}

.admin-form > .btn {
    grid-column: 1 / -1;
}

.admin-field {
    display: flex;
    flex-direction: column;
    gap: 8px;
    min-width: 0;
}

.admin-field > span {
    color: var(--muted);
    font-size: 13px;
}

.admin-field input,
.admin-field select,
.admin-field textarea {
    width: 100%;
    padding: 10px 12px;
    font-family: inherit;
    font-size: 15px;
    color: #e8ecff;
    background-color: #0d1020;
    border: 1px solid #2c3566;
    border-radius: 8px;
    outline: none;
    box-sizing: border-box;
}

.admin-field input,
.admin-field select {
    height: 42px;
}

.admin-field input:focus,
.admin-field select:focus,
.admin-field textarea:focus {
    border-color: var(--cyan);
    box-shadow: 0 0 0 3px rgba(0, 229, 255, 0.18);
}

.admin-field textarea {
    resize: vertical;
}

.admin-field--check {
    flex-direction: row;
    align-items: center;
    gap: 10px;
}

.admin-field--check input {
    width: 18px;
    height: 18px;
    accent-color: #ff2e88;
}

.admin-table-wrap {
    overflow-x: auto;
}

.admin-table {
    width: 100%;
    border-collapse: collapse;
    font-size: 14px;
}

.admin-table th,
.admin-table td {
    padding: 10px 12px;
    text-align: left;
    vertical-align: middle;
    border-bottom: 1px solid rgba(0, 229, 255, 0.12);
}

.admin-table th {
    color: var(--cyan);
    font-size: 12px;
    letter-spacing: 1px;
    text-transform: uppercase;
    white-space: nowrap;
}

.admin-table td {
    color: #e8ecff;
}

.admin-table tr:hover td {
    background: rgba(0, 229, 255, 0.04);
}

.admin-table .admin-field > span {
    display: none;
}

/* В строке таблицы все поля и кнопки одинаковой высоты —
   строка редактирования не распирает таблицу. */
.admin-table .admin-field input,
.admin-table .admin-field select {
    height: 34px;
    padding: 6px 10px;
    font-size: 13px;
}

.admin-table .admin-field--check input {
    width: 18px;
    height: 18px;
    padding: 0;
}

.admin-actions {
    display: flex;
    gap: 8px;
    white-space: nowrap;
}

.admin-actions .btn {
    width: auto;
    height: 34px;
    margin: 0;
    padding: 6px 12px;
    font-size: 12px;
    letter-spacing: 0.5px;
}

.btn--ghost {
    color: var(--cyan);
    background: transparent;
    border: 1px solid rgba(0, 229, 255, 0.45);
}

.btn--ghost:hover {
    color: #0d1020;
    background: var(--cyan);
}

.btn--danger {
    color: #fff;
    background: #b91c5c;
}

.btn--danger:hover {
    color: #fff;
    background: #ff2e88;
}

@media (max-width: 640px) {
    .admin-page {
        padding: 60px 14px 30px;
    }

    .admin-card {
        padding: 16px;
    }
}
```

Рисунок 4 - Результат выполнения программы server.js, task_itog.jsx, task_itog.css

Итоговое приложение объединяет два независимых объекта и связку в одном интерфейсе. Формы отправляют данные в API, таблица обновляется после каждой операции, а редактирование выполняется прямо в строке. Периодическое обновление и обновление при фокусе позволяют видеть изменения, сделанные в базе другими инструментами.

Все SQL-запросы остаются параметризованными, а имена таблиц и колонок формируются из описаний полей. Связка `game_services` использует внешние ключи с `ON DELETE CASCADE` и `JOIN`, поэтому в списке отображаются названия игры и услуги, а не только их идентификаторы. Данные сохраняются в `PostgreSQL` после перезагрузки страницы, а удаление и редактирование применяются к выбранной записи.

## Заключение

В лабораторной работе изучен полный цикл работы с данными: создание таблиц в `PostgreSQL`, подключение через пул `pg`, построение REST-маршрутов на `Express` и вывод данных в React-интерфейсе. Для двух независимых объектов реализованы добавление, чтение, изменение и удаление, а для связки – отдельная таблица с внешними ключами и `JOIN`-выборка.

Параметризованные запросы защищают SQL от подстановки пользовательского текста, проверка типов не пропускает некорректные значения, а единая фабрика CRUD-роутеров сокращает дублирование. Итоговое приложение показывает, как сервер и клиент обмениваются JSON, как React хранит состояние загрузки и ошибок и как изменения в базе отражаются в интерфейсе без ручной перезагрузки.
