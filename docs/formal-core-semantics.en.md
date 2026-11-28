# Zelyra 0.1 Core Operational Semantics and SMT Fragment v1

## Purpose and status

Zelyra 1.9.0 adds an optional SMT-LIB 2.6 interface for satisfiability of function preconditions. It supplements the existing verifier, does not replace it, and runs only when `--smt-solver` is explicitly supplied.

Solver answers are not independently certified. `SAT` and `UNSAT` therefore carry evidence class `ASSUMED`; `UNKNOWN`, timeout, solver error, malformed response, and unsupported syntax carry `UNVERIFIED`. No SMT outcome changes the existing verification status or produces `PROVEN`.

This document also fixes the executable core contract used by the AST interpreter. It is a versioned specification aligned with the implementation and conformance tests, not a machine-checked equivalence proof and not an independent security review. An implementation change that differs from these rules requires an explicit language-contract change and compatibility review.

## Executable core semantics

The judgments `ρ ⊢ e ⇓ v` and `ρ ⊢ e ⇑ r` mean that expression `e` in environment `ρ` returns value `v` or stops with runtime error `r`. The AST interpreter is the reference evaluator for this contract (`runtime/src/expression_evaluation.rs`, `runtime/src/statement_execution.rs`, and `runtime/src/function_execution.rs`). Runtime errors are distinct from ordinary `Result::Err` and `Option::None` values.

### Values and arithmetic

- `Int` is a signed 64-bit value in [−2⁶³, 2⁶³−1]; `UInt` is an unsigned 64-bit value in [0, 2⁶⁴−1]. Integer addition, subtraction, multiplication, division, remainder, and unary negation are checked. Overflow, unsigned underflow, division by zero, and `Int::MIN / -1` produce a runtime error; they never wrap.
- `Decimal` is a signed 128-bit coefficient with a fixed scale of 10⁹ (nine fractional decimal places). Addition and subtraction are checked. Multiplication and division use a wider intermediate where required and truncate the scaled quotient toward zero; values outside the coefficient range and division by zero produce a runtime error. Remainder is checked for a zero divisor.
- `Float` uses the runtime's binary64 operations. It may produce infinity or NaN; unlike integer and decimal overflow, those results are not converted to runtime errors by the binary operators. Programs that require finite values must check them explicitly.
- Comparisons require compatible runtime value types. Function values cannot be compared. Invalid operator/type pairs produce runtime errors.

### Evaluation order and control flow

Evaluation is strict and left-to-right unless a rule below says otherwise. Array elements are evaluated in order; each map entry evaluates its key before its value; function arguments are evaluated from first to last; a binary operation evaluates its left operand before its right operand. The first runtime error stops the enclosing expression and later operands are not evaluated.

Boolean `&&` and `||` short-circuit: `false && e` returns `false` without evaluating `e`, and `true || e` returns `true` without evaluating `e`. Otherwise `e` is evaluated and must produce `Bool`. Unary `!` requires `Bool`.

Statements in a block execute in source order in a lexical scope. `if` evaluates one Boolean condition and executes exactly one branch. A `while` loop checks each declared invariant before evaluating the condition and after every executed body, including a body that breaks or continues. A failed invariant is a runtime error; this dynamic check is not a static proof of the invariant. `match` evaluates its scrutinee once and executes the first matching arm. A non-exhaustive match that reaches runtime is an error.

### Calls, contracts, and early return

A call checks its parameter count and runtime argument types, then evaluates each `requires` expression in the parameter environment before entering the body. A false precondition is a runtime error. On normal function completion, the returned value is bound as `result` and every `ensures` expression is evaluated; a false postcondition is a runtime error. Contracts are runtime checks, even when the verifier separately proves a supported subset.

For postfix `?`, `Result::Ok(v)` and `Some(v)` evaluate to `v`. `Result::Err(e)` returns that error value from the current function; `None` returns `None`. The enclosing function must have a matching `Result` or `Option` return type. This propagation is ordinary function control flow, not a runtime error. A runtime error in any operand, contract, or body remains an error and is not converted into `Result::Err` by `?`.

### Database and capability effects

An SQL expression first checks the SQL scope requirements, the required database capability, and tenant binding. In an API session, a checked tenant-scoped query must use the verified session tenant. Only then is the query and its bound parameters submitted to the configured database host service. A host/database failure becomes a runtime error. The database engine, connection, isolation settings, network, and data are part of the execution environment; this specification does not prove their behavior.

Declared function capabilities are checked at calls when the execution context supplies grants. Effectful operations also enforce their operation-specific runtime checks before calling host services. A capability declaration is permission to attempt an effect, not a guarantee that the host service succeeds or that arbitrary external systems are transactional.

An explicit `transaction` groups its supported database operations, including SQL and transactional outbox enqueue, in one database transaction. In a decision transaction, a runtime error or a returned `Result::Err` rolls the transaction back; successful completion commits it. This atomicity applies to the database operations executed by that transaction only. It does not make console output, network requests, files, or arbitrary host effects atomic or exactly-once. Delivery through the outbox/inbox has its own at-least-once and idempotency contract.

### Resource bounds and conformance

Execution can stop with a runtime error when its configured step or call-depth budget is exhausted. A resource-limit failure is not successful evaluation. Conformance evidence is kept in the runtime tests for checked integer boundaries, contracts, short-circuit behavior, `?`, transaction rollback, and backend-specific database interactions. The AST, MIR, and bytecode implementations are not claimed equivalent for all programs; any parity claim is limited to the tests and feature-specific gates that pass for that release.

The rules above specify runtime behavior, not the complete static type system, parser grammar, every standard-library function, concurrency model, scheduler, database dialect, filesystem/network host, or platform behavior. Each unlisted area remains outside this semantics version and must not inherit a proof claim from it.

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
