# Formal Core Claims and SMT Fragment v1

## Purpose and status

Zelyra 1.9.0 adds an optional SMT-LIB 2.6 interface for satisfiability of function preconditions. It supplements the existing verifier, does not replace it, and runs only when `--smt-solver` is explicitly supplied.

Solver answers are not independently certified. `SAT` and `UNSAT` therefore carry evidence class `ASSUMED`; `UNKNOWN`, timeout, solver error, malformed response, and unsupported syntax carry `UNVERIFIED`. No SMT outcome changes the existing verification status or produces `PROVEN`.

## Supported fragment

A function with `requires` clauses is translated into a satisfiability query for their conjunction. Supported expressions are:

- Boolean literals and `Bool` parameters.
- Integer literals and `Int` or `UInt` parameters.
- `not`, `and`, `or`, equality, and inequality.
- Integer comparisons `<`, `<=`, `>`, and `>=`.

`Int` is bounded inclusively to −2⁶³ through 2⁶³−1, and `UInt` to 0 through 2⁶⁴−1. Parameter names are mapped deterministically to SMT identifiers from their UTF-8 bytes. Only referenced parameters are declared.

Arithmetic, calls, fields, indexes, strings, floating-point values, option/record/array values, and unknown variables are outside the fragment. An expression tree is limited to 256 nodes and 64 levels; generated queries are limited to 64 KiB. Out-of-scope expressions are rejected rather than simplified.

## Execution and trust

The CLI starts no solver without `--smt-solver`. It starts the executable directly, without a shell. Arguments are passed individually with `--smt-solver-arg`. The default timeout is 1,000 ms; accepted values range from 1 through 60,000 ms. Solver output is capped at 64 KiB and must contain exactly `sat`, `unsat`, or `unknown`.

The report records the solver basename, an optional operator-supplied version, timeout, and the trust assumption that the solver and execution environment are trusted. The version is not verified automatically. A solver answer is not an independently checked proof and says nothing about whether a function body satisfies its postconditions. In particular, `SAT` means only that the solver reports the supported precondition set as satisfiable.

With `--json` and an explicitly configured solver, `zelyra verify` returns an object with `schema_version: 1`, the existing `verification` field, and `smt_preconditions`. Without `--smt-solver`, the existing JSON array shape is preserved. Each SMT entry contains the function, status, evidence class, solver name/version, timeout, and trust assumption.

## Out of scope

This fragment does not specify the full Zelyra language. It does not model arithmetic overflow, side effects, error propagation, control flow, loops, database operations, or `ensures`. Even a successful solver run is not a formal correctness claim about program execution. These boundaries remain `ASSUMED` or `UNVERIFIED` until separately formalized and independently checked.
