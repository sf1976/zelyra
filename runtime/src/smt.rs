//! Bounded, deterministic SMT-LIB generation for function preconditions.
//!
//! This deliberately covers only Boolean combinations of integer/Boolean
//! literals, parameters, and comparisons. Solver output is not a proof and must
//! never upgrade the regular verifier's evidence classification.

use std::collections::{BTreeMap, BTreeSet};
use zelyra_ast::{BinaryOp, Expr, ExprKind, Function, Type, UnaryOp};

const MAX_EXPRESSION_NODES: usize = 256;
const MAX_EXPRESSION_DEPTH: usize = 64;
const MAX_QUERY_BYTES: usize = 64 * 1024;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SmtTranslation {
    NoContracts,
    Query(String),
    Unsupported(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SmtSolverResponse {
    Sat,
    Unsat,
    Unknown,
    Malformed,
}

/// Parse the bounded SMT-LIB `check-sat` response. Extra tokens are rejected.
pub fn parse_smt_solver_response(response: &str) -> SmtSolverResponse {
    match response.trim_matches(|character: char| character.is_ascii_whitespace()) {
        "sat" => SmtSolverResponse::Sat,
        "unsat" => SmtSolverResponse::Unsat,
        "unknown" => SmtSolverResponse::Unknown,
        _ => SmtSolverResponse::Malformed,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Sort {
    Bool,
    Int,
}

struct Translator {
    parameters: BTreeMap<String, Sort>,
    referenced: BTreeSet<String>,
    nodes: usize,
}

/// Translate the conjunction of a function's `requires` expressions into a
/// bounded SMT-LIB 2.6 satisfiability query.
///
/// Only `Int`, `UInt`, and `Bool` parameters are supported, and only when they
/// appear in the supported expression fragment. Unsupported expressions are
/// rejected rather than approximated.
pub fn translate_preconditions(function: &Function) -> SmtTranslation {
    if function.requires.is_empty() {
        return SmtTranslation::NoContracts;
    }

    let mut translator = Translator {
        parameters: BTreeMap::new(),
        referenced: BTreeSet::new(),
        nodes: 0,
    };
    for parameter in &function.params {
        let sort = match parameter.ty {
            Type::Int | Type::UInt => Sort::Int,
            Type::Bool => Sort::Bool,
            _ => continue,
        };
        if translator
            .parameters
            .insert(parameter.name.clone(), sort)
            .is_some()
        {
            return SmtTranslation::Unsupported("duplicate parameter name".into());
        }
    }

    let mut predicates = Vec::with_capacity(function.requires.len());
    for expression in &function.requires {
        match translator.expression(expression, 0) {
            Ok((term, Sort::Bool)) => predicates.push(term),
            Ok(_) => {
                return SmtTranslation::Unsupported("a requires expression is not Boolean".into())
            }
            Err(reason) => return SmtTranslation::Unsupported(reason),
        }
    }

    let mut query = String::from("(set-logic QF_LIA)\n");
    for name in &translator.referenced {
        let sort = translator.parameters[name];
        let identifier = smt_identifier(name);
        match sort {
            Sort::Bool => query.push_str(&format!("(declare-const {identifier} Bool)\n")),
            Sort::Int => query.push_str(&format!("(declare-const {identifier} Int)\n")),
        }
        let parameter = function
            .params
            .iter()
            .find(|parameter| parameter.name == *name)
            .expect("referenced name came from a function parameter");
        match parameter.ty {
            Type::Int => query.push_str(&format!(
                "(assert (and (<= (- 9223372036854775808) {identifier}) (<= {identifier} 9223372036854775807)))\n"
            )),
            Type::UInt => query.push_str(&format!(
                "(assert (and (<= 0 {identifier}) (<= {identifier} 18446744073709551615)))\n"
            )),
            _ => {}
        }
    }
    for predicate in predicates {
        query.push_str(&format!("(assert {predicate})\n"));
    }
    query.push_str("(check-sat)\n(exit)\n");
    if query.len() > MAX_QUERY_BYTES {
        return SmtTranslation::Unsupported("generated query exceeds 64 KiB".into());
    }
    SmtTranslation::Query(query)
}

impl Translator {
    fn expression(&mut self, expression: &Expr, depth: usize) -> Result<(String, Sort), String> {
        if depth > MAX_EXPRESSION_DEPTH {
            return Err("expression exceeds the supported depth of 64".into());
        }
        self.nodes += 1;
        if self.nodes > MAX_EXPRESSION_NODES {
            return Err("expression exceeds the supported size of 256 nodes".into());
        }
        match &expression.kind {
            ExprKind::Int(value) => Ok((smt_integer(i128::from(*value)), Sort::Int)),
            ExprKind::UInt(value) => Ok((value.to_string(), Sort::Int)),
            ExprKind::Bool(value) => Ok((value.to_string(), Sort::Bool)),
            ExprKind::Variable(name) => {
                let sort = self
                    .parameters
                    .get(name)
                    .copied()
                    .ok_or_else(|| format!("`{name}` is not a supported scalar parameter"))?;
                self.referenced.insert(name.clone());
                Ok((smt_identifier(name), sort))
            }
            ExprKind::Unary {
                op: UnaryOp::Not,
                expr,
            } => {
                let (term, sort) = self.expression(expr, depth + 1)?;
                if sort != Sort::Bool {
                    return Err("logical negation requires a Boolean operand".into());
                }
                Ok((format!("(not {term})"), Sort::Bool))
            }
            ExprKind::Unary {
                op: UnaryOp::Negate,
                expr,
            } if matches!(&expr.kind, ExprKind::Int(_)) => {
                let ExprKind::Int(value) = &expr.kind else {
                    unreachable!();
                };
                Ok((smt_integer(-i128::from(*value)), Sort::Int))
            }
            ExprKind::Binary { left, op, right } => {
                let (left, left_sort) = self.expression(left, depth + 1)?;
                let (right, right_sort) = self.expression(right, depth + 1)?;
                match op {
                    BinaryOp::And | BinaryOp::Or
                        if left_sort == Sort::Bool && right_sort == Sort::Bool =>
                    {
                        let operator = if *op == BinaryOp::And { "and" } else { "or" };
                        Ok((format!("({operator} {left} {right})"), Sort::Bool))
                    }
                    BinaryOp::Equal | BinaryOp::NotEqual if left_sort == right_sort => {
                        let equality = format!("(= {left} {right})");
                        if *op == BinaryOp::Equal {
                            Ok((equality, Sort::Bool))
                        } else {
                            Ok((format!("(not {equality})"), Sort::Bool))
                        }
                    }
                    BinaryOp::Less
                    | BinaryOp::LessEqual
                    | BinaryOp::Greater
                    | BinaryOp::GreaterEqual
                        if left_sort == Sort::Int && right_sort == Sort::Int =>
                    {
                        let operator = match op {
                            BinaryOp::Less => "<",
                            BinaryOp::LessEqual => "<=",
                            BinaryOp::Greater => ">",
                            BinaryOp::GreaterEqual => ">=",
                            _ => unreachable!(),
                        };
                        Ok((format!("({operator} {left} {right})"), Sort::Bool))
                    }
                    _ => {
                        Err("operator or operand type is outside the supported SMT fragment".into())
                    }
                }
            }
            _ => Err("expression is outside the supported SMT fragment".into()),
        }
    }
}

fn smt_identifier(name: &str) -> String {
    let mut identifier = String::from("v_");
    for byte in name.as_bytes() {
        use std::fmt::Write;
        let _ = write!(identifier, "{byte:02x}");
    }
    identifier
}

fn smt_integer(value: i128) -> String {
    if value < 0 {
        format!("(- {})", value.unsigned_abs())
    } else {
        value.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use zelyra_lexer::lex;
    use zelyra_parser::parse;

    fn function(source: &str) -> Function {
        let program = parse(&lex(source).unwrap()).unwrap();
        program.functions.into_iter().next().unwrap()
    }

    #[test]
    fn translates_bounded_integer_and_boolean_preconditions_deterministically() {
        let function = function(
            "fn transfer(amount: UInt, enabled: Bool) requires { amount > 0 enabled } { }",
        );
        let SmtTranslation::Query(first) = translate_preconditions(&function) else {
            panic!("expected supported query");
        };
        let SmtTranslation::Query(second) = translate_preconditions(&function) else {
            panic!("expected supported query");
        };
        assert_eq!(first, second);
        assert!(first.contains("(declare-const v_616d6f756e74 Int)"));
        assert!(first.contains("(<= 0 v_616d6f756e74)"));
        assert!(first.contains("(declare-const v_656e61626c6564 Bool)"));
        assert!(first.contains("(assert (> v_616d6f756e74 0))"));
        assert!(first.contains("(assert v_656e61626c6564)"));
    }

    #[test]
    fn refuses_calls_arithmetic_and_non_scalar_parameters() {
        let call = function("fn f(x: Int) requires { allowed(x) } { }");
        assert!(matches!(
            translate_preconditions(&call),
            SmtTranslation::Unsupported(_)
        ));

        let arithmetic = function("fn f(x: Int) requires { x + 1 > 0 } { }");
        assert!(matches!(
            translate_preconditions(&arithmetic),
            SmtTranslation::Unsupported(_)
        ));

        let string = function("fn f(x: String) requires { x == \"ok\" } { }");
        assert!(matches!(
            translate_preconditions(&string),
            SmtTranslation::Unsupported(_)
        ));
    }

    #[test]
    fn function_without_requires_has_no_solver_query() {
        let function = function("fn f(x: Int) { }");
        assert_eq!(
            translate_preconditions(&function),
            SmtTranslation::NoContracts
        );
    }

    #[test]
    fn emits_negative_integer_constants_in_smt_lib_syntax() {
        let function = function("fn f(x: Int) requires { x > -1 } { }");
        let SmtTranslation::Query(query) = translate_preconditions(&function) else {
            panic!("expected supported query");
        };
        assert!(query.contains("(assert (> v_78 (- 1)))"));
    }

    #[test]
    fn parses_only_single_complete_solver_responses() {
        assert_eq!(parse_smt_solver_response("sat\n"), SmtSolverResponse::Sat);
        assert_eq!(parse_smt_solver_response("unsat"), SmtSolverResponse::Unsat);
        assert_eq!(
            parse_smt_solver_response("unknown"),
            SmtSolverResponse::Unknown
        );
        assert_eq!(
            parse_smt_solver_response("sat\n(error \"late error\")"),
            SmtSolverResponse::Malformed
        );
        assert_eq!(
            parse_smt_solver_response("\u{00a0}sat\u{00a0}"),
            SmtSolverResponse::Malformed
        );
        assert_eq!(parse_smt_solver_response(""), SmtSolverResponse::Malformed);
    }
}
