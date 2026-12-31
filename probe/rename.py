"""Make an account under a name nobody knows, close it, give it its password, then its real name, while others try to get in."""
import collections, http.client, json, secrets, sys, threading, time
from server import EMBY, JELLYFIN_10, JELLYFIN_12, Server, docker, started

KIND, ROUNDS = sys.argv[1], int(sys.argv[2])
IMAGE, NATIVE = {"10.11.11": (JELLYFIN_10, "jellyfin"), "12.4": (JELLYFIN_12, "jellyfin"), "emby": (EMBY, "emby")}[KIND]
OWNER, server, count, left = secrets.token_urlsafe(24), Server(NATIVE), collections.Counter(), []


def sign_in(line, name, word, device):
    said = f'{"MediaBrowser" if NATIVE == "jellyfin" else "Emby"} Client="race", Device="{device}", DeviceId="{device}", Version="1"'
    head = {"Content-Type": "application/json", "Authorization" if NATIVE == "jellyfin" else "X-Emby-Authorization": said}
    try:
        line.request("POST", "/Users/AuthenticateByName", json.dumps({"Username": name, "Pw": word}), head)
        answer = line.getresponse()
        text = answer.read()
    except (OSError, http.client.HTTPException):
        line.close()
        return None
    return json.loads(text)["AccessToken"] if answer.status == 200 else None


def attack(name_of, word, stop, got, tries, device):
    line = http.client.HTTPConnection("127.0.0.1", 18096, timeout=30)
    while not stop.is_set():
        for name in name_of():
            tries.append(1)
            token = sign_in(line, name, word, device)
            token and got.append((name, token, device))


def listed():
    status, said = server.call("/Users/Public", timeout=10)
    count["the public list was read"] += status == 200
    return [one["Name"] for one in said] if status == 200 and isinstance(said, list) else []


def under_attack(what, doing, aims, word=""):
    stop, got, tries = threading.Event(), [], []
    trying = [threading.Thread(target=attack, args=(aim, word, stop, got, tries, f"a-{secrets.token_hex(6)}")) for aim in aims]
    for one in trying:
        one.start()
    time.sleep(0.1)
    answer = doing()
    time.sleep(0.3)
    stop.set()
    for one in trying:
        one.join()
    count[f"{what}: sign-ins tried"] += len(tries)
    count[f"{what}: sessions that got in"] += len(got)
    return answer, got


def renamed(who, name):
    return server.call(f"/Users/{who}", "POST", {**server.user(who), "Name": name}, token=server.key)


def limits():
    return {"LoginAttemptsBeforeLockout": 5} if NATIVE == "jellyfin" else {"IsHidden": True}


def new(first):
    status, said = server.call("/Users/New", "POST", {"Name": first}, token=server.key)
    if status != 200:
        raise SystemExit(f"no account is made: {status} {said}")
    return said["Id"]


def made(first, name, word):
    who = new(first)
    off = server.policy(who, IsDisabled=True, **limits())
    put = server.word(who, word)
    named = renamed(who, name)
    on = server.policy(who, IsDisabled=False) if named[0] in (200, 204) else 0
    return who, (off, put, named[0], on), named[1]


def alive(who, token, device):
    return server.call(f"/Users/{who}", token=token, device=device)[0] == 200


def away(who):
    return server.call(f"/Users/{who}", "DELETE", token=server.key)[0], server.call(f"/Users/{who}", token=server.key)[0]


started(IMAGE)
version = server.answers()["Version"]
server.first_run("owner", OWNER)
owner = next(one["Id"] for one in server.call("/Users", token=server.key)[1] if one["Name"] == "owner")
if not server.signed("owner", OWNER)[1]:
    server.word(owner, OWNER)

first, word = secrets.token_hex(16), secrets.token_urlsafe(24)
who, answers, said = made(first, "quiet", word)
held = server.user(who)
print("SEEN one made with nobody trying: off, password, rename, on =", answers, str(said)[:200])
print("SEEN it now:", {k: held.get(k) for k in ("Name", "LastLoginDate", "LastActivityDate")}, {k: held["Policy"].get(k) for k in ("IsDisabled", "LoginAttemptsBeforeLockout", "IsHidden")})
print("SEEN opens: real name and password", bool(server.signed("quiet", word)[1]), "| real name and none", bool(server.signed("quiet", "")[1]), "| first name and password", bool(server.signed(first, word)[1]))
time.sleep(3)
print("SEEN the log:", [(e.get("Type"), str(e.get("Name")).replace(first, "<FIRST NAME>")) for e in server.log()][-12:])
print("SEEN the log keeps the first name:", first in json.dumps(server.log()))
print("SEEN the public list keeps the first name:", first in listed())
print("SEEN files whose path holds the first name:", docker("exec", "server", "sh", "-c", f"find /config -name '*{first}*' 2>/dev/null | head -5").replace(first, "<FIRST NAME>") or "none")
print("SEEN files whose text holds the first name:", docker("exec", "server", "sh", "-c", f"grep -rl {first} /config 2>/dev/null | head -8") or "none")
if answers[2] not in (200, 204):
    raise SystemExit("NO RENAME")

