// A room holds the latest game state and forwards every message to the other sockets.
// Messages are small JSON strings from the web app; "ping" is answered directly.
import { DurableObject } from "cloudflare:workers";

const MAX_SOCKETS = 6; // two players plus a few stale reconnects
const TTL_MS = 3 * 24 * 3600 * 1000;

export class Room extends DurableObject {
  async fetch(request) {
    if (request.headers.get("Upgrade") !== "websocket") {
      return new Response("websocket only", { status: 426 });
    }
    const open = this.ctx.getWebSockets();
    if (open.length >= MAX_SOCKETS) {
      try { open[0].close(4000, "replaced"); } catch (_) {}
    }
    const [client, server] = Object.values(new WebSocketPair());
    this.ctx.acceptWebSocket(server);
    const state = await this.ctx.storage.get("state");
    if (state) server.send(state);
    await this.ctx.storage.setAlarm(Date.now() + TTL_MS);
    this.presence();
    return new Response(null, { status: 101, webSocket: client });
  }

  async webSocketMessage(ws, msg) {
    if (typeof msg !== "string" || msg.length > 16384) return;
    if (msg === "ping") { ws.send("pong"); return; }
    let m;
    try { m = JSON.parse(msg); } catch (_) { return; }
    if (m.t === "state") await this.ctx.storage.put("state", msg);
    for (const o of this.ctx.getWebSockets()) {
      if (o !== ws) { try { o.send(msg); } catch (_) {} }
    }
  }

  webSocketClose(ws) { try { ws.close(); } catch (_) {} this.presence(ws); }
  webSocketError(ws) { this.presence(ws); }

  presence(gone) {
    const all = this.ctx.getWebSockets().filter((w) => w !== gone);
    const msg = JSON.stringify({ t: "peers", n: all.length });
    for (const o of all) { try { o.send(msg); } catch (_) {} }
  }

  async alarm() { await this.ctx.storage.deleteAll(); }
}

export default {
  fetch() { return new Response("not found", { status: 404 }); },
};
