#!/usr/bin/env python3
"""Install a staged Go SDK version from a local Go module proxy."""

import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
from zipfile import ZIP_DEFLATED, ZipFile


def main():
    source, work = (Path(arg).resolve() for arg in sys.argv[1:])
    work.mkdir()
    module = (source / "go.mod").read_text().splitlines()[0].removeprefix("module ")
    version = os.environ.get("BOWERO_SDK_VERSION", "v0.1.0")
    escaped_path = "".join("!" + char.lower() if char.isupper() else char for char in module)
    proxy = work / "proxy"
    versions = proxy / escaped_path / "@v"
    versions.mkdir(parents=True)
    (versions / f"{version}.info").write_text(json.dumps({"Version": version}))
    shutil.copyfile(source / "go.mod", versions / f"{version}.mod")
    (versions / "list").write_text(f"{version}\n")
    with ZipFile(versions / f"{version}.zip", "w", ZIP_DEFLATED) as archive:
        for path in sorted(source.rglob("*")):
            if path.is_file():
                archive.write(path, f"{module}@{version}/{path.relative_to(source).as_posix()}")

    project = work / "app"
    project.mkdir()
    environment = os.environ | {
        "GOPROXY": proxy.as_uri(),
        "GOSUMDB": "off",
        "GOMODCACHE": str(work / "modules"),
        "GOWORK": "off",
        "GOFLAGS": "-modcacherw",
        "GONOPROXY": "",
        "GOPRIVATE": "",
        "CGO_ENABLED": "1",
        "CGO_LDFLAGS": "",
    }
    for command in (["go", "mod", "init", "example.com/bowero-native-install"],
                    ["go", "get", f"{module}@{version}"]):
        subprocess.run(command, cwd=project, env=environment, check=True)

    shutil.copyfile(source / "embedded/runtime_test.go", project / "runtime_test.go")
    subprocess.run(
        ["go", "test", "-count=1", "-tags", "bowero_embedded", "."],
        cwd=project, env=environment, check=True,
    )


if __name__ == "__main__":
    main()
