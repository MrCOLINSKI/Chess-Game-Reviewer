// Profiles: username + password accounts that keep course, opening and puzzle progress
// in sync across devices. Runs as a Cloudflare Pages Function, storing everything in the
// KV namespace bound as PROFILES (Pages project -> Settings -> Bindings).
//
// The password never reaches the server: the browser derives a 32-byte key from it with
// PBKDF2 (600k rounds, salted with the username) and sends that. The server keeps only
// SHA-256(random salt || key), so a leaked store can't be used to sign in.
//
// KV layout
//   user:<name>              {salt, hash, created}
//   progress:<name>          {rev, data, updated}   data: {localStorage key: value}
//   session:<sha256(token)>  <name>                 expires after 180 days
//   fail:<name>:<ip>         failed sign-ins from this address in the last 15 minutes
//                            (per address, so nobody can lock someone else out)
//   signup:<ip>              profiles created from this address in the last hour

const SESSION_TTL = 180 * 24 * 3600;
const MAX_FAILS = 10;
const MAX_SIGNUPS = 5;
const MAX_DATA = 64 * 1024;
const NAME = /^[a-z0-9_-]{3,24}$/;
const KEY = /^[0-9a-f]{64}$/;

const json = (body, status = 200) =>
  new Response(JSON.stringify(body), {
    status,
    headers: { "content-type": "application/json", "cache-control": "no-store" },
  });
const fail = (status, error) => json({ error }, status);

const hex = (buf) => [...new Uint8Array(buf)].map((b) => b.toString(16).padStart(2, "0")).join("");
const unhex = (s) => new Uint8Array(s.match(/../g).map((h) => parseInt(h, 16)));
const sha256 = async (bytes) => hex(await crypto.subtle.digest("SHA-256", bytes));
const random = (n) => hex(crypto.getRandomValues(new Uint8Array(n)));

async function hashKey(saltHex, keyHex) {
  const salt = unhex(saltHex);
  const key = unhex(keyHex);
  const both = new Uint8Array(salt.length + key.length);
  both.set(salt);
  both.set(key, salt.length);
  return sha256(both);
}

// Compares two equal-length hex strings without stopping at the first difference.
function same(a, b) {
  if (a.length !== b.length) return false;
  let d = 0;
  for (let i = 0; i < a.length; i++) d |= a.charCodeAt(i) ^ b.charCodeAt(i);
  return d === 0;
}

async function body(request) {
  try {
    const text = await request.text();
    if (text.length > MAX_DATA * 2) return null;
    return JSON.parse(text);
  } catch {
    return null;
  }
}

async function newSession(kv, name) {
  const token = random(32);
  await kv.put(`session:${await sha256(new TextEncoder().encode(token))}`, name, {
    expirationTtl: SESSION_TTL,
  });
  return token;
}

// The signed-in profile: [name, session id], or null.
async function auth(kv, request) {
  const m = /^Bearer ([0-9a-f]{64})$/.exec(request.headers.get("authorization") || "");
  if (!m) return null;
  const id = `session:${await sha256(new TextEncoder().encode(m[1]))}`;
  const name = await kv.get(id);
  // A deleted profile's other sessions stop working too.
  if (!name || !(await kv.get(`user:${name}`))) return null;
  return [name, id];
}

async function signup(kv, request) {
  const b = await body(request);
  const name = String(b?.name || "").toLowerCase();
  if (!NAME.test(name)) return fail(400, "name");
  if (!KEY.test(b?.key || "")) return fail(400, "key");
  const ip = request.headers.get("cf-connecting-ip") || "unknown";
  const made = parseInt((await kv.get(`signup:${ip}`)) || "0", 10);
  if (made >= MAX_SIGNUPS) return fail(429, "too_many");
  if (await kv.get(`user:${name}`)) return fail(409, "taken");
  const salt = random(16);
  await kv.put(
    `user:${name}`,
    JSON.stringify({ salt, hash: await hashKey(salt, b.key), created: Date.now() }),
  );
  await kv.put(`signup:${ip}`, String(made + 1), { expirationTtl: 3600 });
  return json({ name, token: await newSession(kv, name) });
}

async function login(kv, request) {
  const b = await body(request);
  const name = String(b?.name || "").toLowerCase();
  if (!NAME.test(name) || !KEY.test(b?.key || "")) return fail(401, "wrong");
  const failKey = `fail:${name}:${request.headers.get("cf-connecting-ip") || "unknown"}`;
  const fails = parseInt((await kv.get(failKey)) || "0", 10);
  if (fails >= MAX_FAILS) return fail(429, "locked");
  const user = JSON.parse((await kv.get(`user:${name}`)) || "null");
  if (!user || !same(await hashKey(user.salt, b.key), user.hash)) {
    await kv.put(failKey, String(fails + 1), { expirationTtl: 900 });
    return fail(401, "wrong");
  }
  return json({ name, token: await newSession(kv, name) });
}

async function progress(kv, request, name) {
  const key = `progress:${name}`;
  const stored = JSON.parse((await kv.get(key)) || '{"rev":0,"data":{}}');
  if (request.method === "GET") return json({ rev: stored.rev, data: stored.data });
  const b = await body(request);
  if (!b || typeof b.data !== "object" || b.data === null || Array.isArray(b.data)) {
    return fail(400, "data");
  }
  const data = {};
  for (const [k, v] of Object.entries(b.data)) {
    if (typeof k !== "string" || typeof v !== "string" || k.length > 32) return fail(400, "data");
    data[k] = v;
  }
  if (JSON.stringify(data).length > MAX_DATA) return fail(413, "too_big");
  // Changed elsewhere since this device last read it: it merges and tries again.
  if (b.rev !== stored.rev) return json({ rev: stored.rev, data: stored.data }, 409);
  const rev = stored.rev + 1;
  await kv.put(key, JSON.stringify({ rev, data, updated: Date.now() }));
  return json({ rev });
}

export async function onRequest({ request, env, params }) {
  const kv = env.PROFILES;
  if (!kv) return fail(503, "off");
  const route = (params.route || []).join("/");
  const method = request.method;
  // Bodies are JSON from this site only.
  if (method !== "GET" && method !== "HEAD") {
    const origin = request.headers.get("origin");
    if (origin && origin !== new URL(request.url).origin) return fail(403, "origin");
  }
  try {
    if (route === "account/signup" && method === "POST") return await signup(kv, request);
    if (route === "account/login" && method === "POST") return await login(kv, request);
    const who = await auth(kv, request);
    if (route === "account/logout" && method === "POST") {
      if (who) await kv.delete(who[1]);
      return json({});
    }
    if (!who) return fail(401, "signed_out");
    const [name, session] = who;
    if (route === "account" && method === "DELETE") {
      await kv.delete(`user:${name}`);
      await kv.delete(`progress:${name}`);
      await kv.delete(session);
      return json({});
    }
    if (route === "progress" && (method === "GET" || method === "PUT")) {
      return await progress(kv, request, name);
    }
    return fail(404, "not_found");
  } catch (e) {
    return fail(500, "server");
  }
}
