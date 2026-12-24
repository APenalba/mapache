#!/usr/bin/env python3
"""Writes app/Mapache/Licences.txt, the licence texts that what is inside the app asks to carry.

licences.py [--check]    With --check it only fails if the file is out of date.
"""
import json
import pathlib
import subprocess
import sys

ROOT = pathlib.Path(__file__).resolve().parent.parent
OUTPUT = ROOT / "app/Mapache/Licences.txt"
TARGET = "aarch64-apple-ios"
RULE = "-" * 60


def cargo(*arguments):
    return subprocess.run(
        ["cargo", *arguments], cwd=ROOT, check=True, capture_output=True, text=True
    ).stdout


def linked_crates():
    """What ends up in the library: no tools of the build, no macros."""
    tree = cargo(
        "tree", "--locked", "-p", "mapache-ffi", "--target", TARGET,
        "-e", "normal,no-proc-macro", "--prefix", "none", "--format", "{p}",
    )
    names = {tuple(line.split()[:2]) for line in tree.splitlines() if line.strip()}
    packages = json.loads(cargo("metadata", "--locked", "--format-version", "1"))["packages"]
    linked = [p for p in packages if p["source"] and (p["name"], "v" + p["version"]) in names]
    return sorted(linked, key=lambda package: package["name"])


def licence_text(package):
    """The MIT text of a crate that lets one choose, otherwise the one it brings."""
    folder = pathlib.Path(package["manifest_path"]).parent
    files = [f for f in sorted(folder.iterdir()) if f.name.upper().startswith(("LICEN", "COPYING"))]
    files.sort(key=lambda file: "MIT" not in file.name.upper())
    return files[0].read_text().strip() if files else None


def document():
    texts = {}
    for package in linked_crates():
        text = licence_text(package) or f"{package['license']}. Source code: {package['repository']}"
        texts.setdefault(text, []).append(f"{package['name']} {package['version']}")
    parts = ["Mapache uses the work of others. These are its licences."]
    parts += [f"{RULE}\n{', '.join(names)}\n{RULE}\n\n{text}" for text, names in texts.items()]
    font = (ROOT / "core/fonts/BarlowSemiCondensed-OFL.txt").read_text().strip()
    parts.append(f"{RULE}\nBarlow Semi Condensed\n{RULE}\n\n{font}")
    notices = (ROOT / "THIRD_PARTY_NOTICES.md").read_text().strip()
    parts.append(f"{RULE}\nCode and data\n{RULE}\n\n{notices}")
    return "\n\n".join(parts) + "\n"


def main():
    text = document()
    if "--check" not in sys.argv:
        OUTPUT.write_text(text)
    elif not OUTPUT.exists() or OUTPUT.read_text() != text:
        sys.exit("app/Mapache/Licences.txt is out of date: run scripts/licences.py")


main()
