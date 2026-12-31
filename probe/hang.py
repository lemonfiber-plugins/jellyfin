"""Our own administrator's password replaced through the adapter while quiet devices of that account wake, at chosen moments."""
import collections, http.client, http.server, json, pathlib, random, secrets, subprocess, sys, threading, time
from concurrent.futures import ThreadPoolExecutor
from server import JELLYFIN_10, JELLYFIN_12, Server, docker, started

WITH, WITHOUT = sys.argv[1], sys.argv[2]
BEGAN, hung = time.time(), threading.Event()
server, count, slow = Server("jellyfin"), collections.Counter(), []
took = collections.defaultdict(list)
flat = lambda who: who.replace("-", "").lower()
heard = collections.defaultdict(list)


class Between(http.server.BaseHTTPRequestHandler):
    """Hands every request on, and calls whoever listens for an account's password changes and refused sign-ins."""

    protocol_version = "HTTP/1.1"

    def handed(self):
        body = self.rfile.read(int(self.headers.get("Content-Length") or 0))
        about = None
        if self.command == "POST" and self.path.endswith("/Password"):
            about = flat(self.path.split("/")[2]), "password"
        elif self.path.endswith("/Users/AuthenticateByName"):
            about = json.loads(body)["Username"], "sign-in"
        tells = list(heard[about[0]]) if about else []
        for tell in tells:
            tell(about[1], "asked", None)
        began = time.time()
        line = http.client.HTTPConnection("127.0.0.1", 18096, timeout=60)
        line.request(self.command, self.path, body or None, {key: value for key, value in self.headers.items() if key.lower() not in ("connection", "accept-encoding")})
        got = line.getresponse()
        text = got.read()
        if time.time() - began > 5:
            slow.append((self.command, self.path.split("?")[0][-28:], round(time.time() - began), got.status))
        for tell in tells:
            tell(about[1], "answered", got.status)
        self.send_response(got.status)
        for key, value in got.getheaders():
            if key.lower() not in ("transfer-encoding", "connection", "content-length"):
                self.send_header(key, value)
        if got.status != 204:
            self.send_header("Content-Length", str(len(text)))
        self.end_headers()
        try:
            self.wfile.write(text)
        except OSError:
            count["the adapter had stopped waiting"] += 1
        line.close()

    do_GET = do_POST = do_DELETE = handed

    def log_message(self, *_):
        pass


def word():
    return secrets.token_urlsafe(24)


def opens(name, one):
    for _ in range(4):
        status, token = server.signed(name, one, "judge")
        if status in (200, 401, 403):
            return bool(token)
        time.sleep(0.5)
    return None


class Ours:
    """One administrator, four quiet devices of it, and an adapter that holds it."""

    def __init__(self, name, port, binary):
        self.binary = binary
        self.name, self.old, self.new, self.port, self.key = name, word(), word(), port, word()
        self.who = server.made(name, self.old)
        assert server.policy(self.who, IsAdministrator=True) in (200, 204)
        self.sessions = [(server.signed(name, self.old, f"{name}-{one}")[1], f"{name}-{one}") for one in range(4)]
        self.config, self.sets, self.wakes, self.lock = pathlib.Path(f"/tmp/hold/{name}"), 0, [], threading.Lock()
        self.config.mkdir(parents=True)
        (self.config / "lemonfiber.key").write_text(self.key)
        self.written(self.old)

    def written(self, held):
        at = self.config / "upstream.json.new"
        at.write_text(json.dumps({"username": self.name, "password": held}))
        at.rename(self.config / "upstream.json")

    def asked(self, call, **body):
        line = http.client.HTTPConnection("127.0.0.1", self.port, timeout=120)
        line.request("POST", f"/lemonfiber/identity.source/v1/{call}", json.dumps(body), {"Authorization": f"Bearer {self.key}", "Content-Type": "application/json", "Accept": "application/json"})
        got = line.getresponse()
        text = got.read().decode()
        line.close()
        return got.status, text

    def __enter__(self):
        self.log = open(self.config / "log", "w")
        self.adapter = subprocess.Popen([self.binary, "--listen", f"127.0.0.1:{self.port}", "--upstream", "http://127.0.0.1:18097", "--configuration", str(self.config)], stdout=self.log, stderr=self.log)
        for _ in range(200):
            try:
                if self.asked("household")[0] == 200:
                    return self
            except OSError:
                pass
            time.sleep(0.2)
        raise SystemExit("the adapter never answered\n" + (self.config / "log").read_text())

    def __exit__(self, *_):
        self.adapter.terminate()
        self.adapter.wait()
        self.log.close()

    def wake(self, one, after):
        time.sleep(after)
        token, device = one
        status = server.call("/Sessions/Capabilities/Full", "POST", {}, token=token, device=device)[0]
        with self.lock:
            self.wakes.append((time.time(), status))

    def waking(self, spread):
        """Every device waking within `spread` seconds from now, going by themselves."""
        going = [threading.Thread(target=self.wake, args=(one, random.uniform(*spread))) for one in self.sessions]
        for one in going:
            one.start()
        return going


