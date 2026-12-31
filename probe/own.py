"""An administrator's lock, our adapter with a password that is refused, the race with a fresh account per round, and a session quiet for over a minute."""
import collections, http.client, json, pathlib, random, secrets, subprocess, sys, threading, time
from server import EMBY, JELLYFIN_10, JELLYFIN_12, Server, docker, started

KIND, BINARY, ROUNDS = sys.argv[1], sys.argv[2], int(sys.argv[3])
IMAGE, NATIVE = {"10.11.11": (JELLYFIN_10, "jellyfin"), "12.4": (JELLYFIN_12, "jellyfin"), "emby": (EMBY, "emby")}[KIND]
CONFIG, KEY, server, count = pathlib.Path("/tmp/own"), secrets.token_urlsafe(32), Server(NATIVE), collections.Counter()
CONFIG.mkdir()
FIELDS = ("IsAdministrator", "IsDisabled", "LoginAttemptsBeforeLockout", "InvalidLoginAttemptCount", "LockedOutDate")


def said(*what):
    print("SEEN", *what, flush=True)


def word():
    return secrets.token_urlsafe(24)


def stands(who):
    policy = server.user(who)["Policy"]
    return {key: policy[key] for key in FIELDS if key in policy}


def opens(name, one):
    return bool(server.signed(name, one, "judge")[1])


def administrator(name, **fields):
    held = word()
    who = server.made(name, held)
    assert server.policy(who, IsAdministrator=True, **fields) in (200, 204), name
    assert server.signed(name, held, "first")[1], name
    return who, held


def asked(call, **body):
    line = http.client.HTTPConnection("127.0.0.1", 18080, timeout=120)
    line.request("POST", f"/lemonfiber/identity.source/v1/{call}", json.dumps(body), {"Authorization": f"Bearer {KEY}", "Content-Type": "application/json", "Accept": "application/json"})
    got = line.getresponse()
    text = got.read().decode()
    line.close()
    return got.status, text


def written(name, held):
    at = CONFIG / "upstream.json.new"
    at.write_text(json.dumps({"username": name, "password": held}))
    at.rename(CONFIG / "upstream.json")


started(IMAGE)
version, first = server.answers()["Version"], word()
server.first_run("owner", first)
owner = next(one["Id"] for one in server.call("/Users", token=server.key)[1] if one["Name"] == "owner")
if not server.signed("owner", first)[1]:
    server.word(owner, first)
said("the first administrator as set up:", stands(owner))

limits = [("as made", {})] + ([("five allowed", {"LoginAttemptsBeforeLockout": 5}), ("any number allowed", {"LoginAttemptsBeforeLockout": -1})] if NATIVE == "jellyfin" else [])
locked = {}
for what, fields in limits:
    who, held = administrator(f"tried-{what.replace(' ', '-')}", **fields)
    name = f"tried-{what.replace(' ', '-')}"
    session = server.signed(name, held, "kept")[1]
    for n in range(1, 31):
        server.signed(name, word(), "wrong")
        if n in (1, 3, 5, 10, 20, 30):
            said(what, "wrong tries:", n, stands(who))
    right = opens(name, held)
    alive = server.call(f"/Users/{who}", token=session, device="kept")[0]
    said(what, "after 30 wrong: its password opens:", right, "| a session of before answers:", alive, stands(who))
    if not right:
        locked[what] = fields

for what, fields in list(locked.items())[:1]:
    made = {}
    for how in ("password changed", "server restarted", "left alone"):
        name = f"locked-{how.replace(' ', '-')}"
        who, held = administrator(name, **fields)
        for _ in range(30):
            server.signed(name, word(), "wrong")
        made[how] = (name, who, held, opens(name, held))
        said("locked again for:", how, "| opens:", made[how][3], stands(who))
    since = time.time()
    name, who, _, _ = made["password changed"]
    new = word()
    status = server.word(who, new)
    said("password changed while locked:", status, "| the new one opens:", opens(name, new), stands(who))
    docker("restart", "server")
    server.answers()
    name, who, held, _ = made["server restarted"]
    said("server restarted while locked: opens:", opens(name, held), stands(who))
    name, who, held, _ = made["left alone"]
    while time.time() - since < 35 * 60:
        time.sleep(120)
        if opens(name, held):
            said("left alone: opens after at most", round(time.time() - since), "s", stands(who))
            break
    else:
        said("left alone: does not open after", round(time.time() - since), "s", stands(who))

who, held = administrator("ours")
(CONFIG / "lemonfiber.key").write_text(KEY)
written("ours", held)
log = open("/tmp/own.log", "w")
adapter = subprocess.Popen([BINARY, "--listen", "127.0.0.1:18080", "--upstream", "http://127.0.0.1:18096", "--configuration", str(CONFIG)], stdout=log, stderr=log)
for _ in range(120):
    try:
        if asked("household")[0] == 200:
            break
    except OSError:
        pass
    time.sleep(0.5)
