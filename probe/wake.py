"""Limits and resets through the adapter, while devices quiet for over a minute wake at that moment."""
import collections, http.client, http.server, json, pathlib, random, secrets, subprocess, sys, threading, time
from server import JELLYFIN_10, JELLYFIN_12, Server, started

KIND, BINARY, LIMITS, RESETS = sys.argv[1], sys.argv[2], int(sys.argv[3]), int(sys.argv[4])
IMAGE = {"10.11.11": JELLYFIN_10, "12.4": JELLYFIN_12}[KIND]
CONFIG, KEY, server, count = pathlib.Path("/tmp/wake"), secrets.token_urlsafe(32), Server("jellyfin"), collections.Counter()
CONFIG.mkdir()
writes, BATCH, MOVES = collections.Counter(), 60, {"InvalidLoginAttemptCount"}


class Counting(http.server.BaseHTTPRequestHandler):
    """Hands every request on, and counts the writes of each account's policy."""

    protocol_version = "HTTP/1.1"

    def handed(self):
        body = self.rfile.read(int(self.headers.get("Content-Length") or 0))
        if self.command == "POST" and self.path.endswith("/Policy"):
            writes[self.path.split("/")[2].replace("-", "").lower()] += 1
        line = http.client.HTTPConnection("127.0.0.1", 18096, timeout=60)
        kept = {key: value for key, value in self.headers.items() if key.lower() not in ("connection", "accept-encoding")}
        line.request(self.command, self.path, body or None, kept)
        got = line.getresponse()
        text = got.read()
        self.send_response(got.status)
        for key, value in got.getheaders():
            if key.lower() not in ("transfer-encoding", "connection", "content-length"):
                self.send_header(key, value)
        if got.status != 204:
            self.send_header("Content-Length", str(len(text)))
        self.end_headers()
        self.wfile.write(text)
        line.close()

    do_GET = do_POST = do_DELETE = handed

    def log_message(self, *_):
        pass


def word():
    return secrets.token_urlsafe(24)


def asked(call, **body):
    line = http.client.HTTPConnection("127.0.0.1", 18080, timeout=120)
    line.request("POST", f"/lemonfiber/identity.source/v1/{call}", json.dumps(body), {"Authorization": f"Bearer {KEY}", "Content-Type": "application/json", "Accept": "application/json"})
    got = line.getresponse()
    text = got.read().decode()
    line.close()
    return got.status, text


def policy(who):
    for _ in range(5):
        held = server.user(who)
        if isinstance(held, dict) and "Policy" in held:
            return held["Policy"]
        time.sleep(0.5)
    return {}


def people(label, many):
    made = []
    for n in range(many):
        name, old = f"{label}-{n}", word()
        who = server.made(name, old)
        made.append((name, who, old, [(server.signed(name, old, f"{name}-{one}")[1], f"{name}-{one}") for one in range(4)]))
    time.sleep(75)
    return made


def woken(what, sessions, doing):
    """Four devices and `doing` within 0.03 s of one another; what `doing` answered."""
    start = threading.Barrier(5)

    def active(token, device):
        start.wait()
        time.sleep(random.uniform(0, 0.03))
        status = server.call("/Sessions/Capabilities/Full", "POST", {}, token=token, device=device)[0]
        count[f"{what}: activity answered {status}"] += 1

    going = [threading.Thread(target=active, args=one) for one in sessions]
    for one in going:
        one.start()
    start.wait()
    time.sleep(random.uniform(0, 0.03))
    answer = doing()
    for one in going:
        one.join()
    return answer


started(IMAGE)
version, first = server.answers()["Version"], word()
server.first_run("owner", first)
owner = next(one["Id"] for one in server.call("/Users", token=server.key)[1] if one["Name"] == "owner")
if not server.signed("owner", first)[1]:
    server.word(owner, first)
threading.Thread(target=http.server.ThreadingHTTPServer(("127.0.0.1", 18097), Counting).serve_forever, daemon=True).start()
(CONFIG / "lemonfiber.key").write_text(KEY)
(CONFIG / "upstream.json").write_text(json.dumps({"username": "owner", "password": first}))
log = open("/tmp/wake.log", "w")
adapter = subprocess.Popen([BINARY, "--listen", "127.0.0.1:18080", "--upstream", "http://127.0.0.1:18097", "--configuration", str(CONFIG)], stdout=log, stderr=log)
for _ in range(120):
    try:
        if asked("household")[0] == 200:
            break
    except OSError:
        pass
    time.sleep(0.5)
else:
    raise SystemExit("the adapter never answered\n" + open("/tmp/wake.log").read())

LIMIT = {"libraries": [], "age_limit": 12, "unrated": None}
WANTED = {"EnableAllFolders": False, "EnabledFolders": [], "MaxParentalRating": 12}
for way, many in (("limit, straight to the server", LIMITS), ("limit, through the adapter", LIMITS)):
    for batch in range(0, many, BATCH):
        for name, who, old, sessions in people(f"{'direct' if 'straight' in way else 'adapter'}{batch}", min(BATCH, many - batch)):
            before = policy(who)
            writes[who] = 0
            doing = (lambda: server.policy(who, **WANTED)) if "straight" in way else (lambda: asked("allow", id=who, allowed=LIMIT)[0])
            answer = woken(way, sessions, doing)
            for look, after in (("right after", 0), ("2 s later", 2)):
                time.sleep(after)
                now = policy(who)
                stands = all(now.get(key) == value for key, value in WANTED.items())
                other = [key for key in before if key not in WANTED and key not in MOVES and now.get(key) != before[key]]
                count[f"{way}: answered {answer}, {look}: {'stands' if stands else 'does NOT stand'}"] += 1
                count[f"{way}: {look}: something else changed"] += bool(other)
            count[f"{way}: accounts"] += 1
            if "adapter" in way:
                count[f"{way}: written {writes[who]} times"] += 1

way = "a member's reset, through the adapter"
for batch in range(0, RESETS, BATCH):
    for name, who, old, sessions in people(f"reset{batch}", min(BATCH, RESETS - batch)):
        before, new = policy(who), word()
        writes[who] = 0
        status, text = woken(way, sessions, lambda: asked("reset", id=who, password=new, owed=False))
        now = policy(who)
        alive = sum(server.call(f"/Users/{who}", token=token, device=device)[0] == 200 for token, device in sessions)
        opens = [bool(server.signed(name, one, "judge")[1]) for one in (old, new)]
        time.sleep(2)
        later = [bool(server.signed(name, one, "judge")[1]) for one in (old, new)]
        count[f"{way}: accounts"] += 1
        count[f"{way}: answered {status}, old opens {opens[0]}, new opens {opens[1]}, 2 s later {later}"] += 1
        count[f"{way}: a session of before still answers"] += alive > 0
        count[f"{way}: another setting changed"] += any(now.get(key) != before[key] for key in before if key not in MOVES)
        count[f"{way}: written {writes[who]} times"] += 1
        if status != 200 and count["shown"] < 4:
            count["shown"] += 1
            print("SEEN reset refused:", status, text[:240], flush=True)
adapter.terminate()
print(f"== {KIND} ({version})")
for what, how_many in sorted(count.items()):
    print(f"COUNT {how_many:7} {what}")
