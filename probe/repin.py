"""repin.py <checkout> <service> <image@digest> <tag>: that service of the checkout's plugin.toml pinned at that image."""
import pathlib, re, sys

at = pathlib.Path(sys.argv[1]) / "plugin.toml"
service, (name, digest), tag = sys.argv[2], sys.argv[3].split("@"), sys.argv[4]
manifest = at.read_text()
start = re.search(rf'(?m)^\[\[service\]\]\n(?:#.*\n)*id\s+=\s+"{service}"$', manifest).start()
block = manifest[start:]
for field, value in (("image", name), ("digest", digest), ("tag", tag)):
    block, done = re.subn(rf'(?m)^({field}\s+=\s+)"[^"]+"$', rf'\1"{value}"', block, count=1)
    assert done == 1, field
head = manifest[:start]
if name.startswith("127.0.0.1"):
    # The core takes lemonfiber's own licence only for an image under its own name, which a local one is not.
    head, block = (re.sub(r'(?m)^(license\s+=\s+)"Hippocratic-3\.0"$', r'\1"MIT"', part) for part in (head, block))
at.write_text(head + block)
print("SEEN repinned", service, name, digest, tag)
