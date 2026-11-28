#!/usr/bin/env python3
"""Static guard against known telemetry SDKs and explicit telemetry wiring.

This check deliberately does not prohibit ordinary networking: database drivers,
application HTTP clients, and package registries need it. It detects known SDK
dependencies plus common vendor endpoint and exporter configuration markers.
It is a regression guard, not proof that arbitrary code never transmits data.
"""

from __future__ import annotations

import argparse
import os
import re
import sys
from pathlib import Path


FORBIDDEN_PACKAGES = re.compile(
    r"(?i)(?<![a-z0-9_-])(?:opentelemetry(?:[_-][a-z0-9_-]+)?|"
    r"tracing-opentelemetry|sentry(?:[_-][a-z0-9_-]+)?|posthog(?:[_-][a-z0-9_-]+)?|"
    r"segment(?:[_-][a-z0-9_-]+)?|mixpanel(?:[_-][a-z0-9_-]+)?|"
    r"amplitude(?:[_-][a-z0-9_-]+)?|honeycomb(?:[_-][a-z0-9_-]+)?|"
    r"datadog(?:[_-][a-z0-9_-]+)?)(?![a-z0-9_-])"
)
FORBIDDEN_MARKERS = re.compile(
    r"(?i)(?:SENTRY_DSN|SENTRY_AUTH_TOKEN|OTEL_(?:EXPORTER|SERVICE|SDK)|"
    r"OPENTELEMETRY_ENDPOINT|POSTHOG_(?:API_KEY|HOST)|MIXPANEL_TOKEN|"
    r"AMPLITUDE_API_KEY|HONEYCOMB_API_KEY|DD_API_KEY|DATADOG_SITE|"
    r"https?://[^\s\"']*(?:sentry\.io|posthog\.[^/\s]+|mixpanel\.com|"
    r"amplitude\.com|honeycomb\.io|datadoghq\.[^/\s]+))"
)
DEPENDENCY_MANIFESTS = {"Cargo.toml", "Cargo.lock", "package.json", "package-lock.json"}
SOURCE_SUFFIXES = {".rs", ".js", ".mjs", ".cjs", ".ts", ".tsx", ".py", ".php"}
EXCLUDED_DIRECTORIES = {".git", "target", "node_modules", "vendor", ".venv", "venv"}
SELF_REFERENTIAL_SOURCE = {
    Path("scripts/check_no_telemetry.py"),
    Path("scripts/test_no_telemetry.py"),
}


def source_files(root: Path):
    for directory, child_directories, file_names in os.walk(root):
        child_directories[:] = [
            name for name in child_directories if name not in EXCLUDED_DIRECTORIES
        ]
        for file_name in file_names:
            path = Path(directory) / file_name
            if file_name in DEPENDENCY_MANIFESTS or path.suffix in SOURCE_SUFFIXES:
                yield path


def find_indicators(root: Path) -> list[str]:
    findings: list[str] = []
    for path in sorted(source_files(root)):
        content = path.read_text(encoding="utf-8")
        relative_path = path.relative_to(root)
        if path.name in DEPENDENCY_MANIFESTS:
            for match in FORBIDDEN_PACKAGES.finditer(content):
                line = content.count("\n", 0, match.start()) + 1
                findings.append(
                    f"{relative_path}:{line}: telemetry package `{match.group()}`"
                )
        elif path.suffix in SOURCE_SUFFIXES and relative_path not in SELF_REFERENTIAL_SOURCE:
            for match in FORBIDDEN_MARKERS.finditer(content):
                line = content.count("\n", 0, match.start()) + 1
                findings.append(
                    f"{relative_path}:{line}: telemetry configuration marker `{match.group()}`"
                )
    return findings


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("root", nargs="?", type=Path, default=Path(__file__).resolve().parents[1])
    args = parser.parse_args()
    findings = find_indicators(args.root.resolve())
    if findings:
        print("Known telemetry indicators found:", file=sys.stderr)
        print("\n".join(f"- {finding}" for finding in findings), file=sys.stderr)
        return 1
    print("No known telemetry SDKs or explicit vendor configuration found.")
    print("Scope: static indicator check; arbitrary application networking is not analyzed.")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
