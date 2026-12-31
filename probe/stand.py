"""Whether a change of an account's settings stands while its person uses the server as people do: right after, 5 seconds later and a minute later."""
import atexit, collections, pathlib, random, secrets, sys, threading, time, urllib.request
from server import AT, EMBY, JELLYFIN_10, JELLYFIN_12, Server, docker, started

KIND, BATCHES, EACH, FILM = sys.argv[1], int(sys.argv[2]), int(sys.argv[3]), sys.argv[4:] == ["film"]
IMAGE, NATIVE = {"10.11.11": (JELLYFIN_10, "jellyfin"), "12.4": (JELLYFIN_12, "jellyfin"), "emby": (EMBY, "emby")}[KIND]
server, count = Server(NATIVE), collections.Counter()
EDITS = {
    "libraries and age limit": {"EnableAllFolders": False, "EnabledFolders": [], "MaxParentalRating": 12},
    "switched off": {"IsDisabled": True},
    "hidden": {"IsHidden": True},
}
LOOKS = (("right after", 0), ("after 5 s", 5), ("after a minute", 62))
MOVES = {"InvalidLoginAttemptCount", "AuthenticationProviderId", "PasswordResetProviderId"}


def policy_of(who):
    for _ in range(20):
        status, said = server.call(f"/Users/{who}", token=server.key)
        if isinstance(said, dict) and "Policy" in said:
            return said["Policy"]
        count[f"use: a read of the account answered {status}, asked again"] += 1
        time.sleep(0.5)
    raise SystemExit(f"the account is not read: {status} {str(said)[:200]}")


def told():
    print(f"== {KIND}")
    for what, how_many in sorted(count.items()):
        print(f"COUNT {how_many:7} {what}")


def film():
    """A film of ten minutes made here, in a library of the server; its id."""
    added = {"Name": "Films", "CollectionType": "movies", "Paths": ["/media"], "RefreshLibrary": True, "LibraryOptions": {"PathInfos": [{"Path": "/media"}]}}
    path = "/Library/VirtualFolders" + ("?name=Films&collectionType=movies&paths=%2Fmedia&refreshLibrary=true" if NATIVE == "jellyfin" else "")
    print("SEEN the library is added:", server.call(path, "POST", added, token=server.key), flush=True)
    for _ in range(120):
        said = server.call("/Items?Recursive=true&IncludeItemTypes=Movie", token=server.key)[1]
        items = said.get("Items", []) if isinstance(said, dict) else []
        if items:
            print("SEEN the film:", items[0]["Name"], items[0]["Id"], flush=True)
            return items[0]["Id"]
        time.sleep(2)
    raise SystemExit("the server does not show the film")


def word():
    return secrets.token_urlsafe(24)


class Person:
    def __init__(self, name, edit):
        self.name, self.edit, self.held = name, edit, word()
        self.id = server.made(name, self.held)
        if edit == "hidden":
            assert server.policy(self.id, IsHidden=False) in (200, 204)
        self.devices = [(server.signed(name, self.held, f"{name}-{one}")[1], f"{name}-{one}") for one in "ab"]
        self.root, self.playing = PLAYED, f"play-{name}"

    def app(self, stop, watching):
        token, device = self.devices[0 if watching else 1]
        if watching and self.root:
            count[f"use: playing begun {server.call('/Sessions/Playing', 'POST', self.report(0), token=token, device=device)[0]}"] += 1
        ticks = 0
        while not stop.wait(random.uniform(0.7, 1.3)):
            ticks += 10_000_000
            self.once(watching, token, device, ticks)

    def once(self, watching, token, device, ticks=0):
        if watching and self.root:
            count[f"use: progress {server.call('/Sessions/Playing/Progress', 'POST', self.report(ticks), token=token, device=device)[0]}"] += 1
            count[f"use: a piece of the film {self.piece(token, ticks)}"] += 1
        count[f"use: polled {server.call(f'/Users/{self.id}', token=token, device=device)[0]}"] += 1
        count[f"use: capabilities {server.call('/Sessions/Capabilities/Full', 'POST', {}, token=token, device=device)[0]}"] += 1

    def report(self, ticks):
        return {"ItemId": self.root, "MediaSourceId": self.root, "PlaySessionId": self.playing, "PlayMethod": "DirectPlay", "CanSeek": True, "IsPaused": False, "PositionTicks": ticks, "EventName": "timeupdate"}

    def piece(self, token, ticks):
        at = ticks // 10_000_000 * 1000
        asked = urllib.request.Request(f"{AT}/Videos/{self.root}/stream?static=true&api_key={token}&PlaySessionId={self.playing}", headers={"Range": f"bytes={at}-{at + 999}"})
        try:
            with urllib.request.urlopen(asked, timeout=30) as got:
                return f"{got.status}, {len(got.read())} bytes"
        except urllib.error.HTTPError as why:
            return why.code
        except OSError:
            return "no answer"

    def sign_in(self):
        time.sleep(random.uniform(0, 0.4))
        count[f"use: a third device signed in {server.signed(self.name, self.held, f'{self.name}-c')[0]}"] += 1

    def wake(self, watching):
        time.sleep(random.uniform(0, 0.1))
        self.once(watching, *self.devices[0 if watching else 1])

    def changed(self, wait):
        time.sleep(random.uniform(0, wait))
        self.before = policy_of(self.id)
        self.answer = server.call(f"/Users/{self.id}/Policy", "POST", {**self.before, **EDITS[self.edit]}, token=server.key)[0]


