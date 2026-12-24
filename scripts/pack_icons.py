#!/usr/bin/env python3
"""Build RustCode's offline file icon archive from a Code - OSS checkout.

Pass the root of microsoft/vscode at tag 1.151.1. Only the two fileicons
directories, src/vs/base/common/codiconsLibrary.ts and LICENSE.txt are needed. The application embeds the archive,
so this script and the upstream checkout are optional when building.
"""
import argparse
import json
from pathlib import Path
import re
from zipfile import ZIP_DEFLATED, ZipFile, ZipInfo

DEST = Path(__file__).resolve().parents[1] / "assets" / "fileicons.zip"


def pack(source, dest):
    inputs = {"LICENSE.txt": source / "LICENSE.txt"}
    for theme in ("theme-defaults", "theme-modern-icons"):
        folder = source / "extensions" / theme / "fileicons"
        if not folder.is_dir():
            raise FileNotFoundError(folder)
        for path in folder.rglob("*"):
            if path.is_file() and not path.is_symlink() and path.suffix in {".svg", ".json"}:
                inputs[theme + "/" + path.relative_to(folder).as_posix()] = path
    data = {name: path.read_bytes() for name, path in inputs.items()}
    codicons = (source / "src/vs/base/common/codiconsLibrary.ts").read_text(encoding="utf-8")
    points = {name: int(code, 16) for name, code in re.findall(
        r"register\('([^']+)', (0x[a-f0-9]+)\)", codicons
    )}
    if len(points) < 500:
        raise ValueError("Incomplete Codicon mapping")
    data["codicons.json"] = json.dumps(points, sort_keys=True).encode()
    with ZipFile(dest, "w") as archive:
        for name, contents in sorted(data.items()):
            info = ZipInfo(name)
            info.create_system = 3
            info.external_attr = 0o100644 << 16
            archive.writestr(info, contents, compress_type=ZIP_DEFLATED, compresslevel=9)
    print(f"Packed {len(data)} entries in {dest}")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("checkout", type=Path)
    parser.add_argument("--output", type=Path, default=DEST)
    args = parser.parse_args()
    pack(args.checkout, args.output)
