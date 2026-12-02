-- Выполните в SQL Editor проекта ITOG.
BEGIN;
SET LOCAL search_path = public, pg_catalog;

CREATE TABLE IF NOT EXISTS games (
  id SERIAL PRIMARY KEY,
  title VARCHAR(100) NOT NULL UNIQUE,
  genre VARCHAR(30) NOT NULL,
  price INTEGER NOT NULL CHECK (price >= 0),
  rating NUMERIC(3,1) NOT NULL CHECK (rating BETWEEN 0 AND 5),
  match_format VARCHAR(20) NOT NULL,
  is_hot BOOLEAN NOT NULL DEFAULT FALSE
);

CREATE TABLE IF NOT EXISTS services (
  id SERIAL PRIMARY KEY,
  title VARCHAR(100) NOT NULL,
  icon VARCHAR(30) NOT NULL,
  description TEXT NOT NULL,
  price INTEGER NOT NULL CHECK (price >= 0),
  duration_min INTEGER NOT NULL,
  is_active BOOLEAN NOT NULL DEFAULT TRUE
);

CREATE TABLE IF NOT EXISTS game_services (
  id SERIAL PRIMARY KEY,
  game_id INTEGER NOT NULL REFERENCES games(id),
  service_id INTEGER NOT NULL REFERENCES services(id),
  session_time TIME NOT NULL,
  room VARCHAR(100) NOT NULL
);

-- Старые строки без известного автора остаются доступны только для чтения.
DO $policies$
DECLARE
  tbl text;
  seq_name text;
BEGIN
  FOREACH tbl IN ARRAY ARRAY['games', 'services', 'game_services'] LOOP
    EXECUTE format('ALTER TABLE public.%I ADD COLUMN IF NOT EXISTS user_id uuid REFERENCES auth.users(id)', tbl);
    EXECUTE format('ALTER TABLE public.%I ENABLE ROW LEVEL SECURITY', tbl);
    EXECUTE format('REVOKE ALL ON public.%I FROM PUBLIC, anon, authenticated', tbl);
    EXECUTE format('GRANT SELECT ON public.%I TO anon, authenticated', tbl);
    EXECUTE format('GRANT INSERT, UPDATE, DELETE ON public.%I TO authenticated', tbl);
    seq_name := pg_get_serial_sequence(format('public.%I', tbl), 'id');
    IF seq_name IS NOT NULL THEN
      EXECUTE format('GRANT USAGE ON SEQUENCE %s TO authenticated', seq_name);
    END IF;

    EXECUTE format('DROP POLICY IF EXISTS lab7_read ON public.%I', tbl);
    EXECUTE format('CREATE POLICY lab7_read ON public.%I FOR SELECT USING (true)', tbl);
    EXECUTE format('DROP POLICY IF EXISTS lab7_owner ON public.%I', tbl);
    EXECUTE format('CREATE POLICY lab7_owner ON public.%I TO authenticated USING (user_id = auth.uid()) WITH CHECK (user_id = auth.uid())', tbl);

    -- Ограничиваем запись владельцем также при наличии старых разрешающих политик.
    EXECUTE format('DROP POLICY IF EXISTS lab7_insert ON public.%I', tbl);
    EXECUTE format('CREATE POLICY lab7_insert ON public.%I AS RESTRICTIVE FOR INSERT WITH CHECK (user_id = auth.uid())', tbl);
    EXECUTE format('DROP POLICY IF EXISTS lab7_update ON public.%I', tbl);
    EXECUTE format('CREATE POLICY lab7_update ON public.%I AS RESTRICTIVE FOR UPDATE USING (user_id = auth.uid()) WITH CHECK (user_id = auth.uid())', tbl);
    EXECUTE format('DROP POLICY IF EXISTS lab7_delete ON public.%I', tbl);
    EXECUTE format('CREATE POLICY lab7_delete ON public.%I AS RESTRICTIVE FOR DELETE USING (user_id = auth.uid())', tbl);
  END LOOP;
END;
$policies$;
COMMIT;