server.made("taken", secrets.token_urlsafe(24))
for wanted in ("taken", "TAKEN"):
    who, answers, said = made(secrets.token_hex(16), wanted, word)
    held = server.user(who)
    print(f"SEEN the real name {wanted} is there already: off, password, rename =", answers[:3], str(said)[:200], "| still under its first name:", held["Name"] not in ("taken", "TAKEN"), "| off:", held["Policy"]["IsDisabled"], "| deleted, then read:", away(who))

for cut in range(4):
    first, word = secrets.token_hex(16), secrets.token_urlsafe(24)
    who = new(first)
    if cut > 0:
        server.policy(who, IsDisabled=True, **limits())
    if cut > 1:
        server.word(who, word)
    if cut > 2:
        renamed(who, "cutoff")
    after = ("made", "off", "password", "rename")[cut]
    print(f"SEEN cut off after '{after}': opens with no password:", bool(server.signed("cutoff" if cut > 2 else first, "")[1]), "| on the public list:", first in listed(), "| deleted, then read:", away(who), flush=True)

for n in range(ROUNDS):
    first, name, word = secrets.token_hex(16), f"guest{n}", secrets.token_urlsafe(24)
    known, shown = {"owner", "taken", "quiet"} | {f"guest{i}" for i in range(n)}, set()

    def on_the_list():
        unknown = [one for one in listed() if one not in known]
        shown.update(unknown)
        return unknown

    (who, answers, said), got = under_attack("the real name", lambda: made(first, name, word), [lambda: [name]] * 4 + [on_the_list] * 2)
    count["accounts made"] += 1
    count["a step was refused"] += any(one not in (200, 204) for one in answers)
    count["the first name was on the public list"] += first in shown
    count["the real name was on the public list"] += name in shown
    held = server.user(who)
    count["the server shows that somebody was in"] += bool(held.get("LastLoginDate") or held.get("LastActivityDate"))
    count["off afterwards"] += held["Policy"]["IsDisabled"]
    count["opens with its password"] += bool(server.signed(name, word)[1])
    if got:
        left.append(name)
        count["LEFT: accounts somebody got in to"] += 1
        count["LEFT: sessions still answering"] += sum(alive(who, token, device) for _, token, device in got)

for n in range(ROUNDS // 5):
    first, name, word = secrets.token_hex(16), f"known{n}", secrets.token_urlsafe(24)
    (who, answers, said), got = under_attack("the first name, were it known", lambda: made(first, name, word), [lambda: [first]] * 6)
    count["the first name, were it known: accounts"] += 1
    count["the first name, were it known: accounts somebody got in to"] += bool(got)
    count["the first name, were it known: sessions still answering"] += sum(alive(who, token, device) for _, token, device in got)


def as_emby_now(who, word):
    server.word(who, word)
    server.policy(who, IsDisabled=False)


def off_first(who, word):
    server.policy(who, IsDisabled=True)
    server.word(who, word)
    server.policy(who, IsDisabled=False)


def busy(who, token, device, stop):
    while not stop.is_set():
        server.call(f"/Users/{who}/Items?Limit=1", token=token, device=device, timeout=10)


for order, doing in (("password, on", as_emby_now), ("off, password, on", off_first)):
    for n in range(ROUNDS // 3):
        name, old = f"open{len(order)}-{n}", secrets.token_urlsafe(24)
        who = server.made(name, old)
        held = [(server.signed(name, old, f"{name}-{one}")[1], f"{name}-{one}") for one in range(8)]
        stop = threading.Event()
        working = [threading.Thread(target=busy, args=(who, token, device, stop)) for token, device in held[:4]]
        for one in working:
            one.start()
        doing(who, secrets.token_urlsafe(24))
        stop.set()
        for one in working:
            one.join()
        lived = [alive(who, token, device) for token, device in held if token]
        count[f"reset ({order}), sessions open before: sessions"] += len(lived)
        count[f"reset ({order}), sessions open before: of the busy ones, still answering"] += sum(lived[:4])
        count[f"reset ({order}), sessions open before: of the quiet ones, still answering"] += sum(lived[4:])
    for n in range(ROUNDS // 5):
        name, old = f"race{len(order)}-{n}", secrets.token_urlsafe(24)
        who = server.made(name, old)
        _, got = under_attack(f"reset ({order}), signing in with the old password meanwhile", lambda: doing(who, secrets.token_urlsafe(24)), [lambda: [name]] * 6, old)
        lived = sum(alive(who, token, device) for _, token, device in got)
        count[f"reset ({order}), signing in with the old password meanwhile: sessions still answering"] += lived
        count[f"reset ({order}), signing in with the old password meanwhile: accounts"] += 1
        count[f"reset ({order}), signing in with the old password meanwhile: accounts with such a session"] += bool(lived)
        count[f"reset ({order}), signing in with the old password meanwhile: the old password still opens"] += bool(server.signed(name, old)[1])

print(f"== {KIND} ({version})")
for what, how_many in sorted(count.items()):
    print(f"COUNT {how_many:7} {what}")
if left:
    raise SystemExit(f"GOT IN: {left[:10]}")
