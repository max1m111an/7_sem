import { createContext, useContext, useEffect, useState } from "react";
import { Link, NavLink, useNavigate } from "react-router-dom";
import { createClient } from "@supabase/supabase-js";

const url = import.meta.env.VITE_SUPABASE_URL;
const key = import.meta.env.VITE_SUPABASE_PUBLISHABLE_KEY;
const client = url && key ? createClient(url, key) : null;
const configMessage = "Укажите URL и публичный ключ проекта Supabase в файле .env и перезапустите Vite.";
const UserContext = createContext(null);

export function AuthProvider({ children }) {
  const [user, setUser] = useState(null);
  useEffect(() => {
    if (!client) return;
    // INITIAL_SESSION восстанавливает пользователя после обновления страницы.
    const { data } = client.auth.onAuthStateChange((_event, session) => {
      setUser(session?.user ?? null);
    });
    return () => data.subscription.unsubscribe();
  }, []);
  return <UserContext.Provider value={user}>{children}</UserContext.Provider>;
}

export function useUser() {
  return useContext(UserContext);
}

export async function writeOptions(method, values) {
  if (!client) throw new Error(configMessage);
  const { data, error } = await client.auth.getSession();
  if (error) throw error;
  if (!data.session) throw new Error("Войдите, чтобы изменить записи.");
  const { access_token, user } = data.session;
  return {
    method,
    headers: { Authorization: `Bearer ${access_token}` },
    body: method === "POST" ? JSON.stringify({ ...values, user_id: user.id }) : JSON.stringify(values),
  };
}

export function AccountMenu() {
  const user = useUser();
  const [error, setError] = useState("");
  async function logout() {
    try {
      const result = await client.auth.signOut();
      if (result.error) throw result.error;
      setError("");
    } catch (err) {
      setError(err.message);
    }
  }
  return <div className="account-menu">
    {user ? <>
      <span title={user.email}>{user.email}</span>
      <button type="button" onClick={logout}>Выйти</button>
    </> : <>
      <NavLink to="/login">Войти</NavLink>
      <NavLink to="/register">Регистрация</NavLink>
    </>}
    {error && <span role="alert">{error}</span>}
  </div>;
}

export function AuthPage({ register = false }) {
  const navigate = useNavigate();
  const [message, setMessage] = useState("");
  const [busy, setBusy] = useState(false);
  async function submit(event) {
    event.preventDefault();
    const form = new FormData(event.currentTarget);
    const credentials = { email: form.get("email").trim(), password: form.get("password") };
    setBusy(true);
    setMessage("");
    try {
      const result = register
        ? await client.auth.signUp(credentials)
        : await client.auth.signInWithPassword(credentials);
      if (result.error) throw result.error;
      if (result.data.session) navigate("/", { replace: true });
      else setMessage("Проверьте почту и подтвердите регистрацию, затем войдите.");
    } catch (err) {
      setMessage(err.message);
    } finally {
      setBusy(false);
    }
  }
  return <section className="auth-page admin-card">
    <h2>{register ? "Регистрация" : "Вход"}</h2>
    <form onSubmit={submit}>
      <label className="admin-field">Электронная почта
        <input type="email" name="email" autoComplete="email" required />
      </label>
      <label className="admin-field">Пароль
        <input type="password" name="password" autoComplete={register ? "new-password" : "current-password"} minLength={register ? 6 : undefined} required />
      </label>
      <button className="btn" disabled={busy || !client}>{register ? "Зарегистрироваться" : "Войти"}</button>
    </form>
    {(!client || message) && <p role="status">{message || configMessage}</p>}
    <Link to={register ? "/login" : "/register"}>{register ? "Перейти ко входу" : "Создать аккаунт"}</Link>
  </section>;
}
