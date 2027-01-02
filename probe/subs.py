"""Subtitles through lemonfiber with Bazarr itself beside Sonarr and Radarr: everything that lacks one, one named title, and a title that is gone. Judged by the files on disk."""
import json, os, pathlib, re, subprocess, sys, time, urllib.parse, urllib.request

BINARY, LABEL = sys.argv[1], sys.argv[2]
ROOT = pathlib.Path("/tmp/subs")
CONFIG, MEDIA, hidden = ROOT / "config", ROOT / "media", []
MEDIA.mkdir(parents=True)
SETTLE, PASS = 15 * 60, 60


def say(*what):
    text = " ".join(str(one) for one in what)
    for one in hidden:
        text = text.replace(one, "<withheld>")
    print("SEEN", text, flush=True)


def ran(*args, fine=False):
    done = subprocess.run([BINARY, "--json", "--config-dir", str(CONFIG), "--data-dir", str(ROOT / "data"), *args], capture_output=True, text=True, stdin=subprocess.DEVNULL)
    said = [json.loads(line) for line in done.stdout.splitlines() if line.startswith("{")]
    last = said[-1] if said else {}
    say("$ lemonfiber", *args, "->", done.returncode, json.dumps(last)[:1800], done.stderr[-600:])
    if done.returncode and not fine:
        raise SystemExit("STOPPED at " + " ".join(args))
    return done.returncode, last


def under(said, key):
    if isinstance(said, dict):
        for name, value in said.items():
            if name == key:
                yield value
            yield from under(value, key)
    elif isinstance(said, list):
        for one in said:
            yield from under(one, key)


def agreed(*args):
    code, last = ran(*args, fine=True)
    offer = next((one for key in ("offer", "agreement") for one in under(last, key) if isinstance(one, str)), None)
    if not offer:
        if code:
            raise SystemExit("STOPPED at " + " ".join(args))
        return
    approvals = sorted({one for many in under(last, "approvals") if isinstance(many, list) for one in many if isinstance(one, str)})
    ran(*args, "--offer", offer, *[part for one in approvals for part in ("--approve", one)])


def held(service):
    return json.loads(subprocess.run(["docker", "inspect", f"lemonfiber-{service}-1"], capture_output=True, text=True, check=True).stdout)[0]


class Service:
    def __init__(self, name, port, base, file, pattern):
        self.at = f"http://{next(one['IPAddress'] for one in held(name)['NetworkSettings']['Networks'].values() if one['IPAddress'])}:{port}{base}"
        given = [one.partition("=")[2] for one in held(name)["Config"]["Env"] if re.match(r"[A-Z]+__AUTH__APIKEY=.", one)]

        def written():
            text = subprocess.run(["docker", "exec", f"lemonfiber-{name}-1", "cat", file], capture_output=True, text=True).stdout
            return re.search(pattern, text, re.M)

        found = None if given else until(f"{name} wrote its key down", written, 120)
        if not given and not found:
            raise SystemExit(f"STOPPED: no key of {name}")
        self.key = given[0] if given else found.group(1)
        hidden.append(self.key)

    def ask(self, path, method="GET", body=None, form=None):
        data = json.dumps(body).encode() if body is not None else (urllib.parse.urlencode(form).encode() if form else None)
        head = {"X-Api-Key": self.key, "Content-Type": "application/json" if body is not None else "application/x-www-form-urlencoded"}
        try:
            with urllib.request.urlopen(urllib.request.Request(self.at + path, data, head, method=method), timeout=120) as got:
                text = got.read().decode()
                return got.status, json.loads(text) if text[:1] in "[{" and text else text
        except urllib.error.HTTPError as why:
            return why.code, why.read().decode()[:600]


def outside(service, inside):
    mount = max((one for one in held(service)["Mounts"] if inside.startswith(one["Destination"])), key=lambda one: len(one["Destination"]))
    return pathlib.Path(mount["Source"]) / inside[len(mount["Destination"]):].lstrip("/")


def until(what, look, most=600):
    began = time.time()
    while time.time() - began < most:
        got = look()
        if got:
            say(what, "after", round(time.time() - began), "s")
            return got
        time.sleep(5)
    say(what, "NOT within", most, "s")
    return None


