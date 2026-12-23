"""Smoke-test chai's patch engines against pinned official Antigravity binaries.

Downloads the pinned Linux x64 App and CLI archives (cached under --fixture-dir),
verifies their checksums, extracts disposable copies and runs the ignored Rust
fixture tests against them. Nothing from the archive is executed or installed.
"""

import argparse
import hashlib
import json
import os
from pathlib import Path
import shutil
import struct
import subprocess
import sys
import tarfile
import tempfile
import urllib.request

ROOT = Path(__file__).resolve().parents[1]
PINS = ROOT / "tests" / "upstream-versions.json"
EXPECTED_TESTS = 4


def verify_digest(path, algorithm, expected):
    with path.open("rb") as source:
        actual = hashlib.file_digest(source, algorithm).hexdigest()
    if actual != expected:
        raise ValueError(f"{path.name}: {algorithm} mismatch: expected {expected}, got {actual}")


def fixture(directory, name, artifact, algorithm):
    path = directory / name
    if path.is_file():
        verify_digest(path, algorithm, artifact[algorithm])
        return path
    with tempfile.TemporaryDirectory(dir=directory) as temporary:
        staged = Path(temporary) / name
        request = urllib.request.Request(
            artifact["url"], headers={"User-Agent": "chai-upstream-fixtures"}
        )
        with urllib.request.urlopen(request, timeout=300) as response, staged.open("wb") as output:
            shutil.copyfileobj(response, output)
        try:
            verify_digest(staged, algorithm, artifact[algorithm])
        except ValueError:
            staged.unlink(missing_ok=True)
            raise
        staged.replace(path)
    return path


def extract_member(archive_path, destination, *suffixes):
    paths = tuple(f"/{suffix}" for suffix in suffixes)
    with tarfile.open(archive_path, "r|gz") as archive:
        for member in archive:
            if not member.isfile():
                continue
            name = f"/{member.name}"
            if name.endswith(paths):
                source = archive.extractfile(member)
                if source is None:
                    continue
                with source, destination.open("wb") as output:
                    shutil.copyfileobj(source, output)
                return
    raise ValueError(f"{archive_path.name}: expected one of {', '.join(suffixes)}")


def verify_asar(path, pin):
    data = path.read_bytes()
    if len(data) < 16 or struct.unpack_from("<I", data, 0)[0] != 4:
        raise ValueError(f"{path.name}: invalid ASAR header")
    payload = struct.unpack_from("<I", data, 4)[0] + 8
    json_len = struct.unpack_from("<I", data, 12)[0]
    header = json.loads(data[16 : 16 + json_len])
    package = header.get("files", {}).get("package.json")
    if not isinstance(package, dict):
        raise ValueError(f"{path.name}: ASAR has no package.json")
    offset = payload + int(package["offset"])
    size = int(package["size"])
    metadata = json.loads(data[offset : offset + size])
    if metadata.get("version") != pin["version"]:
        raise ValueError(f"{path.name}: package.json version {metadata.get('version')!r}")
    if metadata.get("name") != "antigravity":
        raise ValueError(f"{path.name}: unexpected package name {metadata.get('name')!r}")
    verify_digest(path, "sha256", pin["asar_sha256"])
    print(
        f"PASS: App {pin['version']} ASAR hash, version and package metadata",
        flush=True,
    )


def run_fixture_tests(environment, selection="official_", expected=EXPECTED_TESTS):
    command = [
        "cargo",
        "test",
        "--locked",
        "--bin",
        "chai",
        "--",
        "--ignored",
        selection,
        "--nocapture",
    ]
    result = subprocess.run(
        command,
        cwd=ROOT,
        env=environment,
        timeout=300,
        stdout=subprocess.PIPE,
        stderr=subprocess.STDOUT,
        text=True,
        encoding="utf-8",
        errors="replace",
    )
    print(result.stdout, end="", flush=True)
    if result.returncode:
        raise subprocess.CalledProcessError(result.returncode, command)
    if f"test result: ok. {expected} passed;" not in result.stdout:
        raise RuntimeError(f"Expected {expected} official fixture tests to run ({selection})")


def check_version(label, pins, directory):
    app = pins["app"]
    cli = pins["cli"]["linux_amd64"]
    app_archive = fixture(
        directory,
        f"app-{app['version']}-linux-x64.tar.gz",
        app,
        "sha256",
    )
    cli_archive = fixture(
        directory,
        f"cli-{cli['version']}-linux-amd64.tar.gz",
        cli,
        "sha512",
    )
    with tempfile.TemporaryDirectory(prefix=f"chai-upstream-{label}-") as temporary:
        working = Path(temporary)
        asar = working / "app.asar"
        server = working / "language_server"
        cli_binary = working / "agy"
        extract_member(app_archive, asar, "resources/app.asar")
        extract_member(
            app_archive,
            server,
            "resources/bin/language_server",
            "resources/bin/language_server_linux_x64",
        )
        extract_member(cli_archive, cli_binary, "agy", "antigravity")
        verify_asar(asar, app)
        environment = dict(
            os.environ,
            CHAI_REQUIRE_FIXTURES="1",
            CHAI_APP_ASAR_FIXTURE=str(asar),
            CHAI_APP_VERSION=app["version"],
            CHAI_LANGUAGE_SERVER_FIXTURE=str(server),
            CHAI_AGY_FIXTURE=str(cli_binary),
        )
        print(
            f"Official {label}: App {app['version']} / CLI {cli['version']}",
            flush=True,
        )
        run_fixture_tests(environment)
        check_cli_arm64(label, pins, directory)


def check_cli_arm64(label, pins, directory):
    cli = pins["cli"].get("linux_arm64")
    if not cli:
        return
    archive = fixture(
        directory,
        f"cli-{cli['version']}-linux-arm64.tar.gz",
        cli,
        "sha512",
    )
    with tempfile.TemporaryDirectory(prefix=f"chai-upstream-{label}-arm64-") as temporary:
        cli_binary = Path(temporary) / "agy"
        extract_member(archive, cli_binary, "agy", "antigravity")
        environment = dict(
            os.environ,
            CHAI_REQUIRE_FIXTURES="1",
            CHAI_AGY_FIXTURE=str(cli_binary),
        )
        print(
            f"Official {label} arm64: CLI {cli['version']}",
            flush=True,
        )
        run_fixture_tests(environment, selection="official_cli_fixture", expected=2)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--fixture-dir", type=Path, help="Reuse downloaded pinned archives")
    parser.add_argument(
        "--current-only",
        action="store_true",
        help="Test only the current pins instead of current and previous",
    )
    args = parser.parse_args()
    pins = json.loads(PINS.read_text(encoding="utf-8"))
    with tempfile.TemporaryDirectory(prefix="chai-upstream-fixtures-") as temporary:
        directory = (args.fixture_dir or Path(temporary)).resolve()
        directory.mkdir(parents=True, exist_ok=True)
        labels = ("current",) if args.current_only else ("current", "previous")
        for label in labels:
            check_version(label, pins[label], directory)
    return 0


if __name__ == "__main__":
    sys.exit(main())
