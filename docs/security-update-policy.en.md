# Security update and compatibility policy

This binding maintainer policy takes effect with final release `v1.9.0`.
Development and draft builds are unsupported. This policy is not an individual
support or availability SLA.

## Supported versions

- Bug fixes and security updates are provided for the latest stable minor
  version of the active major line.
- The previous stable minor receives critical and high security fixes for 90
  calendar days after its successor is released, when a safe backport can be
  made without changing published contracts.
- The roadmap's `2.0.0` language line receives three years of security
  maintenance after its final release.
- Development branches, unsupported versions, and third-party modules have no
  guaranteed backports; users are directed to upgrade to a supported version.

## Handling reported security issues

- Reports are handled confidentially and are not first published as public
  issues. Private vulnerability reporting is enabled in the GitHub repository;
  the repository endpoint confirms `enabled: true`. Reports can be submitted
  through “Report a vulnerability” in the repository Security section.
- Maintainers acknowledge a report within five business days and provide an
  initial assessment within a further five business days.
- The target for a critical fix is publication within 14 calendar days; for a
  high-severity fix, within 30 calendar days. Medium and low findings are
  scheduled for the next suitable maintenance release.
- If a target cannot be met, the project publishes the affected versions, a
  mitigation, and an updated fix schedule after coordinated disclosure. An
  unresolved critical or high finding blocks a release in the affected scope.

## Compatibility and dependencies

- Security fixes preserve language line `0.1` and do not silently change
  published JSON, proof, package, or deployment contracts. An incompatible
  change requires a new format contract and a documented upgrade path.
- Cargo dependencies are pinned by `Cargo.lock` and checked with `cargo deny
  check` for advisories, licenses, versions, and sources. Browser editor
  dependencies are checked with `npm ci` and `npm audit` against their lockfile.
  Changes must pass the dependency audit gate.
- Published release artifacts ship with checksums and the signatures described
  for that release. A valid signature proves approval by the signing key; it
  does not prove that an artifact is defect-free.
- Security fixes ship as patch releases within the supported minor version.
  Users should install the latest patch in that line.

## Release gates

A release must not be described as security-reviewed if the dependency audit
fails, a known critical or high finding remains open, private reporting is not
configured, or a required independent security review is missing. Internal
review does not substitute for an independent reviewer.