def video(at):
    subprocess.run(["sudo", "mkdir", "-p", str(at.parent)], check=True)
    lines = ROOT / "lines.srt"
    lines.write_text("".join(f"{n}\n00:00:{n * 2:02},000 --> 00:00:{n * 2 + 1:02},500\nThis is line {n}.\n\n" for n in range(1, 25)))
    subprocess.run(["sudo", "ffmpeg", "-loglevel", "error", "-y", "-f", "lavfi", "-i", "testsrc=duration=60:size=640x360:rate=10", "-f", "lavfi", "-i", "sine=duration=60", "-i", str(lines), "-map", "0:v", "-map", "1:a", "-map", "2:s", "-c:v", "libx264", "-preset", "ultrafast", "-c:a", "aac", "-c:s", "srt", "-metadata:s:a:0", "language=eng", "-metadata:s:s:0", "language=eng", str(at)], check=True)


def beside(at):
    return sorted(one.name for one in at.parent.iterdir() if one.suffix in (".srt", ".ass", ".vtt"))


def added(curator, kind, number):
    service, path, look = (sonarr, "/series", f"/series/lookup?term=tvdb:{number}") if kind == "tv" else (radarr, "/movie", f"/movie/lookup?term=tmdb:{number}")
    found = service.ask(look)[1][0]
    root = service.ask("/rootfolder")[1][0]["path"].rstrip("/")
    name = f"{re.sub(r'[^A-Za-z0-9 ]', '', found['title'])} ({found['year']})"
    inside = f"{root}/{name}" + (f"/Season 01/{name} - S01E01 - WEBDL-1080p.mkv" if kind == "tv" else f"/{name} WEBDL-1080p.mkv")
    at = outside(curator, inside)
    video(at)
    subprocess.run(["sudo", "chmod", "-R", "a+rwX", str(outside(curator, f"{root}/{name}"))], check=True)
    profile = service.ask("/qualityprofile")[1][0]["id"]
    body = {**found, "path": f"{root}/{name}", "rootFolderPath": root, "qualityProfileId": profile, "monitored": True, "seasonFolder": True, "minimumAvailability": "released", "addOptions": {"monitor": "none" if kind == "tv" else "movieOnly", "searchForMissingEpisodes": False, "searchForMovie": False}}
    status, made = service.ask(path, "POST", body)
    say("added", kind, name, status, made.get("id") if isinstance(made, dict) else made)
    files = (lambda: (service.ask(f"/series/{made['id']}")[1].get("statistics") or {}).get("episodeFileCount")) if kind == "tv" else (lambda: service.ask(f"/movie/{made['id']}")[1].get("hasFile"))
    until(f"{curator} holds the file of {name}", files)
    return made["id"], at


def told(kind, number):
    """Bazarr reads its curators again, and lists the title as lacking a subtitle."""
    for task in ("update_series", "update_movies"):
        bazarr.ask("/system/tasks", "POST", form={"taskid": task})
    wanted, key = ("/episodes/wanted?start=0&length=-1", "sonarrSeriesId") if kind == "tv" else ("/movies/wanted?start=0&length=-1", "radarrId")
    until(f"Bazarr lists {kind} {number} as lacking a subtitle", lambda: any(one[key] == number and one["missing_subtitles"] for one in bazarr.ask(wanted)[1]["data"]))


def lists(kind, number):
    path, key = (f"/series?seriesid[]={number}", "sonarrSeriesId") if kind == "tv" else (f"/movies?radarrid[]={number}", "radarrId")
    return any(one[key] == number for one in bazarr.ask(path)[1]["data"])


ran("setup", "--yes", "--protocols", "none", "--data-location", str(MEDIA), "--library", "docker", "--vpn", "false", "--household", "false", "--autostart", "false", fine=True)
agreed("settings", "set", "LEMONFIBER_SUBTITLE_LANGUAGES=en")
agreed("settings", "set", "LEMONFIBER_SUBTITLE_SETTLE_MINUTES=15")
agreed("up", "tv")
agreed("up", "movies")
ran("seed", fine=True)
KEY = r"<ApiKey>([^<]+)</ApiKey>"
sonarr = Service("sonarr", 8989, "/api/v3", "/config/config.xml", KEY)
radarr = Service("radarr", 7878, "/api/v3", "/config/config.xml", KEY)
bazarr = Service("bazarr", 6767, "/api", "/config/config/config.yaml", r"^auth:\n(?:  .*\n)*?  apikey: ['\"]?([0-9a-f]+)")
general = bazarr.ask("/system/settings")[1]["general"]
say("Bazarr as seeded:", {key: general.get(key) for key in ("use_embedded_subs", "enabled_providers", "minimum_score", "minimum_score_movie", "use_sonarr", "use_radarr", "single_language")})
say("RIG: a subtitle inside a file no longer counts as had:", bazarr.ask("/system/settings", "POST", form={"settings-general-use_embedded_subs": "false"})[0], bazarr.ask("/system/settings")[1]["general"].get("use_embedded_subs"))

