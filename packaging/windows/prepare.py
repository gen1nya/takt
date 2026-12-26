"""Stage the tested Windows release for the Microsoft Store, using librsvg."""
import argparse
import base64
import hashlib
from pathlib import Path
import shutil
import subprocess
import xml.etree.ElementTree as ET
import zipfile

HERE = Path(__file__).resolve().parent
ICON = HERE.parents[1] / "data/local.takt.Player.svg"
PFN = "53716LTCNT.TaktMusicPlayer_a8wqve919qp38"


def verify_identity():
    manifest = ET.parse(HERE / "AppxManifest.xml")
    identity = manifest.find("{*}Identity")
    publisher = identity.get("Publisher").encode("utf-16le")
    digest = hashlib.sha256(publisher).digest()
    # Windows encodes the first 64 bits with its own base32 alphabet.
    alphabet = str.maketrans("ABCDEFGHIJKLMNOPQRSTUVWXYZ234567", "0123456789abcdefghjkmnpqrstvwxyz")
    suffix = base64.b32encode(digest[:8]).decode().rstrip("=").translate(alphabet)
    if f"{identity.get('Name')}_{suffix}" != PFN:
        raise ValueError("Package family differs from Partner Center")
    if manifest.findtext("{*}Properties/{*}PublisherDisplayName") != "LTCNT":
        raise ValueError("Unexpected publisher display name")
    name = "Takt Music Player"
    if (manifest.findtext("{*}Properties/{*}DisplayName") != name
            or manifest.find(".//{*}VisualElements").get("DisplayName") != name):
        raise ValueError("Use the name reserved in Partner Center")
    version = [int(n) for n in identity.get("Version").split(".")]
    if len(version) != 4 or not version[0] or version[-1] or not all(0 <= n <= 65535 for n in version):
        raise ValueError("Store versions must be positiveMajor.minor.build.0")
    print("Verified", PFN, identity.get("Version"))


def render(directory):
    directory.mkdir()

    def logo(name, size):
        subprocess.run(["rsvg-convert", "-w", str(size), "-h", str(size),
                        "-o", directory / (name + ".png"), ICON], check=True)

    for name, size in (("StoreLogo", 50), ("Square44x44Logo", 44), ("Square150x150Logo", 150)):
        logo(name, size)
        for scale in (2, 4):
            logo(f"{name}.scale-{scale * 100}", size * scale)
    for size in (16, 20, 24, 32, 40, 44, 48, 64, 96, 256):
        logo(f"Square44x44Logo.targetsize-{size}_altform-unplated", size)


def prepare(archive, expected, stage):
    verify_identity()
    if hashlib.sha256(archive.read_bytes()).hexdigest() != expected:
        raise ValueError("The portable ZIP does not match the pinned release digest")
    stage.mkdir(parents=True)
    with zipfile.ZipFile(archive) as source:
        for name in ("takt.exe", "LICENSE", "THIRD-PARTY-NOTICES.txt"):
            (stage / name).write_bytes(source.read(name))
    shutil.copyfile(HERE / "AppxManifest.xml", stage / "AppxManifest.xml")
    render(stage / "Assets")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("archive", type=Path)
    parser.add_argument("sha256")
    parser.add_argument("stage", type=Path)
    args = parser.parse_args()
    prepare(args.archive, args.sha256, args.stage)
