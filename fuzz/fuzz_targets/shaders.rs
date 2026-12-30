#![no_main]

use libfuzzer_sys::fuzz_target;
use urg_format_pez::extra::shader::{MAX_UNIFORMS, MAX_WORK, Program};

// A Phira package's shader is untrusted text. Checking it must not crash, and an accepted shader keeps to the
// uniform slots, starts both host texts right and guards every loop it keeps (D802).
fuzz_target!(|data: &[u8]| {
    let Ok(program) = Program::prepare(data) else {
        return;
    };
    assert!(program.params.len() <= MAX_UNIFORMS, "too many uniforms accepted");
    assert!(
        program.web.starts_with("#version 100"),
        "the web text lacks its version line"
    );
    assert!(
        program.desktop.starts_with("#version 450"),
        "the desktop text lacks its version line"
    );
    let guard = format!("> {MAX_WORK}) break;");
    for text in [&program.web, &program.desktop] {
        let words = |word: &str| {
            text.split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
                .filter(|token| *token == word)
                .count()
        };
        // Each for and while loop names its keyword once, and a do-while loop names `while` once too.
        assert!(
            text.matches(&guard).count() >= words("for") + words("while"),
            "a loop runs without its guard"
        );
    }
    assert_eq!(
        Program::prepare(data).ok().as_ref(),
        Some(&program),
        "the same shader prepares differently"
    );
});
