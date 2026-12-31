"""What a fresh media server does by itself to find a new film: its scan schedule, whether an added library is watched, and how long a film takes to show."""
import json, pathlib, subprocess, sys, time
from server import EMBY, JELLYFIN_10, JELLYFIN_12, Server, docker, started

KIND = sys.argv[1]
IMAGE, NATIVE = {"10.11.11": (JELLYFIN_10, "jellyfin"), "12.4": (JELLYFIN_12, "jellyfin"), "emby": (EMBY, "emby")}[KIND]
MEDIA, server = pathlib.Path("/tmp/media"), Server(NATIVE)
MOST = 600
for ways in ("told", "untold"):
    for state in ("empty", "holding"):
        (MEDIA / f"{ways}-{state}").mkdir(parents=True)


def film(folder, title):
    at = MEDIA / folder / title
    at.mkdir(exist_ok=True)
    docker("run", "--rm", "-v", f"{MEDIA}:/media", "--entrypoint", "/usr/lib/jellyfin-ffmpeg/ffmpeg", JELLYFIN_10, "-loglevel", "error", "-f", "lavfi", "-i", "testsrc=duration=2:size=320x240:rate=10", "-y", f"/media/{folder}/{title}/{title}.mkv", check=True)


def said(*what):
    print("SEEN", *what, flush=True)


def titles():
    found = server.call("/Items?Recursive=true&IncludeItemTypes=Movie&Limit=200", token=server.key)[1]
    return {one["Name"] for one in found.get("Items", [])} if isinstance(found, dict) else set()


def tasks():
    held = server.call("/ScheduledTasks", token=server.key)[1]
    return [one for one in held if "ibrary" in one.get("Key", "") + one.get("Name", "")] if isinstance(held, list) else []


for ways in ("told", "untold"):
    film(f"{ways}-holding", f"First {ways} (2001)")
subprocess.run(["sudo", "chmod", "-R", "a+rwX", str(MEDIA)], check=True)
started(IMAGE, "-v", f"{MEDIA}:/media")
version, word = server.answers()["Version"], "a-long-word-for-the-owner"
server.first_run("owner", word)
for one in tasks():
    said("scheduled as made:", one.get("Key"), "|", one.get("Name"), "|", json.dumps(one.get("Triggers")))
for ways in ("told", "untold"):
    for state in ("empty", "holding"):
        name, options = f"{ways} {state}", {"EnableRealtimeMonitor": True} if ways == "told" else {}
        path = f"/media/{ways}-{state}"
        if NATIVE == "emby":
            status = server.call("/Library/VirtualFolders", "POST", {"Name": name, "CollectionType": "movies", "Paths": [path], "RefreshLibrary": True, "LibraryOptions": options}, token=server.key)[0]
        else:
            status = server.call(f"/Library/VirtualFolders?name={name.replace(' ', '%20')}&collectionType=movies&paths={path}&refreshLibrary=true", "POST", {"LibraryOptions": options}, token=server.key)[0]
        said("library added:", name, status)
time.sleep(5)
for one in server.call("/Library/VirtualFolders", token=server.key)[1]:
    held = one.get("LibraryOptions", {})
    said("library reads:", one["Name"], {key: held.get(key) for key in held if "onitor" in key or "Refresh" in key})
begun = time.time()
while len(titles()) < 2 and time.time() - begun < MOST:
    time.sleep(3)
said("the first scan found", sorted(titles()), "after", round(time.time() - begun), "s")
time.sleep(60)
for ways in ("told", "untold"):
    for state in ("holding", "empty"):
        title = f"Second {ways} {state} (2002)"
        film(f"{ways}-{state}", title)
        subprocess.run(["sudo", "chmod", "-R", "a+rwX", str(MEDIA)], check=True)
        put = time.time()
        short = title.split(" (")[0]
        while time.time() - put < MOST and not any(one.startswith(short) for one in titles()):
            time.sleep(2)
        shows = any(one.startswith(short) for one in titles())
        said("a film put in:", ways, "|", state, "| shows:", shows, "| after", round(time.time() - put), "s")
for one in tasks():
    if "RefreshLibrary" in one.get("Key", "") or "Scan" in one.get("Name", ""):
        ticks = 12 * 3600 * 10_000_000
        status = server.call(f"/ScheduledTasks/{one['Id']}/Triggers", "POST", [{"Type": "IntervalTrigger", "IntervalTicks": ticks}], token=server.key)[0]
        now = next(two for two in tasks() if two["Id"] == one["Id"])
        said("set to every 12 h:", one.get("Key"), status, json.dumps(now.get("Triggers")))
print(f"== {KIND} ({version})")
