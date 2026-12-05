# Zelyra contribution rules

Zelyra is developed as a statically typed, MariaDB-first language and
platform for database-backed business and web applications. Safety, explicit
effects, SQL validation, readable source code, and reproducible tests are
architectural requirements.

## AI-native development

Zelyra is designed as an AI-native but AI-independent language for
database-backed business applications.

Every architectural and language change must consider:

- deterministic machine-readable compiler output
- stable diagnostic codes
- precise source spans
- explicit types and effects
- minimal hidden context
- safe defaults
- structured project introspection
- semantic change impact
- human-readable source code
- human approval for destructive operations
- vendor-neutral AI tooling
- backwards-compatible versioned machine interfaces

AI-generated code is never trusted merely because it looks plausible. The
compiler, tests and security rules remain authoritative.

Do not weaken diagnostics, type safety, SQL validation, contracts,
capabilities or tests to make generated code pass.

## Digital sovereignty and engineering craft

Digital sovereignty is a core decision criterion for every Zelyra feature,
dependency, default, integration, and public claim. The manifesto in
`docs/MANIFESTO.de.md` and `docs/MANIFESTO.md` describes the product direction;
it must not be presented as proof that every aspiration is already delivered.

Before accepting a design, assess whether it:

- keeps application code, data, and infrastructure under the user's control;
- avoids mandatory cloud accounts and closed providers;
- prohibits telemetry, analytics, crash reporting, and background phone-home
  behavior;
- makes network access and other external effects explicit and reviewable;
- favors local execution, open interfaces, portable data, and replaceable
  dependencies without claiming that Zelyra has zero dependencies;
- preserves a simple default path while making advanced controls optional;
- measures memory, performance, and reliability rather than relying on
  superlatives;
- states exactly what is proven, checked at runtime, unproven, or unsupported.

Do not claim universal mathematical error-freedom, absolute independence,
unrestricted database portability, or peak performance unless the specific
scope is demonstrated and tested. Design-by-contract and the verifier provide
scoped guarantees, not a proof that every application is defect-free.
Telemetry, analytics, crash reporting, and background phone-home behavior are
prohibited; reconsidering that policy requires an explicit change to this core
rule by the project owner. Explicit application network operations are not
telemetry and must remain capability-checked, visible, and reviewable.

Rust is the current bootstrap implementation, not Zelyra's language identity
or a required end-user runtime dependency. Keep the source language and its
semantics independent of Rust, preserve Rust-free installation where
available, and track self-hosting as a long-term direction rather than a
completed capability.

## Working agreement

Before changing a phase, inspect the repository and the relevant bilingual
documentation. Implement syntax, semantic checks, diagnostics, positive and
negative tests, examples, and documentation together. Keep German and English
documentation synchronized. Do not claim a feature is implemented when it is
only a roadmap design.

Risky database operations, capability changes, secret handling, and external
side effects require explicit human-visible boundaries and must never be
silently approved by tooling.

For each milestone, check its effect on data ownership, offline/local use,
external network calls, telemetry, dependency surface, database portability,
resource use, and the accuracy of public guarantees. Record any unmet
sovereignty goal as a limitation or roadmap item.

Every new environment variable or project configuration switch must be added
to `docs/env.md` and `docs/env.en.md` before commit, including its default,
precedence, security classification, affected commands, and tests.

After every completed and tested work package, review both
`docs/ROADMAP.md` and `docs/ROADMAP.de.md`. Update affected statuses and text
in the same change. The roadmap legend maps the existing machine-searchable
markers to `✅` (complete and tested), `🧪` (partial or experimental), `🗺️`
(planned), `◻️` (optional), and `⛔` (documented blocker or deliberate
deferral). Keep the English and German roadmaps semantically synchronized.

### Focused delivery and efficient verification

- Define one bounded work package with a concrete user outcome and observable
  acceptance criteria before implementation. Finish and make existing tested
  work reviewable before opening another development topic.
- Use a runnable end-to-end example to guide the module roadmap: an application
  with multiple cooperating modules, configurable database access through a
  dedicated database module, and an individual module exported as a standalone
  Docker application. Treat this as an acceptance target until demonstrated.
- Implement the missing functionality needed for the current acceptance
  criteria. Record unrelated improvements and new ideas in the backlog instead
  of expanding the active package. Resolve prerequisites and regressions that
  prevent the agreed outcome within the package.
- Bundle related implementation changes into coherent, reviewable subfeatures.
  Run targeted positive and negative tests during development. At completion,
  run the required full Rust checks and the documentation and Docker checks
  applicable to the package. Do not repeat an unchanged successful suite unless
  subsequent changes, failures, or unresolved evidence justify it. Record which
  revision or working-tree state was tested; never reuse stale test evidence.
- Preserve all safety and release gates. Faster delivery must not weaken
  diagnostics, security checks, tests, or acceptance criteria. For instructions
  or prose-only changes, use appropriate diff, consistency, and documentation
  checks rather than rebuilding unaffected compiler or Docker artifacts.
