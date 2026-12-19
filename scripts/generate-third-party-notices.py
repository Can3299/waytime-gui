#!/usr/bin/env python3
"""Generate THIRD_PARTY_NOTICES.md from locked Linux dependencies."""

import json
import subprocess
import sys
from collections import defaultdict
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
TARGET = "x86_64-unknown-linux-gnu"
LICENSE_FILE_PREFIXES = (
    "license",
    "licence",
    "copying",
    "copyright",
    "unlicense",
    "notice",
)


def metadata():
    result = subprocess.run(
        [
            "cargo",
            "metadata",
            "--locked",
            "--format-version",
            "1",
            "--filter-platform",
            TARGET,
        ],
        cwd=ROOT,
        check=True,
        capture_output=True,
        text=True,
    )
    return json.loads(result.stdout)


def license_files(package):
    manifest = Path(package["manifest_path"])
    package_dir = manifest.parent
    candidates = []
    if package.get("license_file"):
        explicit = package_dir / package["license_file"]
        if explicit.is_file():
            candidates.append(explicit)
    for entry in sorted(package_dir.iterdir()):
        if not entry.is_file():
            continue
        lower = entry.name.lower()
        if lower.startswith(LICENSE_FILE_PREFIXES) and entry not in candidates:
            candidates.append(entry)
    result = []
    for path in candidates:
        try:
            text = path.read_text(encoding="utf-8").strip()
        except (UnicodeDecodeError, OSError):
            continue
        if text:
            result.append((path.name, text))
    return result


def main():
    meta = metadata()
    root_id = next(
        pkg["id"]
        for pkg in meta["packages"]
        if pkg["name"] == "waytime-gui" and pkg["source"] is None
    )
    nodes = {node["id"]: node for node in meta["resolve"]["nodes"]}
    reachable = set()
    stack = [root_id]
    while stack:
        package_id = stack.pop()
        if package_id in reachable:
            continue
        reachable.add(package_id)
        stack.extend(nodes[package_id].get("dependencies", []))

    packages = [
        pkg
        for pkg in meta["packages"]
        if pkg["id"] in reachable and pkg["id"] != root_id
    ]
    packages.sort(key=lambda pkg: (pkg["name"].lower(), pkg["version"]))

    # Map license text -> list of packages, so repeated texts are printed once.
    by_text = defaultdict(list)
    missing = []
    inventory = []
    for pkg in packages:
        label = f"{pkg['name']} {pkg['version']}"
        license_id = pkg.get("license") or "UNKNOWN"
        inventory.append((label, license_id, pkg.get("repository") or ""))
        files = license_files(pkg)
        if not files:
            missing.append((label, license_id, pkg.get("repository") or ""))
            continue
        for filename, text in files:
            by_text[text].append(f"{label} ({filename})")

    lines = [
        "# Third-Party Notices",
        "",
        "`waytime-gui` is licensed under the Apache License 2.0 (see `LICENSE`).",
        "Its release binaries statically link the third-party Rust crates listed",
        "below. Each crate remains under its own license; the corresponding",
        "license texts are reproduced here.",
        "",
        f"This file was generated from `Cargo.lock` for `{TARGET}` by",
        "`scripts/generate-third-party-notices.py`.",
        "",
    ]

    if missing:
        lines += [
            "## Components without a bundled license file",
            "",
        ]
        for label, license_id, repository in missing:
            suffix = f" — {repository}" if repository else ""
            lines.append(f"- {label} — `{license_id}`{suffix}")
        lines.append("")

    lines += ["## Dependency inventory", "", "| Crate | SPDX license | Repository |", "| --- | --- | --- |"]
    for label, license_id, repository in inventory:
        repo = f"<{repository}>" if repository else ""
        escaped = license_id.replace("|", "\\|")
        lines.append(f"| {label} | {escaped} | {repo} |")
    lines.append("")

    lines += ["## License texts", ""]
    for index, (text, users) in enumerate(
        sorted(by_text.items(), key=lambda item: sorted(item[1])[0].lower()), start=1
    ):
        lines.append(f"### Notice {index}")
        lines.append("")
        lines.append("Applies to: " + ", ".join(sorted(users)))
        lines.append("")
        lines.append("```text")
        lines.append(text)
        lines.append("```")
        lines.append("")

    output = ROOT / "THIRD_PARTY_NOTICES.md"
    output.write_text("\n".join(lines), encoding="utf-8")
    print(
        f"Wrote {output.relative_to(ROOT)}: {len(packages)} crates, "
        f"{len(by_text)} license texts, {len(missing)} missing license files"
    )


if __name__ == "__main__":
    try:
        main()
    except subprocess.CalledProcessError as error:
        sys.stderr.write(error.stderr)
        sys.exit(error.returncode)
