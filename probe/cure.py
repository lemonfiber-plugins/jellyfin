"""Whether libraries added without a look of their own, and one look asked for after them, are all looked at, also where a look was running already."""
import pathlib, shutil, subprocess, sys, time
from urllib.parse import quote
from server import JELLYFIN_10, JELLYFIN_12, Server, docker, seen

RELEASE, HOW = sys.argv[1].split("-", 1)
ROOT = pathlib.Path("/srv/here/media")
ROOT.mkdir(parents=True)
subprocess.run(["ffmpeg", "-loglevel", "error", "-y", "-f", "lavfi", "-i", "testsrc=duration=20:size=640x360:rate=5", "-c:v", "libx264", "-preset", "ultrafast", "/tmp/film.mkv"], check=True)
BUSY = HOW == "busy"
for lib in range(12):
    for nth in range(400 if lib == 0 and BUSY else 1):
        title = f"Household Film {lib}-{nth} ({1950 + lib})"
        (ROOT / f"m{lib}" / title).mkdir(parents=True)
        shutil.copy("/tmp/film.mkv", ROOT / f"m{lib}" / title / f"{title}.mkv")
subprocess.run(["chmod", "-R", "a+rwX", str(ROOT)], check=True)


def task():
    said = server.call("/ScheduledTasks", token=server.key)[1]
    t = next(t for t in said if t["Key"] == "RefreshLibrary")
    return t["State"], (t.get("LastExecutionResult") or {}).get("StartTimeUtc"), (t.get("LastExecutionResult") or {}).get("Status")


def added(lib, look="false"):
    began = time.time()
    status = server.call(f"/Library/VirtualFolders?name=L{lib}&collectionType=movies&paths={quote(f'/data/media/m{lib}', safe='')}&refreshLibrary={look}", "POST", {"LibraryOptions": {"EnableRealtimeMonitor": True}}, token=server.key, timeout=400)[0]
    return status, round(time.time() - began, 1)


def libraries():
    said = server.call("/Items?Recursive=true&IncludeItemTypes=Movie&Fields=Path", token=server.key)[1]
    return sorted({one.get("Path", "").split("/")[3] for one in said.get("Items", [])})


for turn in range(1 if BUSY else 5):
    docker("rm", "-fv", "server")
    server = Server()
    docker("run", "-d", "--name", "server", "-p", "127.0.0.1:18096:8096", "-v", f"{ROOT.parent}:/data", JELLYFIN_12 if RELEASE == "12" else JELLYFIN_10, check=True)
    server.answers()
    server.first_run("owner", "a-word-of-the-owner-0")
    if BUSY:
        time.sleep(20)
        added(0, "true")
        while task()[0] != "Running":
            time.sleep(0.1)
        time.sleep(3)
    seen(f"{turn}: the scan before", task())
    seen(f"{turn}: added", [added(lib) for lib in range(1 if BUSY else 0, 12)])
    before = task()
    seen(f"{turn}: the scan after adding", before)
    seen(f"{turn}: one look asked for", server.call("/Library/Refresh", "POST", token=server.key)[0])
    began, states = time.time(), []
    while time.time() - began < 60:
        now = task()
        if not states or states[-1][1] != now:
            states.append((round(time.time() - began, 1), now))
        if now[0] == "Running" or now[1] != before[1]:
            break
        time.sleep(0.1)
    seen(f"{turn}: until it started", states)
    began = time.time()
    while time.time() - began < 200 and len(libraries()) < 12:
        time.sleep(1)
    seen(f"RESULT {RELEASE} {HOW} {turn}", (f"{len(libraries())} of 12 libraries after {time.time() - began:.0f} s", task()))