- During an active release PR, keep the PR CI checks needed for implementation
  feedback, but avoid rebuilding cross-platform release artifacts on every
  intermediate commit. Keep release metadata validation on the PR; dispatch a
  candidate artifact build once the non-artifact release gates are accepted,
  verify the candidate and its install/update/rollback path, then create the
  stable tag. Never treat a skipped build or gate as accepted, omit a mandatory
  final check, or publish an unaccepted candidate.
- Update the German and English documentation and roadmap together when the
  package's behavior is settled, before committing the completed package.
  Align affected website content at the milestone, using the established
  publication process and accurately distinguishing released and unreleased
  functionality. Avoid rewriting documentation after every intermediate edit.
- For each completed package, report what now works, what was verified, and
  what remains for the next release. State blockers and limitations explicitly.
  Estimate remaining effort from identified gaps; do not invent speedup claims.

### Release completion protocol

- At the start of a release task, inspect its frozen scope, acceptance criteria,
  release plan, open pull request, CI state, and any existing candidate or
  publication. Preserve that scope unless the project owner changes it.
- Keep the release plan as the durable checklist. For every gate, record a
  clear state (open, in progress, accepted, or blocked) and the evidence and
  revision that support acceptance. Mark whether a gate is mandatory,
  conditional on changed code or release scope, or informational. A skipped
  mandatory check, unbuilt artifact, or unverified path remains open; do not
  infer completion from implementation or from an earlier revision's results.
- When asked to continue, resume from the current checklist and work through
  the remaining release items. Reuse valid evidence and the existing audit; do
  not restart completed work or repeat the full status review without a reason.
  Do not report the release as finished while required items remain, or stop at
  a status summary when implementation work is still authorized and possible.
- Treat follow-up messages such as "continue", "what remains?", or a request
  for progress as steering within the active release task. Preserve its frozen
  scope and keep progressing on the next actionable open item after answering
  briefly. Do not turn a progress question into a pause, a fresh planning
  exercise, or a request for renewed permission for work already authorized.
  Pause only when a required decision, external state change, or genuine
  blocker prevents safe progress; name that dependency and continue independent
  release work where possible.
- Use the smallest set of checks that proves each applicable acceptance
  criterion. Keep every mandatory security, compatibility, data-safety, and
  release check; efficiency does not waive a gate. Avoid rerunning successful
  checks when the relevant code and evidence have not changed; rerun them when
  later changes, failures, or uncertain evidence make them relevant again.
  Prefer targeted local checks during development and one complete applicable
  verification on the final candidate.
- Keep external waiting short and purposeful. Check GitHub and other external
  gate state when it affects the next decision, batch independent read-only
  status lookups, and avoid repeated polling without a state change. While
  required CI or reviews are pending, continue useful authorized work that does
  not depend on them; do not spend the release task waiting when another open
  checklist item can progress.
- Publish only after every mandatory gate is accepted against the final
  candidate, its actual artifacts and install, update, and rollback paths have
  been verified, and the candidate has received final acceptance. Only then
  create/publish the stable release and verify the resulting tag and release
  artifacts. Keep the release marked in progress while any required gate or
  acceptance is outstanding.

Keep implementation files organized around cohesive responsibilities. When a
file grows beyond roughly 8,000 lines, look for bounded feature or layer
extractions that improve navigation and review. Do not split at arbitrary
line counts; keep each resulting module self-contained and discoverable.

## Git workflow

- Create a commit after each completed and tested subfeature.
- Push after each verified milestone or at the latest before a longer pause.
- Open a draft pull request for a feature branch when its first verified
  milestone is pushed. Full CI runs on pull requests, pushes to `main`, release
  tags, and manual dispatch; feature pushes alone do not duplicate the PR run.
  Use manual dispatch when a branch needs CI before a pull request exists.
- Create releases less frequently, only for stable public versions.
- Avoid both oversized aggregate commits and commits for every trivial change.
- Keep commits small, focused, and understandable; do not push unverified
  changes or publish a release merely because a commit was created.

### Branch lifecycle

- Keep `main` releasable and use a focused feature, fix, documentation, or
  chore branch for each independent task.
- Before merging, verify that the branch is clean, tested, and based on the
  current `main` (or has been rebased or merged from it as appropriate).
- Merge only completed work into `main`; do not leave known failing tests or
  unfinished experiments in the branch being merged.
- After a successful merge, push `main` and verify that the remote branch
  points to the merge result.
- Delete the merged local and remote topic branch after the merge. Retain a
  branch only when it contains intentionally unmerged work, is needed for an
  active review, or is explicitly preserved for a release or maintenance
  reason.
- Do not delete `main`, release tags, or a branch that is not demonstrably
  merged. Check `git branch --merged main` and
  `git branch --no-merged main` before cleanup.
- If a branch was merged with squash or rebase, compare its changes with
  `main` before deletion; ancestry alone may not prove equivalence in that
  case.
- Branch deletion is cleanup, not a release. Create or move tags only at the
  separately approved release milestone.
