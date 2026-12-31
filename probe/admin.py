"""Replace the administrator's password through the adapter while those who hold the old one go on, and see which password opens the account."""
import collections, http.client, json, pathlib, secrets, subprocess, sys, threading, time
from server import EMBY, JELLYFIN_10, JELLYFIN_12, Server, started

KIND, BINARY, ROUNDS = sys.argv[1], sys.argv[2], int(sys.argv[3])
IMAGE, NATIVE = {"10.11.11": (JELLYFIN_10, "jellyfin"), "12.4": (JELLYFIN_12, "jellyfin"), "emby": (EMBY, "emby")}[KIND]
CONFIG, KEY, server, count, said_once = pathlib.Path("/tmp/admin"), secrets.token_urlsafe(32), Server(NATIVE), collections.Counter(), set()
CONFIG.mkdir()


def asked(call, **body):
    line = http.client.HTTPConnection("127.0.0.1", 18080, timeout=120)
    line.request("POST", f"/lemonfiber/identity.source/v1/{call}", json.dumps(body), {"Authorization": f"Bearer {KEY}", "Content-Type": "application/json", "Accept": "application/json"})
    got = line.getresponse()
    text = got.read().decode()
    line.close()
    return got.status, json.loads(text) if text.startswith(("{", "[")) else text


def written(word):
    at = CONFIG / "upstream.json.new"
    at.write_text(json.dumps({"username": "owner", "password": word}))
    at.rename(CONFIG / "upstream.json")


def held():
    return json.loads((CONFIG / "upstream.json").read_text())["password"]


def alive(who, token, device):
    return server.call(f"/Users/{who}", token=token, device=device)[0] == 200


class Going:
    """Those who go on while a password is changed."""

    def __init__(self, *doing):
        self.stop, self.tokens = threading.Event(), []
        self.all = [threading.Thread(target=self.on, args=(n, *one)) for n, one in enumerate(doing)]
        for one in self.all:
            one.start()
        time.sleep(0.3)

    def on(self, n, what, every):
        while not self.stop.is_set():
            what(self, f"going-{n}")
            self.stop.wait(every)

    def over(self):
        self.stop.set()
        for one in self.all:
            one.join()
        return self.tokens


def reads(going, device):
    count["reads of the adapter meanwhile"] += 1
    asked("household")


def signs_in(name, word_of):
    def one(going, device):
        word = word_of()
        count["sign-ins of others meanwhile"] += 1
        token = server.signed(name, word, device)[1]
        token and going.tokens.append((word, token, device))
    return one


def judged(what, name, who, old, new, answer, tokens):
    status, said = answer
    old_opens, new_opens = bool(server.signed(name, old, "judge")[1]), bool(server.signed(name, new, "judge")[1])
    lived = sum(alive(who, token, device) for word, token, device in tokens if word == old)
    count[f"{what}: asked for"] += 1
    count[f"{what}: the adapter says done"] += status == 200
    count[f"{what}: said done, and the OLD password opens"] += status == 200 and old_opens
    count[f"{what}: said done, and the new one does NOT"] += status == 200 and not new_opens
    count[f"{what}: not said done"] += status != 200
    count[f"{what}: not said done, and the new one opens"] += status != 200 and new_opens
    count[f"{what}: neither opens"] += not old_opens and not new_opens
    count[f"{what}: sessions of the old one still answering"] += lived
    if status != 200 and (what, str(said)[:60]) not in said_once:
        said_once.add((what, str(said)[:60]))
        print("SEEN not done:", what, status, str(said)[:300], flush=True)
    return new if new_opens else old


started(IMAGE)
version = server.answers()["Version"]
FIRST = secrets.token_urlsafe(24)
server.first_run("owner", FIRST)
owner = next(one["Id"] for one in server.call("/Users", token=server.key)[1] if one["Name"] == "owner")
if not server.signed("owner", FIRST)[1]:
    server.word(owner, FIRST)
(CONFIG / "lemonfiber.key").write_text(KEY)
written(FIRST)
log = open("/tmp/admin.log", "w")
adapter = subprocess.Popen([BINARY, "--listen", "127.0.0.1:18080", "--upstream", "http://127.0.0.1:18096", "--configuration", str(CONFIG)], stdout=log, stderr=log)
for _ in range(120):
    try:
        if asked("household")[0] == 200:
            break
    except OSError:
        pass
    time.sleep(0.5)
else:
    raise SystemExit("the adapter never answered\n" + open("/tmp/admin.log").read())

own = signs_in("owner", held)
ways = {
    "own administrator, nobody else": [],
    "own administrator, the adapter reads all the while": [(reads, 0)] * 3,
    "own administrator, and lemonfiber and the gate sign in every second": [(reads, 0)] * 2 + [(own, 1)] * 2,
    "own administrator, six sign in all the while": [(own, 0)] * 6,
}
for what, doing in ways.items():
    for n in range(ROUNDS):
        old, new = held(), secrets.token_urlsafe(24)
        going = Going(*doing)
        answer = asked("replace_admin_password", replacement=new)
        if answer[0] == 200:
            written(new)
        time.sleep(0.3)
        tokens = going.over()
        now = judged(what, "owner", owner, old, new, answer, tokens)
        if now != held():
            count[f"{what}: lemonfiber is left with a password that does not open"] += not server.signed("owner", held(), "judge")[1]
            written(now)

for n in range(max(ROUNDS // 2, 10)):
    name, old, new = f"second{n}", secrets.token_urlsafe(24), secrets.token_urlsafe(24)
    who = server.made(name, old)
    if server.policy(who, IsAdministrator=True) not in (200, 204):
        raise SystemExit("no second administrator is made")
    if n == 0:
        print("SEEN switching off one who administers:", server.call(f"/Users/{who}/Policy", "POST", {**server.user(who)["Policy"], "IsDisabled": True}, token=server.key), {k: server.user(who)["Policy"][k] for k in ("IsAdministrator", "IsDisabled")}, flush=True)
        server.policy(who, IsAdministrator=True, IsDisabled=False)
    going = Going(*[(signs_in(name, lambda: old), 0)] * 6)
    answer = asked("reset", id=who, password=new, owed=True)
    time.sleep(0.3)
    tokens = going.over()
    judged("another administrator, six sign in with the old one", name, who, old, new, answer, tokens)
    policy = server.user(who)["Policy"]
    count["another administrator, six sign in with the old one: administers afterwards"] += policy["IsAdministrator"]
    count["another administrator, six sign in with the old one: off afterwards"] += policy["IsDisabled"]

print(f"== {KIND} ({version})")
for what, how_many in sorted(count.items()):
    print(f"COUNT {how_many:7} {what}")
adapter.terminate()
