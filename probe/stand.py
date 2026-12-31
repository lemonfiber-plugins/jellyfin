"""Whether a change of an account's settings stands while its person uses the server as people do: right after, 5 seconds later and a minute later."""
import collections, random, secrets, sys, threading, time
from server import EMBY, JELLYFIN_10, JELLYFIN_12, Server, started

KIND, BATCHES, EACH = sys.argv[1], int(sys.argv[2]), int(sys.argv[3])
IMAGE, NATIVE = {"10.11.11": (JELLYFIN_10, "jellyfin"), "12.4": (JELLYFIN_12, "jellyfin"), "emby": (EMBY, "emby")}[KIND]
server, count = Server(NATIVE), collections.Counter()
EDITS = {
    "libraries and age limit": {"EnableAllFolders": False, "EnabledFolders": [], "MaxParentalRating": 12},
    "switched off": {"IsDisabled": True},
    "hidden": {"IsHidden": True},
}
LOOKS = (("right after", 0), ("after 5 s", 5), ("after a minute", 62))
MOVES = {"InvalidLoginAttemptCount", "AuthenticationProviderId", "PasswordResetProviderId"}


def word():
    return secrets.token_urlsafe(24)


class Person:
    def __init__(self, name, edit):
        self.name, self.edit, self.held = name, edit, word()
        self.id = server.made(name, self.held)
        if edit == "hidden":
            assert server.policy(self.id, IsHidden=False) in (200, 204)
        self.devices = [(server.signed(name, self.held, f"{name}-{one}")[1], f"{name}-{one}") for one in "ab"]
        root = server.call(f"/Users/{self.id}/Items/Root", token=self.devices[0][0], device=self.devices[0][1])[1]
        self.root = root.get("Id") if isinstance(root, dict) else None

    def app(self, stop, watching):
        token, device = self.devices[0 if watching else 1]
        if watching and self.root:
            count[f"use: playing begun {server.call('/Sessions/Playing', 'POST', {'ItemId': self.root, 'PositionTicks': 0}, token=token, device=device)[0]}"] += 1
        ticks = 0
        while not stop.wait(random.uniform(0.7, 1.3)):
            ticks += 10_000_000
            self.once(watching, token, device, ticks)

    def once(self, watching, token, device, ticks=0):
        if watching and self.root:
            count[f"use: progress {server.call('/Sessions/Playing/Progress', 'POST', {'ItemId': self.root, 'PositionTicks': ticks}, token=token, device=device)[0]}"] += 1
        count[f"use: polled {server.call(f'/Users/{self.id}', token=token, device=device)[0]}"] += 1
        count[f"use: capabilities {server.call('/Sessions/Capabilities/Full', 'POST', {}, token=token, device=device)[0]}"] += 1

    def sign_in(self):
        time.sleep(random.uniform(0, 0.4))
        count[f"use: a third device signed in {server.signed(self.name, self.held, f'{self.name}-c')[0]}"] += 1

    def wake(self, watching):
        time.sleep(random.uniform(0, 0.1))
        self.once(watching, *self.devices[0 if watching else 1])

    def changed(self, wait):
        time.sleep(random.uniform(0, wait))
        self.before = server.user(self.id)["Policy"]
        self.answer = server.call(f"/Users/{self.id}/Policy", "POST", {**self.before, **EDITS[self.edit]}, token=server.key)[0]


def all_of(jobs):
    going = [threading.Thread(target=job, args=args) for job, *args in jobs]
    for one in going:
        one.start()
    return going


started(IMAGE)
version, first = server.answers()["Version"], word()
server.first_run("owner", first)
few = server.made("few", word())
begun = time.time()
for _ in range(3):
    server.signed("few", word(), "wrong")
print("SEEN three wrong tries:", server.user(few)["Policy"].get("InvalidLoginAttemptCount"), flush=True)
spaced = server.made("spaced", word())

for way in ("nobody uses it", "two devices, one watching", "and a third signs in at that moment", "two devices, quiet for over a minute, wake at that moment"):
    for batch in range(BATCHES):
        people = [Person(f"p{abs(hash(way)) % 9999}-{batch}-{at}-{n}", edit) for at, edit in enumerate(EDITS) for n in range(EACH)]
        stop, using = threading.Event(), []
        if way in ("two devices, one watching", "and a third signs in at that moment"):
            using = all_of([(one.app, stop, watching) for one in people for watching in (True, False)])
        time.sleep(20 if way == "nobody uses it" else 70)
        jobs = [(one.changed, 0.4 if "third" in way else 0.1 if "wake" in way else 1) for one in people]
        if "third" in way:
            jobs += [(one.sign_in,) for one in people]
        if "wake" in way:
            jobs += [(one.wake, watching) for one in people for watching in (True, False)]
        random.shuffle(jobs)
        for one in all_of(jobs):
            one.join()
        since, fallen = time.time(), set()
        for look, after in LOOKS:
            time.sleep(max(0, since + after - time.time()))
            for one in people:
                now, wanted = server.user(one.id)["Policy"], EDITS[one.edit]
                stands = all(now.get(key) == value for key, value in wanted.items())
                count[f"{way} | {one.edit} | {look}: {'stands' if stands else 'does NOT stand'}"] += 1
                if not stands and one.name not in fallen:
                    fallen.add(one.name)
                    if len(fallen) < 3:
                        print("SEEN lost:", way, "|", one.edit, "|", look, "| answered", one.answer, {key: now.get(key) for key in wanted}, flush=True)
                for key in now:
                    if key not in wanted and key not in MOVES and now[key] != one.before.get(key):
                        count[f"{way} | {one.edit} | {look}: something else changed: {key}"] += 1
        for one in people:
            count[f"{way} | {one.edit}: answered {one.answer}"] += 1
        stop.set()
        for one in using:
            one.join()
        server.signed("spaced", word(), "wrong")
        print("SEEN one wrong try per batch, now:", round(time.time() - begun), "s", {key: server.user(spaced)["Policy"].get(key) for key in ("InvalidLoginAttemptCount", "LockedOutDate", "IsDisabled")}, "| three at the start, now:", server.user(few)["Policy"].get("InvalidLoginAttemptCount"), flush=True)

print(f"== {KIND} ({version})")
for what, how_many in sorted(count.items()):
    print(f"COUNT {how_many:7} {what}")
