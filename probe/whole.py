"""Invitations and resets through lemonfiber itself, the decline service running, while others sign in without a password."""
import collections, http.client, json, os, pathlib, re, secrets, subprocess, sys, threading, time, urllib.parse

BINARY, LABEL, ROUNDS, CALLERS = sys.argv[1], sys.argv[2], int(sys.argv[3]), 6
ROOT = pathlib.Path("/tmp/whole")
CONFIG, MEDIA, count, hidden = ROOT / "config", ROOT / "media", collections.Counter(), []
MEDIA.mkdir(parents=True)


def fold(text):
    for one in hidden:
        text = text.replace(one, "<withheld>")
    return text


def ran(*args, show=True, fine=False):
    began = time.time()
    done = subprocess.run([BINARY, "--json", "--config-dir", str(CONFIG), "--data-dir", str(ROOT / "data"), *args], capture_output=True, text=True, stdin=subprocess.DEVNULL)
    said = [json.loads(line) for line in done.stdout.splitlines() if line.startswith("{")]
    last = said[-1] if said else {}
    data = last.get("data") if isinstance(last.get("data"), dict) else {}
    for key in ("link", "code", "join"):
        if isinstance(data.get(key), str) and data[key]:
            hidden.append(data[key])
    if show or done.returncode:
        print(f"$ lemonfiber {' '.join(args)} -> {done.returncode} in {time.time() - began:.1f}s {fold(json.dumps(last))[:700]} {fold(done.stderr)[-500:]}", flush=True)
    if done.returncode:
        print("SEEN the end of that answer:", fold(json.dumps(last))[-5000:], flush=True)
    if done.returncode and not fine:
        raise SystemExit("STOPPED at " + " ".join(args))
    return done.returncode, last, data


def under(said, key):
    if isinstance(said, dict):
        for name, value in said.items():
            if name == key:
                yield value
            yield from under(value, key)
    elif isinstance(said, list):
        for one in said:
            yield from under(one, key)


def agreed(*args):
    code, last, _ = ran(*args, fine=True)
    offer = next((one for key in ("offer", "agreement") for one in under(last, key) if isinstance(one, str)), None)
    if not offer:
        if code:
            raise SystemExit("STOPPED at " + " ".join(args))
        return
    approvals = sorted({one for many in under(last, "approvals") if isinstance(many, list) for one in many if isinstance(one, str)})
    ran(*args, "--offer", offer, *[part for one in approvals for part in ("--approve", one)])


def asked(at, path, method="GET", body=None, token=None, device="whole", form=False):
    host = urllib.parse.urlsplit(at)
    line = http.client.HTTPConnection(host.hostname, host.port or 80, timeout=60)
    said = f'MediaBrowser Client="whole", Device="{device}", DeviceId="{device}", Version="1"' + (f', Token="{token}"' if token else "")
    head = {"Content-Type": "application/x-www-form-urlencoded" if form else "application/json", "Authorization": said, "X-Emby-Authorization": said}
    data = urllib.parse.urlencode(body) if form else (json.dumps(body) if body is not None else None)
    try:
        line.request(method, path, data, head)
        got = line.getresponse()
        text = got.read().decode(errors="replace")
        return got.status, text
    except (OSError, http.client.HTTPException) as why:
        return 0, str(why)
    finally:
        line.close()


def signed(name, word, device="person"):
    status, text = asked(SERVER, "/Users/AuthenticateByName", "POST", {"Username": name, "Pw": word}, device=device)
    return json.loads(text)["AccessToken"] if status == 200 else None


def account(name):
    status, text = asked(SERVER, "/Users", token=owner_token())
    return next((one for one in json.loads(text) if one["Name"] == name), None) if status == 200 else None


OWNER = {}


def owner_token():
    if not OWNER.get("token") or asked(SERVER, "/System/Info", token=OWNER["token"], device="owner")[0] != 200:
        held = json.loads(next(p for p in CONFIG.rglob("upstream.json") if '"username"' in p.read_text() and SPEAKER in str(p)).read_text())
        hidden.append(held["password"])
        OWNER["token"] = signed(held["username"], held["password"], "owner")
    return OWNER["token"]


class Attack:
    """Callers signing in as `name` with no password until told to stop."""

    def __init__(self, name):
        self.stop, self.got, self.tries = threading.Event(), [], 0
        self.all = [threading.Thread(target=self.one, args=(name, n)) for n in range(CALLERS)]
        for one in self.all:
            one.start()
        time.sleep(0.1)

    def one(self, name, n):
        while not self.stop.is_set():
            self.tries += 1
            token = signed(name, "", f"caller-{name}-{n}")
            token and self.got.append(token)

    def over(self):
        self.stop.set()
        for one in self.all:
            one.join()
        count["sign-ins tried without a password"] += self.tries
        return self.got


def chosen(link, word):
    where = urllib.parse.urlsplit(link)
    at, path = f"{where.scheme}://{where.netloc}", where.path
    opened = asked(at, path)
    said = asked(at, path + "/password", "POST", {"password": word, "again": word}, form=True)
    title = re.search(r"<h1>(.*?)</h1>", said[1], re.S)
    return opened[0], said[0], title.group(1) if title else said[1][:80]


