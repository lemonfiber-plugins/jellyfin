"""One plugin of the bundle as another revision of the catalogue holds it: its copy, its pin and its keys. In assets/plugins: onepin.py <id> <revision>."""
import pathlib, re, shutil, subprocess, sys

one, revision = sys.argv[1:]
pins = pathlib.Path("bundle/bundle.toml")
block = re.compile(rf'(?ms)^\[\[plugin\]\]\n(?:(?!^\[\[plugin\]\]).)*?^id\s+=\s+"{one}"$(?:(?!^\[\[plugin\]\]).)*')
git = lambda *args: subprocess.run(["git", *args], check=True, capture_output=True, text=True).stdout
git("fetch", "-q", "--depth", "1", "https://github.com/lemonfiber/lemonfiber-plugins", revision)
new, old = block.search(git("show", f"{revision}:bundle/bundle.toml")), pins.read_text()
assert new and len(block.findall(old)) == 1
pins.write_text(block.sub(lambda _: new.group(0), old))
shutil.rmtree(f"bundle/plugins/{one}")
git("checkout", "-q", revision, "--", f"bundle/plugins/{one}")
print(new.group(0))
