#!/usr/bin/env python3
"""Fetches a Z3 build for embedding in the hexpat binary.

    scripts/fetch-z3.py <platform> <directory>

Downloads the z3-solver wheel for the platform from PyPI, checks it
against the SHA-256 recorded below, and puts the solver and the libraries
it loads into <directory>. Building hexpat with HEXPAT_EMBED_Z3=<directory>
then embeds those files (hexpat/build.rs).

The wheels are used rather than the archives on Z3's release page because
their Linux x86-64 build runs on glibc 2.27 and later; the release
archive needs 2.39.
"""

import hashlib
import io
import json
import os
import sys
import urllib.request
import zipfile

VERSION = "4.16.0.0"

# platform: (wheel file, its SHA-256, the files to take out of it)
WHEELS = {
    "linux-x86_64": ("z3_solver-4.16.0.0-py3-none-manylinux_2_27_x86_64.whl", "afae2551f795670f0522cfce82132d129c408a2694adff71eb01ba0f2ece44f9", ["bin/z3"]),
    "linux-aarch64": ("z3_solver-4.16.0.0-py3-none-manylinux_2_38_aarch64.whl", "358648c3b5ef82b9ec9a25711cf4fc498c7881f03a9f4a2ea6ffa9304ca65d94", ["bin/z3"]),
    "macos-arm64": ("z3_solver-4.16.0.0-py3-none-macosx_15_0_arm64.whl", "cc52843cfdd3d3f2cd24bedc62e71c18af8c8b7b23fb05e639ab60b01b5f8f2f", ["bin/z3"]),
    "macos-x86_64": ("z3_solver-4.16.0.0-py3-none-macosx_15_0_x86_64.whl", "e292df40951523e4ecfbc8dee549d93dee00a3fe4ee4833270d19876b713e210", ["bin/z3"]),
    # z3.exe imports the C++ runtime, which not every Windows has installed.
    "windows-x86_64": (
        "z3_solver-4.16.0.0-py3-none-win_amd64.whl",
        "eb5df383cb6a3d6b7767dbdca348ac71f6f41e82f76c9ac42002a1f55e35f462",
        ["bin/z3.exe", "lib/msvcp140.dll", "lib/vcruntime140.dll", "lib/vcruntime140_1.dll"],
    ),
}


def main():
    if len(sys.argv) != 3 or sys.argv[1] not in WHEELS:
        sys.exit("usage: fetch-z3.py <%s> <directory>" % "|".join(WHEELS))
    wheel, sha256, wanted = WHEELS[sys.argv[1]]
    out = sys.argv[2]

    with urllib.request.urlopen("https://pypi.org/pypi/z3-solver/%s/json" % VERSION) as r:
        release = json.load(r)
    urls = [f["url"] for f in release["urls"] if f["filename"] == wheel]
    if not urls:
        sys.exit("%s is not among the files of z3-solver %s" % (wheel, VERSION))
    with urllib.request.urlopen(urls[0]) as r:
        data = r.read()
    found = hashlib.sha256(data).hexdigest()
    if found != sha256:
        sys.exit("%s: SHA-256 is %s, expected %s" % (wheel, found, sha256))

    os.makedirs(out, exist_ok=True)
    archive = zipfile.ZipFile(io.BytesIO(data))
    names = archive.namelist()
    for want in wanted:
        matches = [n for n in names if n.endswith("/" + want)]
        if len(matches) != 1:
            sys.exit("%s: expected one %s, found %s" % (wheel, want, matches))
        path = os.path.join(out, os.path.basename(want))
        with open(path, "wb") as f:
            f.write(archive.read(matches[0]))
        os.chmod(path, 0o755)
        print("%s: %d bytes" % (path, os.path.getsize(path)))


if __name__ == "__main__":
    main()
