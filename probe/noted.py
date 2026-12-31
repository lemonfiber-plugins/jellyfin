"""noted.py <plugin>: a note in each recording this run took that has an empty one."""
import json, pathlib, sys

for at in sorted(pathlib.Path(sys.argv[1]).rglob("*.json")):
    try:
        held = json.loads(at.read_text())
    except ValueError:
        continue
    empty = [key for key in ("note", "evidence") if isinstance(held, dict) and held.get(key) == ""]
    for key in empty:
        held[key] = "Taken by this throwaway run from the images it built."
    if empty:
        at.write_text(json.dumps(held, indent=2, ensure_ascii=False) + "\n")
        print("SEEN noted", at, empty)
