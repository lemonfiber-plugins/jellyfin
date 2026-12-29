"""Whether stopping a running look first makes adding a library quick, and by which of Jellyfin's own times a library is newer than the last look."""
import pathlib, shutil, subprocess, sys, time
from urllib.parse import quote
from server import JELLYFIN_10, JELLYFIN_12, Server, docker, seen

RELEASE, HOW = sys.argv[1].split("-", 1)
ROOT = pathlib.Path("/srv/here/media")
ROOT.mkdir(parents=True)
subprocess.run(["ffmpeg", "-loglevel", "error", "-y", "-f", "lavfi", "-i", "testsrc=duration=20:size=640x360:rate=5", "-c:v", "libx264", "-preset", "ultrafast", "/tmp/film.mkv"], check=True)
for lib in range(3):
    for nth in range(400 if lib == 0 else 1):
        title = f"Household Film {lib}-{nth} ({1950 + lib})"
        (ROOT / f"m{lib}" / title).mkdir(parents=True)
        shutil.copy("/tmp/film.mkv", ROOT / f"m{lib}" / title / f"{title}.mkv")
subprocess.run(["chmod", "-R", "a+rwX", str(ROOT)], check=True)
server = Server()
docker("run", "-d", "--name", "server", "-p", "127.0.0.1:18096:8096", "-v", f"{ROOT.parent}:/data", JELLYFIN_12 if RELEASE == "12" else JELLYFIN_10, check=True)
server.answers()
server.first_run("owner", "a-word-of-the-owner-0")
time.sleep(20)


def task():
    said = server.call("/ScheduledTasks", token=server.key)[1]
    t = next(t for t in said if t["Key"] == "RefreshLibrary")
    last = t.get("LastExecutionResult") or {}
    return t["State"], last.get("StartTimeUtc"), last.get("EndTimeUtc"), last.get("Status"), t["Id"]


def added(lib, look="false", timeout=400):
    began = time.time()
    try:
        status = server.call(f"/Library/VirtualFolders?name=L{lib}&collectionType=movies&paths={quote(f'/data/media/m{lib}', safe='')}&refreshLibrary={look}", "POST", {"LibraryOptions": {"EnableRealtimeMonitor": True}}, token=server.key, timeout=timeout)[0]
    except Exception as why:
        status = repr(why)
    return status, round(time.time() - began, 1)


def dates(what):
    held = server.call("/Library/VirtualFolders", token=server.key)[1]
    rows = []
    for one in held:
        status, item = server.call(f"/Items?Ids={one['ItemId']}&Fields=DateCreated,DateLastSaved", token=server.key)
        found = item["Items"][0] if isinstance(item, dict) and item.get("Items") else item
        rows.append((one["Name"], one.get("RefreshStatus"), found.get("DateCreated") if isinstance(found, dict) else (status, found)))
    seen(what, (rows, task()[:4]))


def libraries():
    said = server.call("/Items?Recursive=true&IncludeItemTypes=Movie&Fields=Path", token=server.key)[1]
    return sorted({one.get("Path", "").split("/")[3] for one in said.get("Items", [])})


seen("the first library", added(0, "true"))
while task()[0] != "Running":
    time.sleep(0.1)
time.sleep(3)
if HOW == "stopped":
    began = time.time()
    seen("stopping the look", server.call(f"/ScheduledTasks/Running/{task()[4]}", "DELETE", token=server.key)[0])
    states = []
    while True:
        now = task()[0]
        if not states or states[-1][1] != now:
            states.append((round(time.time() - began, 1), now))
        if now == "Idle" or time.time() - began > 200:
            break
        time.sleep(0.1)
    seen("until it stood still", states)
    seen("two more libraries", [added(1), added(2)])
else:
    seen("a library whose asker gave up after ten seconds", added(1, timeout=10))
    for nth in range(12):
        time.sleep(10)
        names = [(v["Name"], v["Locations"]) for v in server.call("/Library/VirtualFolders", token=server.key)[1]]
        seen(f"  libraries {(nth + 1) * 10} s later", (names, task()[0]))
        if task()[0] == "Idle":
            break
dates("right after adding")
seen("one look asked for", server.call("/Library/Refresh", "POST", token=server.key)[0])
began = time.time()
while time.time() - began < 300 and task()[0] != "Idle":
    time.sleep(1)
seen("held after it", libraries())
dates("after that look")
docker("restart", "server")
server.answers()
time.sleep(20)
dates("after a restart of Jellyfin")
