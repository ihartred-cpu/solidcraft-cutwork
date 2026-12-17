"""Build and package the CIX exporter plugin (cix-export/), beside the layflat-nest plugin.

    python build_cix.py    cargo test (the shared code, src/cix.rs included), build the exporter's
                           wasm component, write dist/layflat-cix-<version>.zip, then ask
                           solidcraft-cli to check it

SolidCraft takes one kind of entry per plugin (commands, importers or exporters), so the CIX
export slot ships as its own plugin built from the same src/. Install both zips.
Needs what build.py needs: cargo (wasm32-unknown-unknown), wasm-tools, solidcraft-cli.
"""
import json
import os
import shutil
import subprocess
import zipfile
from pathlib import Path

ROOT = Path(__file__).parent
CRATE = ROOT / "cix-export"
PKG = ROOT / "dist" / "layflat-cix"
ICONS = ("cix.svg",)  # named by x-solidcraft-icon in cix-export/plugin.json
os.environ["PATH"] += os.pathsep + str(Path.home() / ".cargo" / "bin")
CLI = os.environ.get("SOLIDCRAFT_CLI") or shutil.which("solidcraft-cli") or r"C:\Program Files\SolidCraft\solidcraft-cli.exe"


def sh(*args, cwd=ROOT):
    subprocess.run(args, cwd=cwd, check=True)


def build():
    sh("cargo", "test", "--quiet")
    sh("cargo", "build", "--release", "--target", "wasm32-unknown-unknown", cwd=CRATE)
    PKG.mkdir(parents=True, exist_ok=True)
    sh("wasm-tools", "component", "new", "target/wasm32-unknown-unknown/release/layflat_cix.wasm",
       "-o", str(PKG / "layflat-cix.wasm"), cwd=CRATE)
    manifest = json.loads((CRATE / "plugin.json").read_text(encoding="utf-8"))
    (PKG / "plugin.json").write_text(json.dumps(manifest, separators=(",", ":")), encoding="utf-8", newline="\n")
    archive = ROOT / "dist" / f"layflat-cix-{manifest['version']}.zip"
    with zipfile.ZipFile(archive, "w", zipfile.ZIP_DEFLATED) as z:
        for name in ("plugin.json", "layflat-cix.wasm"):
            z.write(PKG / name, f"layflat-cix/{name}")
        for icon in ICONS:
            z.write(ROOT / "icons" / icon, f"layflat-cix/icons/{icon}")
    sh(CLI, "plugin", "check", str(archive))
    return archive


if __name__ == "__main__":
    print(build())
