"""Pictures of every page, without starting the program: python windows/dev/shots.py FOLDER"""
import functools, http.server, subprocess, sys, tempfile, threading
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

HERE = Path(__file__).parent
CHROME = r"C:\Program Files\Google\Chrome\Application\chrome.exe"
SHOTS = [(s, "index.html", "1010,708") for s in ("talk", "broken", "light", "away", "empty", "add", "ask", "settings")]
SHOTS += [("ringing", "panel.html", "340,440"), ("broken", "panel.html", "340,440"), ("light", "panel.html", "340,340"), ("none", "panel.html", "340,140")]


class Pages(http.server.SimpleHTTPRequestHandler):
    extensions_map = {**http.server.SimpleHTTPRequestHandler.extensions_map, ".js": "text/javascript"}

    def do_GET(self):
        page = HERE.parent / "ui" / self.path.split("?")[0].strip("/")
        if self.path.startswith("/mock.js"):
            page = HERE / "mock.js"
        body = page.read_bytes() if page.is_file() else b""
        if page.suffix == ".html":
            body = body.replace(b"<script", b'<script src="mock.js"></script><script', 1)
        self.send_response(200 if body else 404)
        self.send_header("Content-Type", self.guess_type(str(page)))
        self.end_headers()
        self.wfile.write(body)

    def log_message(self, *_):
        pass


def shoot(shot):
    scene, page, size = shot
    target = out / f"{page.split('.')[0]}-{scene}.png"
    with tempfile.TemporaryDirectory(ignore_cleanup_errors=True) as profile:
        subprocess.run([CHROME, "--headless=new", "--disable-gpu", "--no-first-run", "--hide-scrollbars", "--lang=tr", "--accept-lang=tr",
            f"--user-data-dir={profile}", f"--window-size={size}", "--force-device-scale-factor=1.5", "--virtual-time-budget=3000",
            f"--screenshot={target}", f"http://127.0.0.1:{server.server_port}/{page}?scene={scene}"], capture_output=True, timeout=50)
    return target.name, target.exists()


out = Path(sys.argv[1]).absolute()
out.mkdir(parents=True, exist_ok=True)
http.server.ThreadingHTTPServer.request_queue_size = 100
server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Pages)
threading.Thread(target=server.serve_forever, daemon=True).start()
with ThreadPoolExecutor(3) as pool:
    print(*pool.map(shoot, SHOTS), sep="\n")
