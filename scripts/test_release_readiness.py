#!/usr/bin/env python3
"""Tests for the final-release readiness guard."""

from __future__ import annotations

import tempfile
import unittest
from pathlib import Path

from check_release_readiness import (
    RELEASE_PLAN_CHECKLISTS,
    REQUIRED_GATES_040,
    REQUIRED_GATES_050,
    REQUIRED_GATES_100,
    REQUIRED_RELEASE_GATE_IDS,
    candidate_tag,
    unfinished_gates,
)


class ReleaseReadinessTests(unittest.TestCase):
    def test_197_requires_the_frozen_scope_in_both_languages(self) -> None:
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            version = "1.9.7"
            plans = RELEASE_PLAN_CHECKLISTS[version]
            gates = sorted(REQUIRED_RELEASE_GATE_IDS[version])
            items = "".join(f"- [x] `{gate}` Verified evidence\n" for gate in gates)
            # Missing files previously made this version pass unconditionally.
            self.assertTrue(unfinished_gates(root, version))
            for relative_path, heading in plans:
                path = root / relative_path
                path.parent.mkdir(parents=True, exist_ok=True)
                path.write_text(f"{heading}\n\n{items}", encoding="utf-8")
            self.assertEqual(unfinished_gates(root, version), [])
            for relative_path, heading in plans:
                path = root / relative_path
                for gate in gates:
                    with self.subTest(path=relative_path, gate=gate):
                        for changed in (
                            items.replace(f"[x] `{gate}`", f"[ ] `{gate}`"),
                            items.replace(f"[x] `{gate}`", f"[w] `{gate}`"),
                            items.replace(f"- [x] `{gate}` Verified evidence\n", ""),
                            items + f"- [x] `{gate}` Duplicate\n",
                        ):
                            path.write_text(f"{heading}\n\n{changed}", encoding="utf-8")
                            self.assertTrue(unfinished_gates(root, version))
                path.write_text(f"{heading}\n\n{items}", encoding="utf-8")

    def test_198_requires_the_frozen_scope_in_both_languages(self) -> None:
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            version = "1.9.8"
            plans = RELEASE_PLAN_CHECKLISTS[version]
            gates = sorted(REQUIRED_RELEASE_GATE_IDS[version])
            items = "".join(f"- [x] `{gate}` Verified evidence\n" for gate in gates)
            self.assertTrue(unfinished_gates(root, version))
            for relative_path, heading in plans:
                path = root / relative_path
                path.parent.mkdir(parents=True, exist_ok=True)
                path.write_text(f"{heading}\n\n{items}", encoding="utf-8")
            self.assertEqual(unfinished_gates(root, version), [])
            for relative_path, heading in plans:
                path = root / relative_path
                for gate in gates:
                    with self.subTest(path=relative_path, gate=gate):
                        for changed in (
                            items.replace(f"[x] `{gate}`", f"[ ] `{gate}`"),
                            items.replace(f"[x] `{gate}`", f"[w] `{gate}`"),
                            items.replace(f"- [x] `{gate}` Verified evidence\n", ""),
                            items + f"- [x] `{gate}` Duplicate\n",
                            items + "- [x] `unknown-gate` Unrecognized\n",
                        ):
                            path.write_text(f"{heading}\n\n{changed}", encoding="utf-8")
                            self.assertTrue(unfinished_gates(root, version))
                path.write_text(f"{heading}\n\n{items}", encoding="utf-8")

    def test_093_requires_complete_bilingual_release_plan_gates(self) -> None:
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            version = "0.9.3"
            for relative_path, heading in RELEASE_PLAN_CHECKLISTS[version]:
                path = root / relative_path
                path.parent.mkdir(parents=True, exist_ok=True)
                path.write_text(f"{heading}\n\n- [x] Gate passed\n", encoding="utf-8")

            self.assertEqual(unfinished_gates(root, version), [])
            german_path = root / RELEASE_PLAN_CHECKLISTS[version][1][0]
            german_path.write_text("## Release-Gates\n\n- [ ] Gate pending\n", encoding="utf-8")
            self.assertTrue(
                any("release gate is incomplete" in item for item in unfinished_gates(root, version))
            )

    def test_180_requires_each_named_gate_in_both_languages(self) -> None:
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            plans = RELEASE_PLAN_CHECKLISTS["1.8.0"]
            gates = sorted(REQUIRED_RELEASE_GATE_IDS["1.8.0"])
            items = "".join(f"- [x] `{gate}` Verified evidence\n" for gate in gates)
            for relative_path, heading in plans:
                path = root / relative_path
                path.parent.mkdir(parents=True, exist_ok=True)
                path.write_text(f"{heading}\n\n{items}", encoding="utf-8")
            self.assertEqual(unfinished_gates(root, "1.8.0"), [])

            german_path, german_heading = plans[1]
            document = root / german_path
            for altered, expected in [
                (items.replace("- [x] `ci`", "- [ ] `ci`"), "release gate is incomplete"),
                (items.replace("- [x] `ci` Verified evidence\n", ""), "release gate ci missing"),
                (items + "- [x] `ci` Second entry\n", "duplicate release gate id"),
                (items + "- [x] `phony` Made up gate\n", "unknown release gate id"),
            ]:
                document.write_text(f"{german_heading}\n\n{altered}", encoding="utf-8")
                self.assertTrue(
                    any(expected in failure and german_path in failure
                        for failure in unfinished_gates(root, "1.8.0"))
                )

    def test_190_requires_each_named_gate_in_both_languages(self) -> None:
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            plans = RELEASE_PLAN_CHECKLISTS["1.9.0"]
            gates = sorted(REQUIRED_RELEASE_GATE_IDS["1.9.0"])
            items = "".join(f"- [x] `{gate}` Verified evidence\n" for gate in gates)
            for relative_path, heading in plans:
                path = root / relative_path
                path.parent.mkdir(parents=True, exist_ok=True)
                path.write_text(f"{heading}\n\n{items}", encoding="utf-8")
            reviewer_records = {
                "docs/release-readiness/1.9.0-review.de.md": (
                    "Geprüfter Code-Commit: `" + "c" * 40 + "`\n"
                    "Unabhängige externe Sicherheitsprüfung: durchgeführt\n"
                    "Unabhängige Prüfung der Kernsemantik: durchgeführt\n"
                    "Externer Sicherheitsprüfer: Ada Reviewer\n"
                    "Kernsemantikprüfer: Lin Reviewer\n"
                    "Prüfbericht: docs/release-readiness/report.de.md\n"
                ),
                "docs/release-readiness/1.9.0-review.en.md": (
                    "Reviewed code commit: `" + "c" * 40 + "`\n"
                    "Independent external security review: conducted\n"
                    "Independent core-semantics review: conducted\n"
                    "External security reviewer: Ada Reviewer\n"
                    "Core-semantics reviewer: Lin Reviewer\n"
                    "Review report: docs/release-readiness/report.en.md\n"
                ),
            }
            for relative_path, content in reviewer_records.items():
                path = root / relative_path
                path.parent.mkdir(parents=True, exist_ok=True)
                path.write_text(content, encoding="utf-8")
            self.assertEqual(unfinished_gates(root, "1.9.0"), [])

            german_path, german_heading = plans[1]
            document = root / german_path
            for altered, expected in [
                (items.replace("- [x] `ci`", "- [ ] `ci`"), "release gate is incomplete"),
                (items.replace("- [x] `ci` Verified evidence\n", ""), "release gate ci missing"),
                (items + "- [x] `ci` Second entry\n", "duplicate release gate id"),
                (items + "- [x] `phony` Made up gate\n", "unknown release gate id"),
            ]:
                document.write_text(f"{german_heading}\n\n{altered}", encoding="utf-8")
                self.assertTrue(
                    any(expected in failure and german_path in failure
                        for failure in unfinished_gates(root, "1.9.0"))
                )

    def test_191_requires_each_named_gate_in_plans_and_release_notes(self) -> None:
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            plans = RELEASE_PLAN_CHECKLISTS["1.9.1"]
            gates = sorted(REQUIRED_RELEASE_GATE_IDS["1.9.1"])
            items = "".join(f"- [x] `{gate}` Verified evidence\n" for gate in gates)
            for relative_path, heading in plans:
                path = root / relative_path
                path.parent.mkdir(parents=True, exist_ok=True)
                path.write_text(f"{heading}\n\n{items}", encoding="utf-8")

            self.assertEqual(unfinished_gates(root, "1.9.1"), [])
            english_release_notes, heading = plans[2]
            document = root / english_release_notes
            document.write_text(
                f"{heading}\n\n{items.replace('- [x] `db-check`', '- [ ] `db-check')}",
                encoding="utf-8",
            )
            self.assertTrue(
                any(
                    "release gate is incomplete" in failure
                    and english_release_notes in failure
                    for failure in unfinished_gates(root, "1.9.1")
                )
            )

    def test_192_requires_each_named_gate_in_plans_and_release_notes(self) -> None:
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            plans = RELEASE_PLAN_CHECKLISTS["1.9.2"]
            gates = sorted(REQUIRED_RELEASE_GATE_IDS["1.9.2"])
            items = "".join(f"- [x] `{gate}` Verified evidence\n" for gate in gates)
            for relative_path, heading in plans:
                path = root / relative_path
                path.parent.mkdir(parents=True, exist_ok=True)
                path.write_text(f"{heading}\n\n{items}", encoding="utf-8")

            self.assertEqual(unfinished_gates(root, "1.9.2"), [])
            english_release_notes, heading = plans[2]
            document = root / english_release_notes
            document.write_text(
                f"{heading}\n\n{items.replace('- [x] `builtin-shadowing`', '- [ ] `builtin-shadowing')}",
                encoding="utf-8",
            )
            self.assertTrue(
                any(
                    "release gate is incomplete" in failure
                    and english_release_notes in failure
                    for failure in unfinished_gates(root, "1.9.2")
                )
            )

    def test_190_review_waivers_require_bilingual_owner_decision_records(self) -> None:
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            plans = RELEASE_PLAN_CHECKLISTS["1.9.0"]
            gates = sorted(REQUIRED_RELEASE_GATE_IDS["1.9.0"])
            items = "".join(
                f"- [{'w' if gate in {'formal-semantics', 'external-review'} else 'x'}] `{gate}` documented disposition\n"
                for gate in gates
            )
            for relative_path, heading in plans:
                path = root / relative_path
                path.parent.mkdir(parents=True, exist_ok=True)
                path.write_text(f"{heading}\n\n{items}", encoding="utf-8")

            records = {
                "docs/release-readiness/1.9.0-review.de.md": (
                    "Prüfentscheidung: ausdrückliche, vom Projektverantwortlichen genehmigte Release-Ausnahme\n"
                    "Geprüfter Code-Commit: `" + "a" * 40 + "`\n"
                    "Unabhängige externe Sicherheitsprüfung: nicht durchgeführt\n"
                    "Unabhängige Prüfung der Kernsemantik: nicht durchgeführt\n"
                    "Interne adversariale Prüfung: abgeschlossen; nicht unabhängig\n"
                    "Entscheidungsträger: Projektverantwortlicher\n"
                    "Entscheidung: Veröffentlichung von Zelyra 1.9.0 mit ausdrücklich erlassenen unabhängigen Prüfungen\n"
                    "Akzeptiertes Restrisiko: keine externe Sicherheitsprüfung\n"
                    "Verbindliche Nacharbeit: externe Prüfung vor dem nächsten Sicherheitsgrenz-Release\n"
                ),
                "docs/release-readiness/1.9.0-review.en.md": (
                    "Review disposition: explicit project-owner-authorized release exception\n"
                    "Reviewed code commit: `" + "a" * 40 + "`\n"
                    "Independent external security review: not conducted\n"
                    "Independent core-semantics review: not conducted\n"
                    "Internal adversarial review: completed; not independent\n"
                    "Decision authority: project owner\n"
                    "Decision: publish Zelyra 1.9.0 with the independent reviews explicitly waived\n"
                    "Accepted residual risk: no external security review\n"
                    "Mandatory follow-up: external review before the next security-boundary release\n"
                ),
            }
            for relative_path, content in records.items():
                path = root / relative_path
                path.parent.mkdir(parents=True, exist_ok=True)
                path.write_text(content, encoding="utf-8")

            self.assertEqual(unfinished_gates(root, "1.9.0"), [])

            passed_items = items.replace(
                "- [w] `formal-semantics`", "- [x] `formal-semantics`"
            ).replace("- [w] `external-review`", "- [x] `external-review`")
            for relative_path, heading in plans:
                (root / relative_path).write_text(
                    f"{heading}\n\n{passed_items}", encoding="utf-8"
                )
            self.assertTrue(any(
                "marked passed although the record says it was not conducted" in failure
                for failure in unfinished_gates(root, "1.9.0")
            ))

            passed_records = {
                "docs/release-readiness/1.9.0-review.de.md": (
                    "Geprüfter Code-Commit: `" + "b" * 40 + "`\n"
                    "Unabhängige externe Sicherheitsprüfung: durchgeführt\n"
                    "Unabhängige Prüfung der Kernsemantik: durchgeführt\n"
                    "Externer Sicherheitsprüfer: Ada Reviewer\n"
                    "Kernsemantikprüfer: Lin Reviewer\n"
                    "Prüfbericht: docs/release-readiness/report.de.md\n"
                ),
                "docs/release-readiness/1.9.0-review.en.md": (
                    "Reviewed code commit: `" + "b" * 40 + "`\n"
                    "Independent external security review: conducted\n"
                    "Independent core-semantics review: conducted\n"
                    "External security reviewer: Ada Reviewer\n"
                    "Core-semantics reviewer: Lin Reviewer\n"
                    "Review report: docs/release-readiness/report.en.md\n"
                ),
            }
            for relative_path, content in passed_records.items():
                (root / relative_path).write_text(content, encoding="utf-8")
            self.assertEqual(unfinished_gates(root, "1.9.0"), [])
            english_record = root / "docs/release-readiness/1.9.0-review.en.md"
            english_record.write_text(
                passed_records["docs/release-readiness/1.9.0-review.en.md"].replace(
                    "External security reviewer: Ada Reviewer",
                    "External security reviewer: Project owner",
                ),
                encoding="utf-8",
            )
            self.assertTrue(any(
                "not independent" in failure
                for failure in unfinished_gates(root, "1.9.0")
            ))

            for relative_path, heading in plans:
                (root / relative_path).write_text(
                    f"{heading}\n\n{items}", encoding="utf-8"
                )
            for relative_path, content in records.items():
                (root / relative_path).write_text(content, encoding="utf-8")

            english_record = root / "docs/release-readiness/1.9.0-review.en.md"
            english_record.write_text(
                english_record.read_text(encoding="utf-8").replace(
                    "Independent external security review: not conducted",
                    "Independent external security review: conducted",
                ),
                encoding="utf-8",
            )
            self.assertTrue(any(
                "record is incomplete" in failure
                for failure in unfinished_gates(root, "1.9.0")
            ))

            english_record.write_text(records["docs/release-readiness/1.9.0-review.en.md"], encoding="utf-8")
            english_plan = root / plans[0][0]
            english_plan.write_text(
                english_plan.read_text(encoding="utf-8").replace(
                    "- [x] `ci`", "- [w] `ci`"
                ),
                encoding="utf-8",
            )
            self.assertTrue(any(
                "waiver is not allowed" in failure
                for failure in unfinished_gates(root, "1.9.0")
            ))

            english_plan.write_text(
                english_plan.read_text(encoding="utf-8").replace(
                    "- [w] `formal-semantics`", "- [x] `formal-semantics`"
                ),
                encoding="utf-8",
            )
            self.assertTrue(any(
                "review gate status differs" in failure
                for failure in unfinished_gates(root, "1.9.0")
            ))

    def test_non_030_version_has_no_final_gate(self) -> None:
        self.assertEqual(unfinished_gates(Path("."), "0.2.0"), [])

    def test_completed_release_gates_pass_and_future_milestones_stay_blocked(self) -> None:
        root = Path(__file__).resolve().parents[1]
        for version, plans in RELEASE_PLAN_CHECKLISTS.items():
            failures = unfinished_gates(root, version)
            if version in {
                "0.7.0",
                "0.8.0",
                "0.9.0",
                "0.9.3",
                "0.9.5",
                "0.9.6",
                "0.9.8",
                "0.9.9",
                "1.0.6",
                "1.0.7",
                "1.1.0",
                "1.1.5",
                "1.7.0",
                "1.8.0",
                "1.9.0",
                "1.9.1",
                "1.9.2",
                "1.9.7",
            }:
                self.assertEqual(
                    failures,
                    [],
                    f"{version} release gates are ready for publication",
                )
                continue
            if version == "1.9.8" and not failures:
                # This release becomes publication-ready only after its own gates are accepted.
                continue
            self.assertTrue(failures, f"{version} must stay blocked while its gates are open")
            for relative_path, _heading in plans:
                self.assertTrue(
                    any(relative_path in failure for failure in failures),
                    f"{version} must report incomplete gates from {relative_path}",
                )

        failures_100 = unfinished_gates(root, "1.0.0")
        self.assertEqual(failures_100, [], "1.0.0 gates are complete for publication")

    def test_098_and_099_release_scopes_pass_while_100_rechecks_open_gates(self) -> None:
        root = Path(__file__).resolve().parents[1]
        self.assertEqual(unfinished_gates(root, "0.9.8"), [])
        self.assertEqual(unfinished_gates(root, "0.9.9"), [])

        english_carry_over = (
            root / "docs/release-plans/0.9.8.en.md"
        ).read_text(encoding="utf-8")
        german_carry_over = (
            root / "docs/release-plans/0.9.8.de.md"
        ).read_text(encoding="utf-8")
        self.assertIn("## Mandatory 0.9.9 carry-over gates", english_carry_over)
        self.assertIn("## Verbindliche 0.9.9-Übernahmen", german_carry_over)
        self.assertIn("- [x]", english_carry_over.split("## Mandatory 0.9.9 carry-over gates", 1)[1])
        self.assertIn("- [x]", german_carry_over.split("## Verbindliche 0.9.9-Übernahmen", 1)[1])

        failures_100 = unfinished_gates(root, "1.0.0")
        self.assertEqual(
            failures_100,
            [],
            "1.0.0 gates are complete upon candidate acceptance",
        )

    def test_later_milestone_gate_checklists_require_both_languages_and_all_items(self) -> None:
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            version = "0.9.5"
            for relative_path, heading in RELEASE_PLAN_CHECKLISTS[version]:
                path = root / relative_path
                path.parent.mkdir(parents=True, exist_ok=True)
                path.write_text(f"{heading}\n\n- [x] Gate passed\n", encoding="utf-8")
            self.assertEqual(unfinished_gates(root, version), [])

            english_path = root / RELEASE_PLAN_CHECKLISTS[version][0][0]
            english_path.write_text("## Exit criteria\n\n- Gate passed\n", encoding="utf-8")
            self.assertTrue(
                any("not a checklist item" in item for item in unfinished_gates(root, version))
            )

            english_path.unlink()
            self.assertTrue(
                any("missing or unreadable" in item for item in unfinished_gates(root, version))
            )

    def test_106_requires_bilingual_release_gates_and_blocks_an_open_gate(self) -> None:
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            for relative_path, heading in RELEASE_PLAN_CHECKLISTS["1.0.6"]:
                path = root / relative_path
                path.parent.mkdir(parents=True, exist_ok=True)
                path.write_text(f"{heading}\n\n- [x] Verified gate\n", encoding="utf-8")
            self.assertEqual(unfinished_gates(root, "1.0.6"), [])

            english_path = root / RELEASE_PLAN_CHECKLISTS["1.0.6"][0][0]
            english_path.write_text("## Release gates\n\n- [ ] Pending gate\n", encoding="utf-8")
            failures = unfinished_gates(root, "1.0.6")
            self.assertTrue(any("release gate is incomplete" in item for item in failures))

            (root / RELEASE_PLAN_CHECKLISTS["1.0.6"][1][0]).unlink()
            failures = unfinished_gates(root, "1.0.6")
            self.assertTrue(any("missing or unreadable" in item for item in failures))

    def test_107_requires_bilingual_release_gates_and_blocks_an_open_gate(self) -> None:
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            for relative_path, heading in RELEASE_PLAN_CHECKLISTS["1.0.7"]:
                path = root / relative_path
                path.parent.mkdir(parents=True, exist_ok=True)
                path.write_text(f"{heading}\n\n- [x] Verified gate\n", encoding="utf-8")
            self.assertEqual(unfinished_gates(root, "1.0.7"), [])

            english_path = root / RELEASE_PLAN_CHECKLISTS["1.0.7"][0][0]
            english_path.write_text("## Release gates\n\n- [ ] Pending gate\n", encoding="utf-8")
            failures = unfinished_gates(root, "1.0.7")
            self.assertTrue(any("release gate is incomplete" in item for item in failures))

            (root / RELEASE_PLAN_CHECKLISTS["1.0.7"][1][0]).unlink()
            failures = unfinished_gates(root, "1.0.7")
            self.assertTrue(any("missing or unreadable" in item for item in failures))

    def test_110_requires_bilingual_acceptance_and_blocks_unfinished_work(self) -> None:
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            for relative_path, heading in RELEASE_PLAN_CHECKLISTS["1.1.0"]:
                path = root / relative_path
                path.parent.mkdir(parents=True, exist_ok=True)
                path.write_text(f"{heading}\n\n- [x] Verified gate\n", encoding="utf-8")
            self.assertEqual(unfinished_gates(root, "1.1.0"), [])

            english_path = root / RELEASE_PLAN_CHECKLISTS["1.1.0"][0][0]
            english_path.write_text("## Outstanding acceptance\n\n- [ ] Pending gate\n", encoding="utf-8")
            failures = unfinished_gates(root, "1.1.0")
            self.assertTrue(any("release gate is incomplete" in item for item in failures))

            english_path.write_text("## Outstanding acceptance\n\n- [~] Partial gate\n", encoding="utf-8")
            failures = unfinished_gates(root, "1.1.0")
            self.assertTrue(any("release gate is incomplete" in item for item in failures))
            self.assertFalse(any("not a checklist item" in item for item in failures))

            (root / RELEASE_PLAN_CHECKLISTS["1.1.0"][1][0]).unlink()
            failures = unfinished_gates(root, "1.1.0")
            self.assertTrue(any("missing or unreadable" in item for item in failures))

        current_failures = unfinished_gates(Path(__file__).resolve().parents[1], "1.1.0")
        self.assertEqual(current_failures, [], "1.1.0 gates are complete for publication")

    def test_current_030_plan_requires_a_documented_onboarding_deferral(self) -> None:
        root = Path(__file__).resolve().parents[1]
        failures = unfinished_gates(root, "0.3.0")
        self.assertEqual(failures, [])
        decision = (root / "docs/release-readiness/0.3.0-human-gate-decision.en.md").read_text(encoding="utf-8")
        self.assertIn("not conducted for 0.3.0", decision)
        self.assertIn("mandatory release gate for 0.4.0", decision)

    def test_040_plan_records_owner_approved_deferral_without_faking_acceptance(self) -> None:
        root = Path(__file__).resolve().parents[1]
        english = (root / "docs/release-plans/0.4.0.en.md").read_text(encoding="utf-8")
        german = (root / "docs/release-plans/0.4.0.de.md").read_text(encoding="utf-8")
        self.assertIn("- [x] Defer independent human acceptance to 0.5.0", english)
        self.assertIn("- [x] Die unabhängige menschliche Abnahme", german)
        self.assertIn("not conducted", (root / "docs/release-readiness/0.4.0-human-acceptance.en.md").read_text(encoding="utf-8"))
        self.assertIn("nicht durchgeführt", (root / "docs/release-readiness/0.4.0-human-acceptance.de.md").read_text(encoding="utf-8"))

    def test_current_040_record_is_ready_for_stable_tag(self) -> None:
        root = Path(__file__).resolve().parents[1]
        candidate = "97027dea40835781f599b570a97df5b0426bf424"
        self.assertEqual(unfinished_gates(root, "0.4.0"), [])
        self.assertEqual(unfinished_gates(root, "0.4.0", candidate), [])

    def test_all_040_gates_require_bilingual_human_deferral_records(self) -> None:
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            for relative_path, gates in REQUIRED_GATES_040.items():
                path = root / relative_path
                path.parent.mkdir(parents=True, exist_ok=True)
                path.write_text(
                    "\n".join(f"- [x] {marker}" for _, marker in gates),
                    encoding="utf-8",
                )

            records = {
                "docs/release-readiness/0.4.0-human-acceptance.en.md": (
                    "Decision: deferred to 0.5.0\nNot conducted; not a test result.\n"
                    "Decision authority: project owner\n"
                ),
                "docs/release-readiness/0.4.0-human-acceptance.de.md": (
                    "Entscheidung: auf 0.5.0 verschoben\nNicht durchgeführt; kein Testergebnis.\n"
                    "Entscheidungsträger: Projektverantwortlicher\n"
                ),
            }
            for relative_path, content in records.items():
                path = root / relative_path
                path.parent.mkdir(parents=True, exist_ok=True)
                path.write_text(content, encoding="utf-8")

            candidate = root / "docs/release-readiness/0.4.0-candidate-verification.md"
            candidate.write_text(
                "Candidate tag: v0.4.0-rc.1\n"
                "Candidate source commit: " + "a" * 40 + "\n"
                "Linux archive SHA-256: " + "b" * 64 + "\n"
                "Linux SBOM SHA-256: " + "c" * 64 + "\n"
                "Windows archive SHA-256: " + "d" * 64 + "\n"
                "Windows SBOM SHA-256: " + "e" * 64 + "\n"
                "Linux attestation: verified\nWindows attestation: verified\n"
                "Upgrade smoke: passed\nRollback smoke: passed\n",
                encoding="utf-8",
            )

            self.assertEqual(candidate_tag(root, "0.4.0"), "v0.4.0-rc.1")
            self.assertEqual(unfinished_gates(root, "0.4.0"), [])
            self.assertEqual(unfinished_gates(root, "0.4.0", "a" * 40), [])
            self.assertTrue(
                any(
                    "published candidate tag" in failure
                    for failure in unfinished_gates(root, "0.4.0", "b" * 40)
                )
            )

            english = root / "docs/release-readiness/0.4.0-human-acceptance.en.md"
            english.write_text(
                "Decision: deferred to 0.5.0\nNot conducted; not a test result.\n"
                "Decision authority: project owner\nPENDING",
                encoding="utf-8",
            )
            failures = unfinished_gates(root, "0.4.0")
            self.assertTrue(any("contains placeholders" in item for item in failures))

    def test_050_human_acceptance_deferral_requires_a_real_candidate_record(self) -> None:
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            for relative_path, gates in REQUIRED_GATES_050.items():
                path = root / relative_path
                path.parent.mkdir(parents=True, exist_ok=True)
                path.write_text("\n".join(f"- [x] {marker}" for _, marker in gates), encoding="utf-8")
            records = {
                "docs/release-readiness/0.5.0-human-acceptance.en.md": (
                    "Decision: deferred to 1.0.0\nNot conducted; not a test result.\n"
                    "Candidate tag: v0.5.0-rc.1\nCandidate commit: "
                    + "a" * 40
                    + "\nDecision authority: project owner\n"
                ),
                "docs/release-readiness/0.5.0-human-acceptance.de.md": (
                    "Entscheidung: auf 1.0.0 verschoben\n"
                    "Nicht durchgeführt; kein Testergebnis.\n"
                    "Kandidaten-Tag: v0.5.0-rc.1\nKandidaten-Commit: "
                    + "a" * 40
                    + "\nEntscheidungsträger: Projektverantwortlicher\n"
                ),
            }
            for relative_path, content in records.items():
                path = root / relative_path
                path.parent.mkdir(parents=True, exist_ok=True)
                path.write_text(content, encoding="utf-8")
            self.assertEqual(candidate_tag(root, "0.5.0"), "v0.5.0-rc.1")
            self.assertEqual(unfinished_gates(root, "0.5.0", "a" * 40), [])
            self.assertTrue(
                any(
                    "different candidate commit" in failure
                    for failure in unfinished_gates(root, "0.5.0", "b" * 40)
                )
            )
            (root / "docs/release-readiness/0.5.0-human-acceptance.en.md").unlink()
            self.assertTrue(any("record missing" in failure for failure in unfinished_gates(root, "0.5.0")))

    def test_100_human_acceptance_requires_exact_candidate_record(self) -> None:
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            for relative_path, gates in REQUIRED_GATES_100.items():
                path = root / relative_path
                path.parent.mkdir(parents=True, exist_ok=True)
                path.write_text("\n".join(f"- [x] {marker}" for _, marker in gates), encoding="utf-8")
            records = {
                "docs/release-readiness/1.0.0-human-acceptance.en.md": (
                    "Candidate tag: v1.0.0-rc.1\nCandidate commit: "
                    + "a" * 40
                    + "\nStudy completed on: 2026-10-10\nParticipant count: 3\n"
                    "Task outcomes: passed\nInterventions: none\n"
                    "Redacted observations: recorded\nBlockers: none\n"
                    "Decision: accepted\nDecision authority: project owner\n"
                ),
                "docs/release-readiness/1.0.0-human-acceptance.de.md": (
                    "Kandidaten-Tag: v1.0.0-rc.1\nKandidaten-Commit: "
                    + "a" * 40
                    + "\nStudie abgeschlossen am: 10.10.2026\nAnzahl Teilnehmende: 3\n"
                    "Aufgabenergebnisse: bestanden\nEingriffe: keine\n"
                    "Redigierte Beobachtungen: erfasst\nBlockaden: keine\n"
                    "Entscheidung: akzeptiert\nEntscheidungsträger: Projektverantwortlicher\n"
                ),
            }
            for relative_path, content in records.items():
                path = root / relative_path
                path.parent.mkdir(parents=True, exist_ok=True)
                path.write_text(content, encoding="utf-8")
            self.assertEqual(candidate_tag(root, "1.0.0"), "v1.0.0-rc.1")
            self.assertEqual(unfinished_gates(root, "1.0.0", "a" * 40), [])
            self.assertTrue(
                any(
                    "different candidate commit" in failure
                    for failure in unfinished_gates(root, "1.0.0", "b" * 40)
                )
            )

    def test_all_required_gates_can_be_checked(self) -> None:
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            for relative_path, gates in (
                ("docs/release-plans/0.3.0.en.md", (
                    "Defer the independent human onboarding test from 0.3.0 to 0.4.0 by",
                    "Build release binaries and archives for the targets actually supported",
                    "Smoke-test installation and update paths for the published artifacts",
                    "All included P0 issues are fixed or explicitly deferred with a visible",
                    "Installation artifacts, checksums, and update path are verified",
                )),
                ("docs/release-plans/0.3.0.de.md", (
                    "Den unabhängigen menschlichen Einsteigertest für 0.3.0 auf ausdrückliche",
                    "Release-Binärdateien und Archive für die tatsächlich unterstützten",
                    "Installations- und Updatepfad der veröffentlichten Artefakte smoke-testen",
                    "Alle aufgenommenen P0-Fehler behoben oder mit sichtbarer Begründung",
                    "Installationsartefakte, Prüfsummen und Updatepfad geprüft",
                )),
            ):
                path = root / relative_path
                path.parent.mkdir(parents=True, exist_ok=True)
                path.write_text("\n".join(f"- [x] {marker}" for marker in gates), encoding="utf-8")

            records = {
                "docs/release-readiness/0.3.0-human-gate-decision.en.md": (
                    "not conducted for 0.3.0; mandatory release gate for 0.4.0; "
                    "not a test result; Decision authority: project owner"
                ),
                "docs/release-readiness/0.3.0-human-gate-decision.de.md": (
                    "nicht durchgeführt für 0.3.0; verpflichtendes Gate 0.4.0; "
                    "kein Testergebnis; Entscheidungsträger: Projektverantwortlicher"
                ),
            }
            for relative_path, content in records.items():
                path = root / relative_path
                path.parent.mkdir(parents=True, exist_ok=True)
                path.write_text(content, encoding="utf-8")

            self.assertEqual(unfinished_gates(root, "0.3.0"), [])

            for relative_path, without_owner_approval in (
                (
                    "docs/release-readiness/0.3.0-human-gate-decision.en.md",
                    "not conducted for 0.3.0; mandatory release gate for 0.4.0; not a test result",
                ),
                (
                    "docs/release-readiness/0.3.0-human-gate-decision.de.md",
                    "nicht durchgeführt für 0.3.0; verpflichtendes Gate 0.4.0; kein Testergebnis",
                ),
            ):
                (root / relative_path).write_text(
                    without_owner_approval, encoding="utf-8"
                )
                failures = unfinished_gates(root, "0.3.0")
                self.assertTrue(
                    any("decision record incomplete" in failure for failure in failures),
                    f"missing owner approval was accepted in {relative_path}",
                )
                (root / relative_path).write_text(
                    without_owner_approval
                    + (
                        "; Decision authority: project owner"
                        if relative_path.endswith(".en.md")
                        else "; Entscheidungsträger: Projektverantwortlicher"
                    ),
                    encoding="utf-8",
                )

    def test_release_notice_links_to_tag_pinned_decision_records(self) -> None:
        root = Path(__file__).resolve().parents[1]
        workflow = (root / ".github/workflows/release.yml").read_text(
            encoding="utf-8"
        )
        self.assertIn(
            "blob/v0.3.0/docs/release-readiness/0.3.0-human-gate-decision.en.md",
            workflow,
        )
        self.assertIn(
            "blob/v0.3.0/docs/release-readiness/0.3.0-human-gate-decision.de.md",
            workflow,
        )
        self.assertNotIn(
            "blob/main/docs/release-readiness/0.3.0-human-gate-decision", workflow
        )
        self.assertIn(
            "python3 scripts/check_release_readiness.py --version",
            workflow,
        )
        self.assertIn(
            'if [[ "${release_tag}" == "v${package_version}" && "${EVENT_NAME}" != "pull_request" ]]; then',
            workflow,
        )
        self.assertIn('--candidate-commit "${candidate_commit}"', workflow)
        self.assertIn("--print-candidate-tag", workflow)
        self.assertIn("fetch-depth: 0", workflow)
        self.assertIn('"${EVENT_NAME}" != "pull_request"', workflow)
        self.assertIn("docs/release-notes/0.4.0.en.md", workflow)
        self.assertIn("docs/release-notes/0.4.0.de.md", workflow)
        self.assertIn(
            "blob/v0.4.0/docs/release-readiness/0.4.0-human-acceptance.en.md",
            workflow,
        )
        self.assertIn(
            "blob/v0.4.0/docs/release-readiness/0.4.0-human-acceptance.de.md",
            workflow,
        )
        self.assertIn("No independent human acceptance study was conducted for 0.4.0", workflow)
        self.assertIn("deferred to the first major release, 1.0.0", workflow)
        self.assertIn('"${package_version}" == "0.5.0"', workflow)
        self.assertIn("docs/release-readiness/0.5.0-human-acceptance.en.md", workflow)
        self.assertIn(
            "blob/v0.5.0/docs/release-readiness/0.5.0-human-acceptance.en.md",
            workflow,
        )
        self.assertIn(
            "blob/v0.5.0/docs/release-readiness/0.5.0-human-acceptance.de.md",
            workflow,
        )
        self.assertIn('"${package_version}" == "1.0.0"', workflow)
        self.assertIn("docs/release-readiness/1.0.0-human-acceptance.en.md", workflow)
        self.assertIn(
            "blob/v1.0.0/docs/release-readiness/1.0.0-human-acceptance.en.md",
            workflow,
        )

    def test_human_gate_checkbox_without_decision_record_is_blocked(self) -> None:
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            for relative_path, gates in (
                ("docs/release-plans/0.3.0.en.md", (
                    "Defer the independent human onboarding test from 0.3.0 to 0.4.0 by",
                    "Build release binaries and archives for the targets actually supported",
                    "Smoke-test installation and update paths for the published artifacts",
                    "All included P0 issues are fixed or explicitly deferred with a visible",
                    "Installation artifacts, checksums, and update path are verified",
                )),
                ("docs/release-plans/0.3.0.de.md", (
                    "Den unabhängigen menschlichen Einsteigertest für 0.3.0 auf ausdrückliche",
                    "Release-Binärdateien und Archive für die tatsächlich unterstützten",
                    "Installations- und Updatepfad der veröffentlichten Artefakte smoke-testen",
                    "Alle aufgenommenen P0-Fehler behoben oder mit sichtbarer Begründung",
                    "Installationsartefakte, Prüfsummen und Updatepfad geprüft",
                )),
            ):
                path = root / relative_path
                path.parent.mkdir(parents=True, exist_ok=True)
                path.write_text("\n".join(f"- [x] {marker}" for marker in gates), encoding="utf-8")

            failures = unfinished_gates(root, "0.3.0")
            self.assertTrue(any("decision record missing" in failure for failure in failures))


if __name__ == "__main__":
    unittest.main()
