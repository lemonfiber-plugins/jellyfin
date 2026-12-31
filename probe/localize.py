"""The catalogue in assets/plugins with plugins taken from checkouts beside it, each image built here named from the local registry, no key named for them.
localize.py <plugin>=<checkout>=<service>=<image@digest>[=<service>=<image@digest>] ..."""
import hashlib, pathlib, re, shutil, subprocess, sys

catalogue = pathlib.Path("assets/plugins").resolve()
pins = catalogue / "bundle/bundle.toml"
text = pins.read_text()
for named in sys.argv[1:]:
    one, checkout, *images = named.split("=")
    tree, checkout = catalogue / "bundle/plugins" / one, pathlib.Path(checkout).resolve()
    held = [at.name for at in tree.iterdir()]
    shutil.rmtree(tree)
    tree.mkdir()
    for name in held:
        at = checkout / name
        if at.is_dir():
            shutil.copytree(at, tree / name)
        elif at.exists():
            shutil.copy(at, tree / name)
    manifest = (tree / "plugin.toml").read_text()
    for service, image in zip(images[::2], images[1::2]):
        name, digest = image.split("@")
        start = re.search(rf'(?m)^\[\[service\]\]\n(?:#.*\n)*id\s+=\s+"{service}"$', manifest).start()
        block = manifest[start:]
        block = re.sub(r'(?m)^(image\s+=\s+)"[^"]+"$', rf'\1"{name}"', block, count=1)
        block = re.sub(r'(?m)^(digest\s+=\s+)"[^"]+"$', rf'\1"{digest}"', block, count=1)
        manifest = manifest[:start] + block
    (tree / "plugin.toml").write_text(manifest)
    said = subprocess.run([sys.executable, "registry/tree.py", str(tree)], cwd=catalogue, capture_output=True, text=True)
    assert said.returncode == 0, said.stderr + said.stdout
    new = {"manifest": "sha256:" + hashlib.sha256((tree / "plugin.toml").read_bytes()).hexdigest(), "tree": re.findall(r"sha256:[0-9a-f]{64}", said.stdout)[-1]}
    start = re.search(rf'(?m)^id\s+=\s+"{one}"$', text).start()
    rest = re.search(r"(?m)^\[\[(?!plugin\.key)", text[start:])
    end = start + (rest.start() if rest else len(text) - start)
    entry = text[start:end]
    for field, value in new.items():
        entry = re.sub(rf'(?m)^({field}\s+=\s+)"[^"]+"$', rf'\1"{value}"', entry, count=1)
    entry = re.sub(r"(?ms)^\[\[plugin\.key\]\]\n(?:(?!^\[).)*", "", entry)
    text = text[:start] + entry + text[end:]
    print("SEEN localized", one, new, images)
pins.write_text(text)
