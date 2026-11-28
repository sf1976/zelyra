#!/usr/bin/env python3
from __future__ import annotations

import importlib.util
import tempfile
import unittest
from pathlib import Path


SCRIPT = Path(__file__).with_name("check_no_telemetry.py")
SPEC = importlib.util.spec_from_file_location("check_no_telemetry", SCRIPT)
assert SPEC and SPEC.loader
MODULE = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(MODULE)


class NoTelemetryGateTests(unittest.TestCase):
    def test_accepts_normal_database_and_application_network_dependencies(self) -> None:
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp)
            (root / "Cargo.toml").write_text(
                '[dependencies]\npostgres = "1"\nreqwest = "0.12"\n', encoding="utf-8"
            )
            source = root / "src" / "lib.rs"
            source.parent.mkdir()
            source.write_text('const DB: &str = "postgresql://localhost/db";\n', encoding="utf-8")
            self.assertEqual(MODULE.find_indicators(root), [])

    def test_rejects_known_telemetry_package_from_a_lockfile(self) -> None:
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp)
            (root / "Cargo.lock").write_text(
                '[[package]]\nname = "opentelemetry_sdk"\nversion = "1.0.0"\n',
                encoding="utf-8",
            )
            self.assertTrue(any("opentelemetry_sdk" in item for item in MODULE.find_indicators(root)))

    def test_rejects_known_telemetry_package_from_npm_lockfile(self) -> None:
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp)
            (root / "package-lock.json").write_text(
                '{"packages":{"node_modules/@sentry/core":{"version":"1.0.0"}}}',
                encoding="utf-8",
            )
            self.assertTrue(any("sentry" in item for item in MODULE.find_indicators(root)))

    def test_rejects_explicit_vendor_exporter_configuration(self) -> None:
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp)
            source = root / "src" / "client.ts"
            source.parent.mkdir()
            source.write_text('std::env::var("SENTRY_DSN");\n', encoding="utf-8")
            self.assertTrue(any("SENTRY_DSN" in item for item in MODULE.find_indicators(root)))


if __name__ == "__main__":
    unittest.main()
