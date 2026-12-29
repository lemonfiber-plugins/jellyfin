"""How often a fresh Jellyfin 12.4 given two libraries at once shows nothing of them, and what it says where it does."""
import pathlib, re, subprocess, sys, time
from urllib.parse import quote
from server import JELLYFIN_12, Server, docker, seen

HOW, TIMES = sys.argv[1], 7
NETWORK = "network" in HOW
ROOT = pathlib.Path("/srv/here/media")
LONG = "150" if "long" in HOW else "20"
for folder, file in (("movies/The Matrix Reloaded (2003)", "The Matrix Reloaded (2003).mkv"), ("tv/Chernobyl (2019)/Season 01", "Chernobyl S01E01.mkv")):
    (ROOT / folder).mkdir(parents=True)
    subprocess.run(["ffmpeg", "-loglevel", "error", "-y", "-f", "lavfi", "-i", f"testsrc=duration={LONG}:size=640x360:rate=5", "-c:v", "libx264", "-preset", "ultrafast", str(ROOT / folder / file)], check=True)
subprocess.run(["chmod", "-R", "a+rwX", str(ROOT)], check=True)
docker("network", "create", "stack")
missed = 0


def task(server):
    said = server.call("/ScheduledTasks", token=server.key)[1]
    return [(t["State"], t.get("LastExecutionResult")) for t in said if t["Key"] == "RefreshLibrary"] if isinstance(said, list) else said


for nth in range(TIMES):
    docker("rm", "-fv", "server")
    server = Server()
    docker("run", "-d", "--name", "server", *(["--network", "stack"] if NETWORK else []), "-p", "127.0.0.1:18096:8096", "-v", f"{ROOT.parent}:/data", JELLYFIN_12, check=True)
    server.answers()
    server.first_run("owner", "a-word-of-the-owner-0")
    for name, kind, folder in (("Movies", "movies", "movies"), ("TV Shows", "tvshows", "tv")):
        said = server.call(f"/Library/VirtualFolders?name={quote(name)}&collectionType={kind}&paths={quote('/data/media/' + folder, safe='')}&refreshLibrary=true", "POST", {"LibraryOptions": {"EnableRealtimeMonitor": True}}, token=server.key)[0]
    right_after = task(server)
    began, names = time.time(), []
    while time.time() - began < 60 and len(names) < 4:
        answered = server.call("/Items?Recursive=true&IncludeItemTypes=Movie,Series,Season,Episode&Fields=ProviderIds", token=server.key)
        names = [i["Type"] for i in answered[1].get("Items", [])] if isinstance(answered[1], dict) else []
        time.sleep(1)
    seen(f"{HOW} {nth}", (f"{len(names)} items after {time.time() - began:.0f} s", names, "right after:", right_after))
    if len(names) < 4:
        missed += 1
        seen("  what was answered", (answered[0], str(answered[1])[:300]))
        seen("  the scan now", task(server))
        seen("  the libraries", [(v["Name"], v["Locations"], v.get("RefreshStatus"), v.get("ItemId")) for v in server.call("/Library/VirtualFolders", token=server.key)[1]])
        seen("  the files as it sees them", docker("exec", "server", "ls", "-lR", "/data/media")[:700])
        seen("  another look", server.call("/Library/Refresh", "POST", token=server.key)[0])
        time.sleep(30)
        after = server.call("/Items?Recursive=true&IncludeItemTypes=Movie,Series,Season,Episode", token=server.key)[1]
        seen("  after another look", [i["Type"] for i in after.get("Items", [])])
        print("\n".join(re.sub(r"\x1b\[[0-9;]*m", "", line)[:300] for line in docker("logs", "server").splitlines()[-90:]), flush=True)
seen(f"RESULT {HOW}", f"missed {missed} of {TIMES}")