def way(what, name, command, code, attacked=True):
    """One way in: what the command came to, and whether the person then gets in with what they were given."""
    attack = Attack(name) if attacked else None
    began = time.time()
    status, last, data = ran(*command, *(["--code"] if code else []), show=count[f"{what}: asked for"] < 2, fine=True)
    count[f"{what}: asked for"] += 1
    if status:
        count[f"{what}: REFUSED"] += 1
        print("SEEN refused", what, name, fold(json.dumps(last))[:500], flush=True)
        attack and attack.over()
        return None
    held = account(name)
    off = held is None or held["Policy"]["IsDisabled"] or bool(held["Policy"].get("LockedOutDate"))
    count[f"{what}: account shut as the command ends"] += off
    if held and count[f"{what}: asked for"] <= 2:
        print("SEEN", what, name, {k: held["Policy"].get(k) for k in ("IsDisabled", "LoginAttemptsBeforeLockout", "InvalidLoginAttemptCount", "LockedOutDate")}, f"{time.time() - began:.1f}s", flush=True)
    word = secrets.token_urlsafe(18)
    hidden.append(word)
    if code:
        opened = bool(signed(name, data["code"]))
        count[f"{what}: the code refused"] += not opened
        if not opened:
            until = next((n for n in range(1, 40) if not time.sleep(1) and signed(name, data["code"])), None)
            count[f"{what}: the code refused for 40 s"] += until is None
            until and count.update({f"{what}: the code taken within {10 * (until // 10 + 1)} s": 1})
    else:
        said = chosen(data["link"], word)
        took = said[1] == 200 and bool(re.search(r"password|ready|set", said[2], re.I))
        if count[f"{what}: asked for"] <= 2:
            print("SEEN the page", said, flush=True)
        got = attack.over() if attack else []
        opens = bool(signed(name, word))
        count[f"{what}: their own password refused"] += not opens
        if not opens:
            now = account(name)
            print("SEEN own password refused", what, name, said, now and {k: now["Policy"].get(k) for k in ("IsDisabled", "LoginAttemptsBeforeLockout", "InvalidLoginAttemptCount", "LockedOutDate")}, flush=True)
    got = attack.over() if attack and code else (got if not code else [])
    count[f"{what}: accounts somebody got in to"] += bool(got)
    count[f"{what}: sessions left"] += sum(asked(SERVER, "/Users/Me", token=token)[0] == 200 for token in got)
    return word


def address(service):
    held = json.loads(subprocess.run(["docker", "inspect", f"lemonfiber-{service}-1"], capture_output=True, text=True, check=True).stdout)[0]
    return next(one["IPAddress"] for one in held["NetworkSettings"]["Networks"].values() if one["IPAddress"])


ran("setup", "--yes", "--protocols", "none", "--data-location", str(MEDIA), "--library", "docker", "--vpn", "false", "--household", "true", "--autostart", "false", fine=True)
gate = subprocess.run(["docker", "network", "inspect", "bridge", "-f", "{{(index .IPAM.Config 0).Gateway}}"], capture_output=True, text=True).stdout.strip() or "172.17.0.1"
agreed("settings", "set", f"lan-host={gate}")
ran("config", "set", "LAN_BIND", gate)
agreed("up", "library")
ran("seed")
SPEAKER = "jellyfin"
SERVER = f"http://{address('jellyfin')}:8096"
print("SEEN", LABEL, asked(SERVER, "/System/Info/Public"), flush=True)
print("SEEN the owner signs in:", bool(owner_token()), flush=True)

way("control, nobody trying: link", "quiet1", ("invite", "quiet1"), False, attacked=False)
way("control, nobody trying: code", "quiet2", ("invite", "quiet2"), True, attacked=False)
way("control, nobody trying: reset, link", "quiet1", ("reissue", "quiet1"), False, attacked=False)
way("control, nobody trying: reset, code", "quiet1", ("reissue", "quiet1"), True, attacked=False)
if any(value and ("refused" in key.lower()) for key, value in count.items()):
    print("COUNT", dict(count))
    raise SystemExit("THE CONTROL FAILS, so nothing is counted")
for n in range(ROUNDS):
    way("new account, link", f"link{n}", ("invite", f"link{n}"), False)
    way("new account, code", f"code{n}", ("invite", f"code{n}"), True)
for n in range(ROUNDS):
    for kind, code in (("link", False), ("code", True)):
        name = f"re{kind}{n}"
        if way("making ready", name, ("invite", name), False, attacked=False) is None:
            continue
        held = account(name)
        count[f"making ready: number {held['Policy'].get('LoginAttemptsBeforeLockout')} after the claim"] += 1
        way(f"reset, {kind}", name, ("reissue", name), code)

print(f"== {LABEL}")
for what, how_many in sorted(count.items()):
    print(f"COUNT {how_many:7} {what}")