def own(at):
    """A subtitle a person puts beside the title, in a language nobody asked for."""
    subprocess.run(["sudo", "cp", str(ROOT / "lines.srt"), str(at.with_suffix(".de.srt"))], check=True)


places = {}
for kind, number, curator in (("tv", 73244, "sonarr"), ("movies", 10331, "radarr")):
    who, at = added(curator, kind, number)
    places[kind] = (who, at)
    own(at)
    told(kind, who)
ran("subtitles", "show", fine=True)
ran("subtitles", "fetch", fine=True)
for kind, (_, at) in places.items():
    say("1. EVERYTHING THAT LACKS ONE", kind, "| on disk:", beside(at))

edited = {}
for kind, number, curator in (("tv", 121361, "sonarr"), ("movies", 653, "radarr")):
    who, at = added(curator, kind, number)
    told(kind, who)
    code, _ = ran("subtitles", "fetch", "--for", kind, "--item-id", str(who), fine=True)
    say("2. ONE NAMED TITLE", kind, "| exit:", code, "| on disk:", beside(at))
    edited[kind] = (who, at)

time.sleep(90)
for kind, (_, at) in edited.items():
    for one in beside(at):
        subprocess.run(["sudo", "sh", "-c", 'echo >> "$1"', "sh", str(at.parent / one)], check=True)
    say("a person changed", kind, beside(at))
EVERY = [(kind, who, at) for held_by in (places, edited) for kind, (who, at) in held_by.items()]
STAYS = {at: ([at.with_suffix(".de.srt").name] if (kind, (who, at)) in places.items() else beside(at)) for kind, who, at in EVERY}
say("what has to stay:", sorted(STAYS.values()))



def adapter(operation, kind, who):
    key = subprocess.run(["sudo", "cat", str(outside("bazarr-adapter", "/config/lemonfiber.key"))], capture_output=True, text=True, check=True).stdout.strip()
    hidden.append(key)
    ip = next(one["IPAddress"] for one in held("bazarr-adapter")["NetworkSettings"]["Networks"].values() if one["IPAddress"])
    asked = json.dumps({"item": {"which": kind, "id": str(who)}}).encode()
    request = urllib.request.Request(f"http://{ip}:8080/lemonfiber/subtitles.fetch/v1/{operation}", asked, {"Authorization": f"Bearer {key}", "Content-Type": "application/json"})
    try:
        with urllib.request.urlopen(request, timeout=120) as got:
            return got.status, got.read().decode()[:600]
    except urllib.error.HTTPError as why:
        return why.code, why.read().decode()[:600]


fetched = {at: beside(at) for _, _, at in EVERY}
for kind, who, at in EVERY:
    say("before", kind, who, "| placed:", *adapter("placed", kind, who), "| on disk:", fetched[at])
for kind, who, at in EVERY:
    say("3. FORGOTTEN WHILE BAZARR LISTS IT", kind, who, *adapter("forget", kind, who))
time.sleep(20)
for kind, who, at in EVERY:
    say("after", kind, who, "| as it should be:", beside(at) == STAYS[at], "| on disk:", beside(at))
lost = [name for at, names in STAYS.items() for name in names if name not in beside(at)]
left = [name for at, names in STAYS.items() for name in beside(at) if name not in names]
proven = any(name.endswith(".en.srt") and fetched[at] and (at in [one[1] for one in places.values()]) for at in fetched for name in fetched[at]) and all(fetched[at] for _, at in edited.values())

print(f"== {LABEL}")
print("LOST, a person's own:", lost, "| LEFT, Bazarr's own:", left, "| both kinds were there:", proven)

ran("subtitles", "fetch", fine=True)
time.sleep(60)
for kind, (who, at) in places.items():
    service, path = (sonarr, "/series") if kind == "tv" else (radarr, "/movie")
    say("4. taken out of its curator:", kind, who, service.ask(f"{path}/{who}?deleteFiles=false", "DELETE")[0], "| on disk:", beside(at))
    until(f"Bazarr no longer lists {kind} {who}", lambda: not lists(kind, who), 180)
    say("4. FORGOTTEN ONCE BAZARR DROPPED IT", kind, who, *adapter("forget", kind, who), "| on disk:", beside(at))
raise SystemExit(1 if lost or left or not proven else 0)
