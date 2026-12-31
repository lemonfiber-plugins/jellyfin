"""What makes an account closed from its birth at Emby, and what a limit on wrong passwords does to one under attack."""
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


def born_like(pattern, name, options):
    return server.call("/Users/New", "POST", {"Name": name, "CopyFromUserId": pattern, "UserCopyOptions": options}, token=server.key)


def in_steps(name, word, first=None, limit=None):
    who = new(first or name)
    more = {} if limit is None else {"LoginAttemptsBeforeLockout": limit}
    server.policy(who, IsDisabled=True, IsHidden=True, **more)
    server.word(who, word)
    first and renamed(who, name)
    server.policy(who, IsDisabled=False)
    return who


def copied(name, word):
    status, said = born_like(PATTERN, name, OPTIONS)
    if status != 200:
        raise SystemExit(f"no copy is made: {status} {said}")
    who = said["Id"]
    count["copied: closed in the answer that made it"] += said["Policy"]["IsDisabled"] and said["Policy"]["IsHidden"]
    server.word(who, word)
    server.policy(who, IsDisabled=False)
    return who


def tried_under(what, making):
    for n in range(ROUNDS):
        name, word = f"{what.split()[0]}{n}", secrets.token_urlsafe(24)
        known, shown = {"owner"} | {one["Name"] for one in server.call("/Users", token=server.key)[1]}, set()

        def on_the_list():
            unknown = [one for one in listed() if one not in known]
            shown.update(unknown)
            return unknown

        who, got = under_attack(what, lambda: making(name, word), [lambda: [name]] * 4 + [on_the_list] * 2)
        held = server.user(who)
        count[f"{what}: accounts"] += 1
        count[f"{what}: accounts somebody got in to"] += bool(got)
        count[f"{what}: sessions still answering"] += sum(alive(who, token, device) for _, token, device in got)
        count[f"{what}: on the public list"] += bool(shown)
        count[f"{what}: the server shows that somebody was in"] += bool(held.get("LastLoginDate") or held.get("LastActivityDate"))
        count[f"{what}: switched off by the time the attack ends"] += held["Policy"]["IsDisabled"]
        count[f"{what}: locked by Emby by the time the attack ends"] += bool(held["Policy"].get("LockedOutDate"))
        count[f"{what}: opens with its password right after"] += bool(server.signed(name, word)[1])


if NATIVE == "emby":
    status, offered = server.call("/Users/CopyDataOptions", token=server.key)
    print("SEEN what can be copied:", status, offered, flush=True)
    names = [one["Id"] for one in offered["DataOptions"]]
    PATTERN = new(secrets.token_hex(16))
    server.policy(PATTERN, IsDisabled=True, IsHidden=True)
    OPTIONS = None
    for n, options in enumerate([[one] for one in names] + [names]):
        name = f"try{n}"
        status, said = born_like(PATTERN, name, options)
        policy = said.get("Policy", {}) if isinstance(said, dict) else {}
        print("SEEN copied with", options, status, {k: policy.get(k) for k in ("IsDisabled", "IsHidden", "IsAdministrator", "EnableAllFolders")} if policy else str(said)[:200], "| opens with no password:", bool(server.signed(name, "")[1]), "| on the public list:", name in listed(), flush=True)
        if OPTIONS is None and policy.get("IsDisabled") and policy.get("IsHidden"):
            OPTIONS = options
    if OPTIONS is None:
        raise SystemExit("NOTHING IS COPIED THAT CLOSES IT")
    tried_under("copied from a closed account", copied)
else:
    tried_under("five wrong passwords allowed", lambda name, word: in_steps(name, word, secrets.token_hex(16), 5))
    tried_under("any number allowed", lambda name, word: in_steps(name, word, secrets.token_hex(16), -1))

print(f"== {KIND} ({version})")
for what, how_many in sorted(count.items()):
    print(f"COUNT {how_many:7} {what}")
