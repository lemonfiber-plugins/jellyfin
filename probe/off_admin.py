"""Whether an account can be switched off and an administrator at once, and what gets it out of that: the right taken, or the account switched on."""
import secrets, sys
from server import EMBY, JELLYFIN_10, JELLYFIN_12, Server, started

KIND = sys.argv[1]
IMAGE, NATIVE = {"10.11.11": (JELLYFIN_10, "jellyfin"), "12.4": (JELLYFIN_12, "jellyfin"), "emby": (EMBY, "emby")}[KIND]
server = Server(NATIVE)


def stands(who):
    held = server.user(who)["Policy"]
    return {key: held[key] for key in ("IsAdministrator", "IsDisabled")}


def write(who, **fields):
    return server.call(f"/Users/{who}/Policy", "POST", {**server.user(who)["Policy"], **fields}, token=server.key)


started(IMAGE)
version, first = server.answers()["Version"], secrets.token_urlsafe(24)
server.first_run("owner", first)
WAYS = {"off first, then the right": ({"IsDisabled": True}, {"IsAdministrator": True}), "the right first, then off": ({"IsAdministrator": True}, {"IsDisabled": True}), "both in one write": ({"IsAdministrator": True, "IsDisabled": True},)}
CURES = {"take the right": {"IsAdministrator": False}, "switch it on": {"IsDisabled": False}}
for n, (way, steps) in enumerate(WAYS.items()):
    for m, (cure, fields) in enumerate(CURES.items()):
        word = secrets.token_urlsafe(24)
        who = server.made(f"ana{n}{m}", word)
        answered = [write(who, **step) for step in steps]
        there = stands(who)
        print("SEEN into it:", way, "|", [(one[0], str(one[1])[:90]) for one in answered], "|", there, flush=True)
        if there != {"IsAdministrator": True, "IsDisabled": True}:
            break
        out = write(who, **fields)
        print("SEEN out of it:", cure, "|", out[0], str(out[1])[:120], "|", stands(who), "| its password opens:", bool(server.signed(f"ana{n}{m}", word)[1]), flush=True)
print(f"== {KIND} ({version})")