def judged(way, one, answer, done, later):
    old, new = opens(one.name, one.old), opens(one.name, one.new)
    count[f"{way}: {'said done' if answer[0] == 200 else 'NOT said done'}, {later}: old opens {old}, new opens {new}"] += 1
    return old, new


def replaced(way, one, after_answer=None):
    """Replace through the adapter, and write the new one down where it is done, as the core does."""
    began = time.time()
    answer = one.asked("replace_admin_password", replacement=one.new)
    done = time.time()
    took[way, answer[0]].append(done - began)
    if answer[0] == 200:
        one.written(one.new)
    count[f"{way}: accounts"] += 1
    if answer[0] != 200:
        with one.lock:
            print("SEEN not done:", way, answer[0], answer[1][:240], flush=True)
    return answer, done


def counted(way, one, done):
    count[f"{way}: the password set {one.sets} times"] += 1
    for at, status in one.wakes:
        count[f"{way}: device woke {'before' if at < done else 'after'} done, answered {status}"] += 1


def at_moment(way, moment):
    def go(one):
        going, seen = [], collections.Counter()

        def tell(what, when, status):
            with one.lock:
                seen[what, when] += 1
                nth = seen[what, when]
                if what == "password" and when == "asked":
                    one.sets += 1
                fire = {
                    "before the ending": what == "password" and when == "asked" and nth == 1,
                    "between ending and setting": what == "password" and when == "answered" and nth == 1,
                    "just after the proof": what == "sign-in" and when == "answered" and status == 401 and seen["proof", ""] == 0,
                }[moment]
                if fire and moment == "just after the proof":
                    seen["proof", ""] += 1
                if fire:
                    going.extend(one.waking((0, 0.03)))
            if fire:
                time.sleep(random.uniform(0, 0.03))

        with one:
            heard[flat(one.who)].append(tell)
            heard[one.name].append(tell)
            answer, done = replaced(way, one)
            for each in going:
                each.join()
            judged(way, one, answer, done, "right after")
            time.sleep(5)
            judged(way, one, answer, done, "5 s later")
            counted(way, one, done)
    return go


def at_random(way, first, last, look):
    """Devices wake at random between `first` and `last` seconds after the start or, for a `first` above none, after done."""
    def go(one):
        def tell(what, when, status):
            with one.lock:
                one.sets += what == "password" and when == "asked"

        with one:
            heard[flat(one.who)].append(tell)
            going = one.waking((0, last)) if not first else []
            answer, done = replaced(way, one)
            if first:
                going = one.waking((first, last))
            time.sleep(max(0, done + look - time.time()))
            for each in going:
                each.join()
            old, _ = judged(way, one, answer, done, f"{look} s later")
            counted(way, one, done)
            said = [line for line in (one.config / "log").read_text().splitlines() if "password" in line]
            count[f"{way}: the look a minute later said something"] += bool(said)
            for line in said[:1]:
                print("SEEN the adapter said:", line[:200], flush=True)
            if old:
                latest = max((at - done for at, status in one.wakes if status in (200, 204)), default=None)
                print("SEEN came back:", way, "latest wake taken, s after done:", latest, flush=True)
    return go


def by_itself(way):
    """The control: the account changes its own password in one step, as the released adapter does."""
    def go(one):
        token = server.signed(one.name, one.old, "control")[1]
        going = one.waking((0, 0.03))
        time.sleep(random.uniform(0, 0.03))
        status = server.call(f"/Users/{one.who}/Password", "POST", {"CurrentPw": one.old, "NewPw": one.new}, token=token, device="control")[0]
        for each in going:
            each.join()
        count[f"{way}: accounts"] += 1
        count[f"{way}: answered {status}, old opens {opens(one.name, one.old)}, new opens {opens(one.name, one.new)}"] += 1
    return go


TOOL = ["docker", "run", "--rm", "--pid", "container:server", "-v", "/tmp/diag:/tmp", "-v", "/tmp/tool:/tool", "mcr.microsoft.com/dotnet/sdk:9.0"]


def at():
    return f"{(time.time() - BEGAN) / 60:.1f} min"


def threads(tag):
    """What each thread of the server is doing, whole into a file and its likely waits into the log."""
    try:
        done = subprocess.run([*TOOL, "/tool/dotnet-stack", "report", "--process-id", "1"], capture_output=True, text=True, timeout=120)
        said = done.stdout + done.stderr
    except subprocess.TimeoutExpired:
        said = "the dump gave nothing within 120 s"
    pathlib.Path(f"/tmp/out/threads-{tag}.txt").write_text(said)
    pathlib.Path(f"/tmp/out/log-{tag}.txt").write_text(docker("logs", "--tail", "2000", "server"))
    print(f"SEEN {at()} threads dumped ({tag}): {said.count('Thread (')} threads, {len(said)} letters", flush=True)
    return said


ORDINARY = {"plain": ("/System/Info/Public", False), "who may sign in": ("/Users/Public", False), "every account": ("/Users", True), "titles": ("/Items?Recursive=true&Limit=1", True)}