else:
    raise SystemExit("the adapter never answered\n" + open("/tmp/own.log").read())

written("ours", word())
before = stands(who)
time.sleep(45)
said("the adapter holds a wrong password, 45 s, nobody asks it anything:", before, "->", stands(who))
for n in range(20):
    answer = asked("household")
said("then asked 20 times:", stands(who), "| its last answer:", answer[0], answer[1][:300])
written("ours", held)
time.sleep(1)
answer = asked("household")
said("then the right one again:", answer[0], answer[1][:200] if answer[0] != 200 else "answers", stands(who))

delays, returned = {}, {}
for what, callers, stops in (("three sign in, each until first refused", 3, True), ("six sign in all the while", 6, False)):
    for n in range(ROUNDS):
        name = f"race{callers}-{n}"
        who, old = administrator(name)
        new, stop, got, seen = word(), threading.Event(), [], []
        written(name, old)
        asked("household")

        def tries(device):
            while not stop.is_set():
                begun = time.time()
                token = server.signed(name, old, device)[1]
                seen.append((begun, bool(token)))
                count[f"{what}: sign-ins tried"] += 1
                if token:
                    got.append((token, device))
                elif stops:
                    return

        trying = [threading.Thread(target=tries, args=(f"t{one}",)) for one in range(callers)]
        for one in trying:
            one.start()
        time.sleep(0.3)
        answer = asked("replace_admin_password", replacement=new)
        answered = time.time()
        if answer[0] == 200:
            written(name, new)
        time.sleep(0.3 if stops else 3)
        stop.set()
        for one in trying:
            one.join()
        after = stands(who)
        done = answer[0] == 200
        count[f"{what}: accounts"] += 1
        later = sorted(one for one in seen if one[0] > answered)
        opened = [begun - answered for begun, opens_it in later if opens_it]
        refused = [begun - answered for begun, opens_it in later if not opens_it]
        if done and opened:
            count[f"{what}: said done, and the old one opened at a try begun after that"] += 1
            delays.setdefault(what, []).append(max(opened))
        if done and refused and any(one > refused[0] for one in opened):
            count[f"{what}: said done, the old one refused at a later try and then taken again"] += 1
            returned.setdefault(what, []).append(max(opened) - refused[0])
        count[f"{what}: said done"] += done
        count[f"{what}: LOCKED or off right after"] += bool(after["IsDisabled"] or after.get("LockedOutDate"))
        server.policy(who, IsDisabled=False, InvalidLoginAttemptCount=0, **({"LockedOutDate": 0} if NATIVE == "emby" else {}))
        old_opens, new_opens = opens(name, old), opens(name, new)
        count[f"{what}: {'said done' if done else 'NOT said done'}, old opens {old_opens}, new opens {new_opens} (locks lifted)"] += 1
        count[f"{what}: a session of the old one answers"] += any(server.call(f"/Users/{who}", token=token, device=device)[0] == 200 for token, device in got)
        if not done and count[f"shown {what}"] < 2:
            count[f"shown {what}"] += 1
            said("not done:", what, answer[0], answer[1][:240], after)
adapter.terminate()

if NATIVE == "jellyfin":
    for loud in (True, False):
        what = "quiet for over a minute" if loud else "control, nobody active"
        people = []
        for n in range(ROUNDS * 3):
            name, old = f"quiet{loud}-{n}", word()
            who = server.made(name, old)
            people.append((name, who, old, word(), [(server.signed(name, old, f"{name}-{one}")[1], f"{name}-{one}") for one in range(4)]))
        time.sleep(75)
        for name, who, old, new, sessions in people:
            start = threading.Barrier(5)

            def active(token, device):
                start.wait()
                time.sleep(random.uniform(0, 0.03))
                status = server.call("/Sessions/Capabilities/Full", "POST", {}, token=token, device=device)[0]
                count[f"{what}: activity answered {status}"] += 1

            going = [threading.Thread(target=active, args=one) for one in sessions] if loud else []
            for one in going:
                one.start()
            if loud:
                start.wait()
                time.sleep(random.uniform(0, 0.03))
            status = server.word(who, new)
            for one in going:
                one.join()
            count[f"{what}: accounts"] += 1
            count[f"{what}: change answered {status}, old opens {opens(name, old)}, new opens {opens(name, new)}"] += 1

for label, held in (("last taken after done, s", delays), ("taken again after a refusal, s", returned)):
    for what, all_of in held.items():
        said(what, label, "middle", round(sorted(all_of)[len(all_of) // 2], 3), "most", round(max(all_of), 3), "of", len(all_of))
print(f"== {KIND} ({version})")
for what, how_many in sorted(count.items()):
    print(f"COUNT {how_many:7} {what}")
