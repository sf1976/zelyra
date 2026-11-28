#![no_main]

use libfuzzer_sys::fuzz_target;
use zelyra_lexer::lex;
use zelyra_parser::parse;
use zelyra_runtime::{parse_smt_solver_response, translate_smt_preconditions};

fuzz_target!(|input: &[u8]| {
    if input.len() > 16 * 1024 {
        return;
    }
    let source = String::from_utf8_lossy(input);
    if let Ok(tokens) = lex(&source) {
        if let Ok(program) = parse(&tokens) {
            for function in &program.functions {
                let _ = translate_smt_preconditions(function);
            }
        }
    }
    let _ = parse_smt_solver_response(&source);
});
