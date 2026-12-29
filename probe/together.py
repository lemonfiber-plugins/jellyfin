"""Why a Jellyfin given two libraries at once shows nothing of either, and what makes it."""
import pathlib, re, subprocess, sys, time
from urllib.parse import quote
from server import JELLYFIN_10, JELLYFIN_12, Server, docker, seen

IMAGE, HOW = sys.argv[1], sys.argv[2]
ROOT = pathlib.Path("/srv/here/media")
for folder, file in (("movies/The Matrix Reloaded (2003)", "The Matrix Reloaded (2003).mkv"), ("tv/Chernobyl (2019)/Season 01", "Chernobyl S01E01.mkv")):
    (ROOT / folder).mkdir(parents=True)
    subprocess.run(["ffmpeg", "-loglevel", "error", "-y", "-f", "lavfi", "-i", "testsrc=duration=20:size=640x360:rate=5", "-c:v", "libx264", "-preset", "ultrafast", str(ROOT / folder / file)], check=True)
subprocess.run(["chmod", "-R", "a+rwX", str(ROOT)], check=True)
server = Server()
docker("run", "-d", "--name", "server", "-p", "127.0.0.1:18096:8096", "-v", f"{ROOT.parent}:/data", JELLYFIN_12 if IMAGE == "12" else JELLYFIN_10, check=True)
seen("version", server.answers().get("Version"))
server.first_run("owner", "a-word-of-the-owner-0")


def held():
    said = server.call("/Items?Recursive=true&IncludeItemTypes=Movie,Series,Season,Episode&Fields=ProviderIds", token=server.key)[1]
    return [(i["Type"], i["Name"], i.get("ProviderIds"), bool((i.get("ImageTags") or {}).get("Primary"))) for i in said.get("Items", [])]


def scan():
    return [(t["State"], (t.get("LastExecutionResult") or {}).get("Status"), (t.get("LastExecutionResult") or {}).get("StartTimeUtc")) for t in server.call("/ScheduledTasks", token=server.key)[1] if t["Key"] == "RefreshLibrary"]


def watched(what, most):
    began, last = time.time(), None
    while time.time() - began < most:
        now = (len(held()), [s[:2] for s in scan()])
        if now != last:
            seen(f"{what}, at {time.time() - began:.0f} s", now)
            last = now
        time.sleep(1)
    seen(f"RESULT {what}", (held(), scan()))


time.sleep(20 if HOW != "at-once" else 0)
for name, kind, folder in (("Movies", "movies", "movies"), ("TV Shows", "tvshows", "tv")):
    refresh = "false" if HOW == "one-look" else "true"
    seen(name, server.call(f"/Library/VirtualFolders?name={quote(name)}&collectionType={kind}&paths={quote('/data/media/' + folder, safe='')}&refreshLibrary={refresh}", "POST", {"LibraryOptions": {"EnableRealtimeMonitor": True}}, token=server.key)[0])
    if HOW == "apart":
        time.sleep(40)
if HOW == "one-look":
    seen("one look at everything", server.call("/Library/Refresh", "POST", token=server.key)[0])
watched(HOW, 180)
seen("asked to look again", server.call("/Library/Refresh", "POST", token=server.key)[0])
watched(f"{HOW}, after another look", 60)
print("\n".join(re.sub(r"\x1b\[[0-9;]*m", "", line)[:260] for line in docker("logs", "server").splitlines()[-120:]), flush=True)
