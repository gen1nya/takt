"""Package an existing release build, including the licenses of linked crates."""
import argparse
import json
from pathlib import Path
import shutil
import subprocess
import tempfile

ROOT = Path(__file__).resolve().parents[1]
DIST = ROOT / "dist"


def notices(target, output):
    data = json.loads(subprocess.check_output([
        "cargo", "metadata", "--locked", "--format-version", "1",
        "--filter-platform", target
    ], cwd=ROOT))
    nodes = {node["id"]: node for node in data["resolve"]["nodes"]}
    todo = [data["resolve"]["root"]]
    linked = set()
    while todo:
        key = todo.pop()
        if key in linked:
            continue
        linked.add(key)
        for dep in nodes[key]["deps"]:
            if any(k["kind"] is None for k in dep["dep_kinds"]):
                todo.append(dep["pkg"])

    with output.open("w", encoding="utf-8") as out:
        print("Takt uses the following unmodified Rust crates. Exact source archives are linked below.", file=out)
        print("See Cargo.lock in https://github.com/gen1nya/takt for checksums.", file=out)
        for pkg in data["packages"]:
            if pkg["id"] not in linked or not pkg["source"]:
                continue
            name, version = pkg["name"], pkg["version"]
            print(f"\n{'=' * 68}\n{name} {version}  {pkg['license']}", file=out)
            print(f"https://static.crates.io/crates/{name}/{name}-{version}.crate", file=out)
            base = Path(pkg["manifest_path"]).parent
            files = [p for p in sorted(base.iterdir()) if p.is_file() and
                     p.name.lower().startswith(("license", "licence", "copying", "notice"))]
            if pkg["license_file"]:
                files.append(base / pkg["license_file"])
            if name == "sw-composite":
                files.append(ROOT / "packaging" / "sw-composite.txt")
            for path in dict.fromkeys(files):
                print(path.read_text(encoding="utf-8", errors="replace"), file=out)


def package(platform):
    windows = platform == "windows"
    name = "takt-windows-x64" if windows else "takt-linux-x86_64"
    target = "x86_64-pc-windows-msvc" if windows else "x86_64-unknown-linux-gnu"
    DIST.mkdir(exist_ok=True)
    with tempfile.TemporaryDirectory() as work:
        stage = Path(work) / name
        stage.mkdir()
        shutil.copy2(ROOT / "LICENSE", stage)
        notices(target, stage / "THIRD-PARTY-NOTICES.txt")
        if windows:
            shutil.copy2(ROOT / "target" / target / "portable" / "takt.exe", stage)
            out = shutil.make_archive(str(DIST / name), "zip", stage)
        else:
            shutil.copy2(ROOT / "target/release/takt", stage)
            shutil.copy2(ROOT / "install.sh", stage)
            (stage / "data").mkdir()
            for suffix in ("svg", "desktop"):
                shutil.copy2(ROOT / "data" / f"local.takt.Player.{suffix}", stage / "data")
            out = shutil.make_archive(str(DIST / name), "gztar", work, name)
        print(out)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("platform", choices=["linux", "windows"])
    package(parser.parse_args().platform)
