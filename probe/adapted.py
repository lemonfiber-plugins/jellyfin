"""The adapter furnishing a real Jellyfin: right after its first setup, and while it looks over 400 films."""
import pathlib, shutil, subprocess, sys, time
from urllib.parse import quote
from server import JELLYFIN_10, JELLYFIN_12, Server, docker, seen

RELEASE, HOW = sys.argv[1].split("-", 1)
ROOT = pathlib.Path("/srv/here/media")
ROOT.mkdir(parents=True)
subprocess.run(["ffmpeg", "-loglevel", "error", "-y", "-f", "lavfi", "-i", "testsrc=duration=20:size=640x360:rate=5", "-c:v", "libx264", "-preset", "ultrafast", "/tmp/film.mkv"], check=True)
for where in [f"m0/Household Film {n} (1950)/Household Film {n} (1950).mkv" for n in range(400 if HOW == "busy" else 0)] + ["movies/The Matrix Reloaded (2003)/The Matrix Reloaded (2003).mkv", "tv/Chernobyl (2019)/Season 01/Chernobyl S01E01.mkv"]:
    (ROOT / where).parent.mkdir(parents=True, exist_ok=True)
    shutil.copy("/tmp/film.mkv", ROOT / where)
subprocess.run(["chmod", "-R", "a+rwX", str(ROOT)], check=True)
for turn in range(1 if HOW == "busy" else 5):
    docker("rm", "-fv", "server")
    server = Server()
    docker("run", "-d", "--name", "server", "-p", "127.0.0.1:18096:8096", "-v", f"{ROOT.parent}:/data", JELLYFIN_12 if RELEASE == "12" else JELLYFIN_10, check=True)
    server.answers()
    server.first_run("owner", "a-word-of-the-owner-0")

    def look():
        said = server.call("/ScheduledTasks", token=server.key)[1]
        t = next(t for t in said if t["Key"] == "RefreshLibrary")
        last = t.get("LastExecutionResult") or {}
        return t["State"], last.get("StartTimeUtc"), last.get("Status")

    if HOW == "busy":
        time.sleep(20)
        server.call(f"/Library/VirtualFolders?name=L0&collectionType=movies&paths={quote('/data/media/m0', safe='')}&refreshLibrary=true", "POST", {"LibraryOptions": {}}, token=server.key)
        time.sleep(3)
    seen(f"{turn}: the look before", look())
    said = subprocess.run(["cargo", "test", "--test", "live", "--", "--ignored", "--nocapture"], capture_output=True, text=True)
    print("\n".join(line for line in (said.stdout + said.stderr).splitlines() if "SEEN" in line or "panicked" in line or "test result" in line), flush=True)
    began = time.time()
    while time.time() - began < 180:
        held = server.call("/Items?Recursive=true&IncludeItemTypes=Movie,Series,Season,Episode&Fields=Path", token=server.key)[1]["Items"]
        ours = sorted({i["Type"] for i in held if "/m0/" not in i.get("Path", "")})
        if len(ours) == 4 and (HOW != "busy" or len(held) >= 404):
            break
        time.sleep(1)
    seen(f"RESULT {RELEASE} {HOW} {turn}", (f"{len(held)} items, ours {ours} after {time.time() - began:.0f} s", look()))
