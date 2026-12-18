"""Report changes to Google's published Antigravity versions and pinned checksums.

Reads tests/upstream-versions.json and compares its pins with the download
page, the CLI manifest service and the VS Code extension registries. Exits
non-zero on drift or a fetch error; --json-out writes a machine-readable report.
"""

import argparse
import json
from pathlib import Path
import re
import sys
import urllib.parse
import urllib.request

ROOT = Path(__file__).resolve().parents[1]
PINS = ROOT / "tests" / "upstream-versions.json"
CLI_MANIFESTS = "https://antigravity-cli-auto-updater-974169037036.us-central1.run.app/manifests/"
CLI_FIELDS = ("version", "url", "sha512")
OPENVSX_API = "https://open-vsx.org/api"
MARKETPLACE_QUERY_URL = "https://marketplace.visualstudio.com/_apis/public/gallery/extensionquery"
USER_AGENT = "chai-upstream-monitor"
SEMVER = re.compile(r"^\d+\.\d+\.\d+(?:[-+][0-9A-Za-z.-]+)?$")


def read(url, *, data=None, headers=None, timeout=30):
    request_headers = {"User-Agent": USER_AGENT}
    if headers:
        request_headers.update(headers)
    request = urllib.request.Request(url, data=data, headers=request_headers)
    with urllib.request.urlopen(request, timeout=timeout) as response:
        return response.read().decode("utf-8")


def openvsx_version(extension_id, reader=read):
    if "." not in extension_id:
        raise ValueError(f"invalid extension id: {extension_id!r}")
    publisher, name = extension_id.split(".", 1)
    url = (
        f"{OPENVSX_API}/"
        f"{urllib.parse.quote(publisher, safe='')}/"
        f"{urllib.parse.quote(name, safe='')}"
    )
    payload = json.loads(reader(url, headers={"Accept": "application/json"}))
    if not isinstance(payload, dict) or payload.get("error"):
        raise ValueError(f"OpenVSX error: {payload!r}")
    version = payload.get("version")
    if not isinstance(version, str) or not SEMVER.fullmatch(version):
        raise ValueError(f"invalid OpenVSX version: {version!r}")
    return version


def marketplace_version(extension_id, reader=read):
    body = json.dumps(
        {
            "filters": [{"criteria": [{"filterType": 7, "value": extension_id}]}],
            "flags": 16,
        }
    ).encode("utf-8")
    payload = reader(
        MARKETPLACE_QUERY_URL,
        data=body,
        headers={
            "Content-Type": "application/json",
            "Accept": "application/json;api-version=3.0-preview.1",
        },
    )
    data = json.loads(payload)
    results = data.get("results") if isinstance(data, dict) else None
    if not isinstance(results, list) or not results:
        raise ValueError("empty Marketplace results")
    extensions = results[0].get("extensions") if isinstance(results[0], dict) else None
    if not isinstance(extensions, list):
        raise ValueError("Marketplace extension list is missing")
    target = extension_id.lower()
    for extension in extensions:
        if not isinstance(extension, dict):
            continue
        publisher = (extension.get("publisher") or {}).get("publisherName", "")
        name = extension.get("extensionName", "")
        if f"{publisher}.{name}".lower() != target:
            continue
        versions = extension.get("versions")
        if not isinstance(versions, list) or not versions or not isinstance(versions[0], dict):
            raise ValueError("Marketplace extension has no version")
        version = versions[0].get("version")
        if not isinstance(version, str) or not SEMVER.fullmatch(version):
            raise ValueError(f"invalid Marketplace version: {version!r}")
        return version
    raise ValueError(f"extension {extension_id} is absent from Marketplace")


