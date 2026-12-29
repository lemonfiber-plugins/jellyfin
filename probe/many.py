"""What becomes of a Jellyfin 12.4's look over its libraries while more of them are added."""
import pathlib, re, shutil, subprocess, sys, threading, time
from urllib.parse import quote
from server import JELLYFIN_12, Server, docker, seen

HOW = sys.argv[1]
ROOT = pathlib.Path("/srv/here/media")
ROOT.mkdir(parents=True)
subprocess.run(["ffmpeg", "-loglevel", "error", "-y", "-f", "lavfi", "-i", "testsrc=duration=20:size=640x360:rate=5", "-c:v", "libx264", "-preset", "ultrafast", "/tmp/film.mkv"], check=True)
MANY = 400 if HOW == "during" else 1
COUNT = 2 if HOW in ("during", "two") else 11
for lib in range(COUNT):
    for nth in range(MANY if lib == 0 else 1):
        title = f"Household Film {lib}-{nth} ({1950 + lib})"
        (ROOT / f"m{lib}" / title).mkdir(parents=True)
        shutil.copy("/tmp/film.mkv", ROOT / f"m{lib}" / title / f"{title}.mkv")
subprocess.run(["chmod", "-R", "a+rwX", str(ROOT)], check=True)
server = Server()
docker("run", "-d", "--name", "server", "-p", "127.0.0.1:18096:8096", "-v", f"{ROOT.parent}:/data", JELLYFIN_12, check=True)
seen("version", server.answers().get("Version"))
server.first_run("owner", "a-word-of-the-owner-0")
time.sleep(20)
began = time.time()


def task():
    said = server.call("/ScheduledTasks", token=server.key)[1]
    for t in said if isinstance(said, list) else []:
        if t["Key"] == "RefreshLibrary":
            last = t.get("LastExecutionResult") or {}
            return t["State"], last.get("Status"), (last.get("StartTimeUtc") or "")[11:19], (last.get("EndTimeUtc") or "")[11:19]
    return None


def sampling():
    last = None
    while not done.is_set():
        now = task()
        if now != last:
            seen(f"  scan at {time.time() - began:5.1f} s", now)
            last = now
        time.sleep(0.2)


def libraries():
    said = server.call("/Items?Recursive=true&IncludeItemTypes=Movie&Fields=Path", token=server.key)[1]
    found = {}
    for one in said.get("Items", []):
        lib = one.get("Path", "").split("/")[3]
        found[lib] = found.get(lib, 0) + 1
    return dict(sorted(found.items()))


def added(lib, look):
    status = server.call(f"/Library/VirtualFolders?name=L{lib}&collectionType=movies&paths={quote(f'/data/media/m{lib}', safe='')}&refreshLibrary={'true' if look else 'false'}", "POST", {"LibraryOptions": {"EnableRealtimeMonitor": True}}, token=server.key)[0]
    seen(f"  library {lib} at {time.time() - began:5.1f} s", status)


done = threading.Event()
threading.Thread(target=sampling, daemon=True).start()
one_look = HOW == "one-look"
for lib in range(COUNT):
    if HOW == "during" and lib == 1:
        while (task() or [""])[0] != "Running":
            time.sleep(0.1)
        time.sleep(3)
    added(lib, not one_look)
if one_look:
    seen(f"  one look at {time.time() - began:5.1f} s", server.call("/Library/Refresh", "POST", token=server.key)[0])
last = None
while time.time() - began < 240:
    now = libraries()
    if now != last:
        seen(f"  held at {time.time() - began:5.1f} s", now)
        last = now
    time.sleep(2)
seen(f"RESULT {HOW}", (f"{len(libraries())} of {COUNT} libraries hold something", libraries(), task()))
done.set()
print("\n".join(re.sub(r"\x1b\[[0-9;]*m", "", line)[:240] for line in docker("logs", "server").splitlines() if re.search(r"Scan Media|ibrary|onitor|ancel|ask|rror|xception", line))[-14000:], flush=True)