class Watch:
    """Asks the server ordinary questions all along, as the rest of the house would."""

    def __init__(self, way):
        self.way, self.over, self.silent = way, threading.Event(), {}
        self.all = [threading.Thread(target=self.asks, args=one, daemon=True) for one in ORDINARY.items()]
        for one in self.all:
            one.start()

    def asks(self, what, how):
        path, keyed = how
        since = None
        while not self.over.is_set():
            began = time.time()
            status = server.call(path, token=server.key if keyed else None, timeout=10, device="house")[0]
            took["house: " + what, status].append(time.time() - began)
            if status == 200:
                if since:
                    print(f"SEEN {at()} {self.way} | {what} answers again after {time.time() - since:.0f} s", flush=True)
                since = None
                self.silent.pop(what, None)
            else:
                since = since or began
                self.silent[what] = since
                if time.time() - since > 45 and not hung.is_set():
                    hung.set()
                    print(f"SEEN {at()} {self.way} | SILENT: {what} without an answer for {time.time() - since:.0f} s; without one now: {sorted(self.silent)}", flush=True)
            time.sleep(1)


def ends(way, watch):
    """What the server is like after a series, how long it stays silent, and all that was counted."""
    if hung.is_set():
        for n in range(2):
            threads(f"{way}-{n}".replace(" ", "-").replace(",", ""))
            time.sleep(20)
        print("SEEN the server's log:", docker("logs", "--tail", "80", "server")[-9000:], flush=True)
        print("SEEN what it uses:", docker("stats", "--no-stream", "server"), flush=True)
        began = time.time()
        while watch.silent and time.time() - began < 1500:
            time.sleep(5)
        print(f"SEEN {at()} {way} | left alone for {time.time() - began:.0f} s, still without an answer: {sorted(watch.silent)}", flush=True)
    watch.over.set()
    for one in watch.all:
        one.join(30)
    for (which, answered), all_of in sorted(took.items()):
        print(f"TOOK {way} | {which} | answered {answered} | {len(all_of)} times, middle {sorted(all_of)[len(all_of) // 2]:.1f} s, slowest {max(all_of):.1f} s", flush=True)
    for what, how_many in sorted(count.items()):
        print(f"COUNT {how_many:7} {what}", flush=True)
    print(f"SEEN {at()} {way} | slow answers (over 5 s): {len(slow)}: {slow[:12]}", flush=True)
    took.clear(), count.clear(), slow.clear()


MOMENTS = ("before the ending", "between ending and setting", "just after the proof")
RUNS = [
    ("10.11.11, one at a time, OUR SEQUENCE", JELLYFIN_10, WITH, 1, 40, MOMENTS, True),
    ("10.11.11, one at a time, WITHOUT THE FIRST STEP", JELLYFIN_10, WITHOUT, 1, 40, MOMENTS, True),
    ("12.4, one at a time, OUR SEQUENCE", JELLYFIN_12, WITH, 1, 30, MOMENTS, True),
    ("10.11.11, twelve at once, OUR SEQUENCE", JELLYFIN_10, WITH, 12, 180, MOMENTS[1:], False),
    ("10.11.11, twelve at once, WITHOUT THE FIRST STEP", JELLYFIN_10, WITHOUT, 12, 180, MOMENTS[1:], False),
]
pathlib.Path("/tmp/out").mkdir(exist_ok=True)
threading.Thread(target=http.server.ThreadingHTTPServer(("127.0.0.1", 18097), Between).serve_forever, daemon=True).start()
for n, (label, image, binary, at_once, many, moments, random_too) in enumerate(RUNS):
    hows = [(f"wakes {moment}", lambda way, moment=moment: at_moment(way, moment)) for moment in moments]
    hows += [("wakes at random from the start to 10 s on", lambda way: at_random(way, 0, 10, 15))] if random_too else []
    hung.clear()
    started(image, "-v", "/tmp/diag:/tmp", "-e", "DOTNET_EnableDiagnostics=1")
    version = server.answers()["Version"]
    server.first_run("owner", word())
    if n in (0, 2):
        threads(f"healthy-{version}")
    everybody = [[Ours(f"r{n}s{m}-{one}", 19000 + one, binary) for one in range(many)] for m in range(len(hows))]
    time.sleep(75)
    watch = Watch(label)
    for (way, how), group in zip(hows, everybody):
        go = how(way)

        def guarded(one):
            if hung.is_set():
                count[f"{way}: not tried, the server was silent"] += 1
                return
            try:
                go(one)
            except (Exception, SystemExit) as why:
                count[f"{way}: the test itself broke: {type(why).__name__}"] += 1
                print("SEEN broke:", way, repr(why)[:300], flush=True)

        with ThreadPoolExecutor(at_once) as pool:
            for _ in pool.map(guarded, group):
                pass
        print(f"SEEN {at()} DONE {label} | {way} | not answering now: {sorted(watch.silent)}", flush=True)
    ends(label, watch)
    print(f"== {label} ({version})", flush=True)
