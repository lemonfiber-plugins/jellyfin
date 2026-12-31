"""What a media server answers a sign-in to an account that is locked, switched off, or neither, with the right and with a wrong password."""
import json, secrets, sys
from server import EMBY, JELLYFIN_10, JELLYFIN_12, Server, started

KIND = sys.argv[1]
IMAGE, NATIVE = {"10.11.11": (JELLYFIN_10, "jellyfin"), "12.4": (JELLYFIN_12, "jellyfin"), "emby": (EMBY, "emby")}[KIND]
server = Server(NATIVE)


def answers(name, word):
    status, said = server.call("/Users/AuthenticateByName", "POST", {"Username": name, "Pw": word}, device="closed")
    return status, "a session" if isinstance(said, dict) and said.get("AccessToken") else json.dumps(said)[:200]


started(IMAGE)
version, first = server.answers()["Version"], secrets.token_urlsafe(24)
server.first_run("owner", first)
for administers in (True, False):
    kind = "administrator" if administers else "member"
    for state in ("neither", "locked", "switched off", "locked, then its number taken off"):
        if state == "switched off" and administers:
            continue
        name, word = f"{kind}-{state.replace(' ', '-').replace(',', '')}", secrets.token_urlsafe(24)
        who = server.made(name, word)
        fields = {"IsAdministrator": administers, **({"LoginAttemptsBeforeLockout": 5} if NATIVE == "jellyfin" else {})}
        assert server.policy(who, **fields) in (200, 204)
        if state.startswith("locked"):
            for _ in range(12):
                server.signed(name, secrets.token_urlsafe(24), "wrong")
        if state == "switched off":
            assert server.policy(who, IsDisabled=True) in (200, 204)
        if state.endswith("taken off"):
            print("SEEN the number taken off answers", server.policy(who, InvalidLoginAttemptCount=0, **({"LoginAttemptsBeforeLockout": -1} if NATIVE == "jellyfin" else {"LockedOutDate": 0})), flush=True)
        held = server.user(who)["Policy"]
        print(f"SEEN {kind} | {state} |", {key: held.get(key) for key in ("IsDisabled", "LoginAttemptsBeforeLockout", "InvalidLoginAttemptCount", "LockedOutDate") if key in held}, "| right:", answers(name, word), "| wrong:", answers(name, secrets.token_urlsafe(24)), flush=True)
print("SEEN no such account:", answers("nobody-at-all", "x"))
print(f"== {KIND} ({version})")
