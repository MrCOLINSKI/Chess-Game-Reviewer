"""Local static server for web/dist that serves .wasm with the right MIME type."""
import http.server, sys, os, functools

class H(http.server.SimpleHTTPRequestHandler):
    def log_message(self, *a):
        pass

H.extensions_map[".wasm"] = "application/wasm"
port = int(sys.argv[1]) if len(sys.argv) > 1 else 8080
root = sys.argv[2] if len(sys.argv) > 2 else os.path.join(os.path.dirname(__file__), "..", "web", "dist")
http.server.ThreadingHTTPServer(("127.0.0.1", port), functools.partial(H, directory=root)).serve_forever()
