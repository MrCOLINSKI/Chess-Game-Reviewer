// /api/room/ABCD -> websocket into that room's Durable Object (see relay/).
export async function onRequest({ request, env, params }) {
  const code = String(params.code || "").toUpperCase();
  if (!/^[A-Z0-9]{4,8}$/.test(code)) return new Response("bad code", { status: 400 });
  if (request.headers.get("Upgrade") !== "websocket") {
    return new Response("websocket only", { status: 426 });
  }
  const room = env.ROOMS.get(env.ROOMS.idFromName(code));
  return room.fetch(request);
}
