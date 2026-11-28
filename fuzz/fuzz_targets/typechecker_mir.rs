#![no_main]

use libfuzzer_sys::fuzz_target;
use zelyra_lexer::lex;
use zelyra_parser::parse;
use zelyra_runtime::check;

fuzz_target!(|input: &[u8]| {
    if input.len() > 16 * 1024 {
        return;
    }

    let source = String::from_utf8_lossy(input);
    let Ok(tokens) = lex(&source) else {
        return;
    };
    let Ok(program) = parse(&tokens) else {
        return;
    };

    if check(&program).is_ok() {
        // Successful type checking is the precondition for MIR lowering. A
        // lowering error is an ordinary unsupported-program outcome; panics
        // or hangs are the fuzzer's findings.
        let _ = zelyra_mir::lower(&program);
    }
});
