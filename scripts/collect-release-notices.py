#!/usr/bin/env python3
"""Copy upstream license and notice files for a Bowero binary target."""

import argparse
import json
from pathlib import Path
import shutil
import subprocess


ROOT = Path(__file__).resolve().parents[1]
NOTICE_PREFIXES = ("LICENSE", "LICENCE", "COPYING", "COPYRIGHT", "NOTICE", "UNLICENSE")


def dependencies(target):
    metadata = json.loads(subprocess.check_output([
        "cargo", "metadata", "--locked", "--offline", "--format-version=1",
        "--filter-platform", target,
    ], cwd=ROOT))
    packages = {package["id"]: package for package in metadata["packages"]}
    graph = {node["id"]: node for node in metadata["resolve"]["nodes"]}
    pending = [member for member in metadata["workspace_members"] if packages[member]["name"] == "bowero"]
    if len(pending) != 1:
        raise ValueError("Could not identify the Bowero binary package")
    visited = set()
    while pending:
        package = pending.pop()
        if package in visited:
            continue
        visited.add(package)
        pending.extend(edge["pkg"] for edge in graph[package]["deps"] if any(
            role["kind"] in (None, "build") for role in edge["dep_kinds"]
        ))
    return sorted(
        (packages[key] for key in visited if packages[key]["source"] is not None),
        key=lambda package: (package["name"], package["version"]),
    )


def is_notice(relative):
    # Keep nested files under license directories and individual upstream notices.
    return any(part.upper().startswith(NOTICE_PREFIXES) for part in relative.parts)


def copy_notices(package, destination):
    label = f"{package['name']}-{package['version']}"
    source = Path(package["manifest_path"]).parent.resolve()
    declared = package["license_file"]
    files = {path for path in source.rglob("*") if path.is_file() and is_notice(path.relative_to(source))}
    if declared:
        path = source / declared
        if not path.is_file():
            raise ValueError(f"Missing declared license file for {label}")
        files.add(path)
    if not files:
        source = ROOT / "third-party" / label
        files = {path for path in source.glob("*") if path.is_file() and is_notice(path.relative_to(source))}
    if not files:
        raise ValueError(f"Missing upstream license or notice files for {label}")

    for file in sorted(files):
        if not file.resolve().is_relative_to(source):
            raise ValueError(f"Notice path escapes the package for {label}")
        target = destination / label / file.relative_to(source)
        target.parent.mkdir(parents=True, exist_ok=True)
        shutil.copyfile(file, target)
    return label


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("target", help="Rust target triple for the binary")
    parser.add_argument("destination", type=Path)
    args = parser.parse_args()
    args.destination.mkdir(parents=True, exist_ok=False)
    packages = dependencies(args.target)
    index = [
        f"Bowero Cargo dependency notices for {args.target}",
        "",
        "The index uses the license declarations in the resolved Cargo packages.",
        "Upstream texts are under the associated directory. The graph includes build dependencies.",
        "",
    ]
    for package in packages:
        directory = copy_notices(package, args.destination)
        declaration = package["license"] or "See upstream notice files"
        index.append(f"{directory}/\t{declaration}")
    (args.destination / "INDEX.txt").write_text("\n".join(index) + "\n", encoding="utf-8")
    print(f"Collected notices for {len(packages)} dependencies ({args.target})")


if __name__ == "__main__":
    main()