def check_extension(pin):
    extension_id = pin["id"]
    expected = pin["version"]
    sources = pin.get("sources") or ["openvsx", "marketplace"]
    fetchers = {"openvsx": openvsx_version, "marketplace": marketplace_version}
    observed = {}
    errors = {}
    for source in sources:
        fetcher = fetchers.get(source)
        if fetcher is None:
            errors[source] = f"unknown source {source!r}"
            continue
        try:
            observed[source] = fetcher(extension_id)
        except (OSError, ValueError, KeyError, TypeError, IndexError) as error:
            errors[source] = str(error)
    if not observed:
        detail = "; ".join(f"{source}: {error}" for source, error in errors.items())
        return "ERROR", f"ERROR VSCODE_EXTENSION ({extension_id}): {detail}"
    summary = ", ".join(f"{source}={version}" for source, version in observed.items())
    if set(observed.values()) == {expected}:
        return "PASS", f"PASS VSCODE_EXTENSION ({extension_id}): {expected} ({summary})"
    return (
        "CHANGED",
        f"CHANGED VSCODE_EXTENSION ({extension_id}): pinned {expected}; published {summary}",
    )


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--json-out", type=Path, help="Write a JSON summary to this path")
    parser.add_argument("--self-test", action="store_true", help="Run the offline parser check")
    args = parser.parse_args()
    if args.self_test:
        assert openvsx_version("google.google-antigravity", lambda *_a, **_k: '{"version":"1.14.0"}') == "1.14.0"
        print("PASS self-test")
        return 0

    pins = json.loads(PINS.read_text(encoding="utf-8"))
    current = pins["current"]
    lines = []
    changed = []
    errors = []

    try:
        page = read(pins["source"])
    except (OSError, ValueError) as error:
        line = f"ERROR App/IDE download page: {error}"
        lines.append(line)
        errors.append(line)
    else:
        for product, fragment in (("app", "antigravity-hub"), ("ide", "antigravity/stable")):
            versions = set(re.findall(re.escape(fragment) + r"/(\d+\.\d+\.\d+)-", page))
            pin = current[product]
            expected = pin["version"]
            published = ", ".join(sorted(versions)) or "no versions found"
            matched = versions == {expected} and pin["url"] in page
            result = "PASS" if matched else "CHANGED" if versions else "ERROR"
            suffix = "" if pin["url"] in page else "; pinned Linux x64 download absent"
            line = f"{result} {product.upper()}: pinned {expected}; published {published}{suffix}"
            lines.append(line)
            if result == "CHANGED":
                changed.append(line)
            elif result == "ERROR":
                errors.append(line)

    for platform, expected in current["cli"].items():
        try:
            actual = json.loads(read(f"{CLI_MANIFESTS}{platform}.json"))
            if not isinstance(actual, dict) or not all(
                isinstance(actual.get(key), str) for key in CLI_FIELDS
            ):
                raise ValueError("missing version, URL or SHA-512")
        except (OSError, ValueError) as error:
            line = f"ERROR CLI {platform}: {error}"
            lines.append(line)
            errors.append(line)
            continue
        fields = [key for key in CLI_FIELDS if actual[key] != expected[key]]
        if fields:
            line = (
                f"CHANGED CLI {platform}: pinned {expected['version']}; "
                f"published {actual['version']}; changed {', '.join(fields)}"
            )
            lines.append(line)
            changed.append(line)
        else:
            lines.append(f"PASS CLI {platform}: {actual['version']}")

    if "vscode_extension" in current:
        status, line = check_extension(current["vscode_extension"])
        lines.append(line)
        if status == "CHANGED":
            changed.append(line)
        elif status == "ERROR":
            errors.append(line)

    report = "\n".join(lines)
    print(report)
    if args.json_out:
        args.json_out.parent.mkdir(parents=True, exist_ok=True)
        payload = {
            "has_changes": bool(changed),
            "has_errors": bool(errors),
            "changed": changed,
            "errors": errors,
            "lines": lines,
            "report": report,
        }
        args.json_out.write_text(json.dumps(payload, indent=2) + "\n", encoding="utf-8")
    return int(bool(changed or errors))


if __name__ == "__main__":
    sys.exit(main())
