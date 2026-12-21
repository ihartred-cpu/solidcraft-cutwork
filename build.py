"""Build and package the plugin.

    python build.py        cargo test, build the wasm component, write dist/layflat-nest-<version>.zip,
                           point solidcraft-workshop.json at that version and zip,
                           then ask solidcraft-cli to check it

Needs: cargo (with the wasm32-unknown-unknown target), wasm-tools, solidcraft-cli
(or its path in SOLIDCRAFT_CLI).
"""
import json
import os
import shutil
import subprocess
import zipfile
from pathlib import Path

ROOT = Path(__file__).parent
PKG = ROOT / "dist" / "layflat-nest"
ICONS = ("section.svg", "panels.svg", "layflat.svg", "nest.svg", "cix.svg")  # named by x-solidcraft-icon in plugin.json
os.environ["PATH"] += os.pathsep + str(Path.home() / ".cargo" / "bin")
CLI = os.environ.get("SOLIDCRAFT_CLI") or shutil.which("solidcraft-cli") or r"C:\Program Files\SolidCraft\solidcraft-cli.exe"


def sh(*args):
    subprocess.run(args, cwd=ROOT, check=True)


def build():
    sh("cargo", "test", "--quiet")
    sh("cargo", "build", "--release", "--target", "wasm32-unknown-unknown")
    PKG.mkdir(parents=True, exist_ok=True)
    sh("wasm-tools", "component", "new", "target/wasm32-unknown-unknown/release/layflat_nest.wasm",
       "-o", str(PKG / "layflat-nest.wasm"))
    manifest = json.loads((ROOT / "plugin.json").read_text(encoding="utf-8"))
    (PKG / "plugin.json").write_text(json.dumps(manifest, separators=(",", ":")), encoding="utf-8", newline="\n")
    archive = ROOT / "dist" / f"layflat-nest-{manifest['version']}.zip"
    with zipfile.ZipFile(archive, "w", zipfile.ZIP_DEFLATED) as z:
        for name in ("plugin.json", "layflat-nest.wasm"):
            z.write(PKG / name, f"layflat-nest/{name}")
        for icon in ICONS:
            z.write(ROOT / "icons" / icon, f"layflat-nest/icons/{icon}")
    sync_workshop(manifest["version"], archive.name)
    sh(CLI, "plugin", "check", str(archive))
    return archive


def sync_workshop(version, asset):
    """Keep solidcraft-workshop.json's version and package asset in step with plugin.json."""
    path = ROOT / "solidcraft-workshop.json"
    workshop = json.loads(path.read_text(encoding="utf-8"))
    workshop["version"] = version
    for f in workshop.get("files", []):
        if f.get("role") == "package":
            f["asset"] = asset
    path.write_text(json.dumps(workshop, indent=2) + "\n", encoding="utf-8", newline="\n")


if __name__ == "__main__":
    print(build())