def all_of(jobs):
    going = [threading.Thread(target=job, args=args) for job, *args in jobs]
    for one in going:
        one.start()
    return going


if FILM:
    at = pathlib.Path("/tmp/media/Test Picture (2020)")
    at.mkdir(parents=True)
    made = docker("run", "--rm", "-v", "/tmp/media:/media", "--entrypoint", "/usr/lib/jellyfin-ffmpeg/ffmpeg", JELLYFIN_10, "-loglevel", "error", "-f", "lavfi", "-i", "testsrc=size=640x360:rate=10", "-t", "600", "-c:v", "libx264", "-preset", "ultrafast", "-pix_fmt", "yuv420p", "-movflags", "+faststart", f"/media/{at.name}/{at.name}.mp4")
    size = (at / f"{at.name}.mp4").stat().st_size
    print("SEEN the film is made:", size, "bytes", made, flush=True)
    assert size > 700_000
atexit.register(told)
started(IMAGE, *(("-v", "/tmp/media:/media:ro") if FILM else ()))
version, first = server.answers()["Version"], word()
server.first_run("owner", first)
PLAYED = film() if FILM else None
few = server.made("few", word())
begun = time.time()
for _ in range(3):
    server.signed("few", word(), "wrong")
print("SEEN three wrong tries:", policy_of(few).get("InvalidLoginAttemptCount"), flush=True)
spaced = server.made("spaced", word())

WAYS = ("two devices, one watching", "and a third signs in at that moment") if FILM else ("nobody uses it", "two devices, one watching", "and a third signs in at that moment", "two devices, quiet for over a minute, wake at that moment")
for way in WAYS:
    for batch in range(BATCHES):
        people = [Person(f"p{abs(hash(way)) % 9999}-{batch}-{at}-{n}", edit) for at, edit in enumerate(EDITS) for n in range(EACH)]
        stop, using = threading.Event(), []
        if way in ("two devices, one watching", "and a third signs in at that moment"):
            using = all_of([(one.app, stop, watching) for one in people for watching in (True, False)])
        time.sleep(20 if way == "nobody uses it" else 70)
        if FILM:
            shown = server.call("/Sessions", token=server.key)[1]
            watching = {one.get("UserId") for one in shown if one.get("NowPlayingItem")} if isinstance(shown, list) else set()
            count["use: people the server shows watching right before the change"] += sum(one.id in watching for one in people)
        jobs = [(one.changed, 0.4 if "third" in way else 0.1 if "wake" in way else 1) for one in people]
        if "third" in way:
            jobs += [(one.sign_in,) for one in people]
        if "wake" in way:
            jobs += [(one.wake, watching) for one in people for watching in (True, False)]
        random.shuffle(jobs)
        for one in all_of(jobs):
            one.join()
        since, fallen = time.time(), set()
        if FILM:
            count["use: people whose account the change was made on"] += len(people)
        for look, after in LOOKS:
            time.sleep(max(0, since + after - time.time()))
            for one in people:
                now, wanted = policy_of(one.id), EDITS[one.edit]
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
        print("SEEN one wrong try per batch, now:", round(time.time() - begun), "s", {key: policy_of(spaced).get(key) for key in ("InvalidLoginAttemptCount", "LockedOutDate", "IsDisabled")}, "| three at the start, now:", policy_of(few).get("InvalidLoginAttemptCount"), flush=True)

print(f"SEEN done with {version}")
