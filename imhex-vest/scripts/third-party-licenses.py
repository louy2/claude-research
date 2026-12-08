#!/usr/bin/env python3
"""Writes the licences of the crates that are linked into the hexpat binary.

    scripts/third-party-licenses.py [--target TRIPLE] > THIRD-PARTY-LICENSES.txt

Walks hexpat's dependencies as cargo resolved them (normal dependencies
only, not into procedural macros, which run at build time and are not part
of the binary) and prints, for each crate from outside this workspace, its
declared licence and the licence files it ships. A crate that ships no
licence file is listed with its declared licence and where its source is;
one that declares no licence either stops the script.
"""

import json
import os
import subprocess
import sys

ROOT = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..")
FILES = ("LICENSE", "LICENCE", "COPYING", "COPYRIGHT", "NOTICE", "UNLICENSE")


def main():
    command = ["cargo", "metadata", "--format-version", "1", "--locked"]
    if len(sys.argv) == 3 and sys.argv[1] == "--target":
        command += ["--filter-platform", sys.argv[2]]
    elif len(sys.argv) != 1:
        sys.exit("usage: third-party-licenses.py [--target TRIPLE]")
    meta = json.loads(subprocess.run(command, cwd=ROOT, check=True, stdout=subprocess.PIPE).stdout)
    packages = {p["id"]: p for p in meta["packages"]}
    nodes = {n["id"]: n for n in meta["resolve"]["nodes"]}
    start = [i for i in meta["workspace_members"] if packages[i]["name"] == "hexpat"]

    linked, todo = set(), list(start)
    while todo:
        i = todo.pop()
        if i in linked:
            continue
        linked.add(i)
        for dep in nodes[i]["deps"]:
            if not any(k["kind"] is None for k in dep["dep_kinds"]):
                continue
            if any("proc-macro" in t["kind"] for t in packages[dep["pkg"]]["targets"]):
                continue
            todo.append(dep["pkg"])

    out, missing = [], []
    for i in sorted(linked, key=lambda i: (packages[i]["name"], packages[i]["version"])):
        p = packages[i]
        if p["source"] is None:
            continue  # a crate of this workspace
        folder = os.path.dirname(p["manifest_path"])
        texts = sorted(f for f in os.listdir(folder) if f.upper().startswith(FILES) and os.path.isfile(os.path.join(folder, f)))
        if not texts and not (p["license"] and p.get("repository")):
            missing.append("%s %s" % (p["name"], p["version"]))
        out.append("=" * 78)
        out.append("%s %s" % (p["name"], p["version"]))
        out.append("licence: %s" % (p["license"] or "see below"))
        if p.get("repository"):
            out.append("source: %s" % p["repository"])
        if not texts:
            out.append("(the crate ships no licence file; the licence text is in its source repository)")
        for f in texts:
            out.append("")
            out.append("--- %s ---" % f)
            with open(os.path.join(folder, f), encoding="utf-8", errors="replace") as h:
                out.append(h.read().rstrip())
        out.append("")
    if missing:
        sys.exit("neither a licence file nor a declared licence in: " + ", ".join(missing))
    sys.stdout.reconfigure(encoding="utf-8", newline="\n")
    print("The hexpat binary contains code from the following Rust crates.\n")
    print("\n".join(out))


if __name__ == "__main__":
    main()
