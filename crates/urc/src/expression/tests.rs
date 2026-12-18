use super::*;

fn value(source: &str) -> Option<f64> {
    Expression::parse(source).eval(Variables {
        p: 0.5,
        t: 2.0,
        d: 4.0,
        ..Variables::default()
    })
}

fn close(source: &str, expected: f64) {
    let actual = value(source).unwrap_or_else(|| panic!("`{source}` has no value"));
    assert!(
        (actual - expected).abs() < 1e-12,
        "`{source}` is {actual}, not {expected}"
    );
}

#[test]
fn operators_follow_the_usual_precedence() {
    close("1 + 2 * 3", 7.0);
    close("(1 + 2) * 3", 9.0);
    close("2 ^ 3 ^ 2", 512.0);
    close("-2 ^ 2", -4.0);
    close("2 ^ -1", 0.5);
    close("10 - 4 - 3", 3.0);
    close("12 / 3 / 2", 2.0);
    close("+3", 3.0);
    close("1.5e1 + .5", 15.5);
}

#[test]
fn the_remainder_repeats_below_zero() {
    close("7 % 3", 1.0);
    close("-1 % 4", 3.0);
    close("-0.25 % 1", 0.75);
}

#[test]
fn comparisons_give_one_or_zero() {
    close("p < 1", 1.0);
    close("p >= 1", 0.0);
    close("d == 4", 1.0);
    close("d != 4", 0.0);
    close("1 + 1 <= 2", 1.0);
    close("t > p", 1.0);
}

#[test]
fn variables_and_constants_have_their_values() {
    close("p", 0.5);
    close("t", 2.0);
    close("d", 4.0);
    close("pi", std::f64::consts::PI);
    close("tau", std::f64::consts::TAU);
    close("e", std::f64::consts::E);
}

#[test]
fn functions_work_out_their_values() {
    close("sin(pi / 2)", 1.0);
    close("cos(0)", 1.0);
    close("atan2(1, 1)", std::f64::consts::FRAC_PI_4);
    close("abs(-3) + sign(-2) + sign(0)", 2.0);
    close("floor(1.5) + ceil(1.5) + round(2.5)", 6.0);
    close("fract(-0.25)", 0.75);
    close("sqrt(16) + ln(e) + log10(100) + exp(0)", 8.0);
    close("min(3, 1, 2) + max(4)", 5.0);
    close("clamp(5, 0, 1) + clamp(-1, 0, 1)", 1.0);
    close("lerp(10, 20, 0.25)", 12.5);
    close("step(0.5, p) + step(0.6, p)", 1.0);
    close("smoothstep(0, 1, 0.5)", 0.5);
    close("smoothstep(0, 1, 2) + smoothstep(1, 1, 1)", 2.0);
    close("if(p > 0.25, 1, 2)", 1.0);
    close("if(0, 1, 2)", 2.0);
    close("tan(pi / 4) + asin(1) * 2 / pi + acos(1) + atan(1) * 4 / pi", 3.0);
}

#[test]
fn numbers_take_exponents_with_a_sign() {
    close("2e-1 + 1E+1 + 1e0", 11.2);
    // An `e` with no digits after it is not part of the number.
    assert!(Expression::parse("2e").error().is_some());
}

#[test]
fn only_the_taken_branch_of_if_matters() {
    // The other branch would give no finite value.
    close("if(1, 3, ln(-1))", 3.0);
}

#[test]
fn values_that_are_not_finite_give_none() {
    assert_eq!(value("1 / 0"), None);
    assert_eq!(value("sqrt(-1)"), None);
    assert_eq!(value("ln(0)"), None);
}

#[test]
fn mistakes_say_where_they_are() {
    let error = |source: &str| Expression::parse(source).error().cloned();
    assert_eq!(
        error("sin("),
        Some(ExpressionError::Unexpected {
            at: 4,
            found: "the end".to_owned()
        })
    );
    assert_eq!(
        error("1 +* 2"),
        Some(ExpressionError::Unexpected {
            at: 3,
            found: "`*`".to_owned()
        })
    );
    assert_eq!(
        error("(1"),
        Some(ExpressionError::Unexpected {
            at: 2,
            found: "the end".to_owned()
        })
    );
    assert_eq!(
        error("1 2"),
        Some(ExpressionError::Unexpected {
            at: 2,
            found: "`2`".to_owned()
        })
    );
    assert_eq!(
        error("."),
        Some(ExpressionError::Unexpected {
            at: 0,
            found: "`.`".to_owned()
        })
    );
    assert_eq!(
        error("x + 1"),
        Some(ExpressionError::UnknownName {
            at: 0,
            name: "x".to_owned()
        })
    );
    assert_eq!(
        error("noise(p)"),
        Some(ExpressionError::UnknownName {
            at: 0,
            name: "noise".to_owned()
        })
    );
    assert_eq!(
        error("1 + sin(1, 2)"),
        Some(ExpressionError::Arity {
            at: 4,
            name: "sin",
            expected: "one value"
        })
    );
    for (source, name, expected) in [
        ("atan2(1)", "atan2", "two values"),
        ("lerp(1, 2)", "lerp", "three values"),
    ] {
        assert_eq!(
            error(source),
            Some(ExpressionError::Arity { at: 0, name, expected }),
            "{source}"
        );
    }
    assert!(matches!(
        error("min(1 2)"),
        Some(ExpressionError::Unexpected { at: 6, .. })
    ));
    assert_eq!(
        error("max()"),
        Some(ExpressionError::Arity {
            at: 0,
            name: "max",
            expected: "one or more values"
        })
    );
    assert_eq!(
        error(""),
        Some(ExpressionError::Unexpected {
            at: 0,
            found: "the end".to_owned()
        })
    );
    assert_eq!(value("sin("), None);
}

#[test]
fn limits_keep_expressions_small() {
    let long = "1+".repeat(MAX_LENGTH / 2) + "1";
    assert_eq!(Expression::parse(long).error(), Some(&ExpressionError::TooLong));
    let deep = "(".repeat(MAX_DEPTH + 1) + "1" + &")".repeat(MAX_DEPTH + 1);
    assert_eq!(Expression::parse(deep).error(), Some(&ExpressionError::TooDeep));
    let negated = "-".repeat(MAX_DEPTH + 1) + "1";
    assert_eq!(Expression::parse(negated).error(), Some(&ExpressionError::TooDeep));
    let big = vec!["p"; MAX_NODES].join("+");
    assert_eq!(Expression::parse(big).error(), Some(&ExpressionError::TooBig));
    let fits = vec!["p"; MAX_NODES / 2].join("+");
    assert_eq!(Expression::parse(fits).error(), None);
}

#[test]
fn an_expression_reads_and_writes_as_its_text() {
    let expression: Expression = serde_json::from_str(r#""sin(p * tau)""#).unwrap();
    assert_eq!(expression.source(), "sin(p * tau)");
    assert_eq!(serde_json::to_string(&expression).unwrap(), r#""sin(p * tau)""#);
    // One that doesn't parse still reads, so the chart around it does.
    let broken: Expression = serde_json::from_str(r#""sin(""#).unwrap();
    assert!(broken.error().is_some());
    assert_eq!(broken, Expression::parse("sin("));
}

#[test]
fn reactive_names_read_the_song_and_the_game() {
    let inputs = Inputs {
        beat: 12.5,
        combo: 30.0,
        hit: 0.25,
        miss: 3.0,
        level: 0.5,
        low: 0.75,
        mid: 0.25,
        high: 0.125,
        onset: 1.0,
    };
    let variables = Variables {
        inputs,
        ..Variables::default()
    };
    let read = |source: &str| Expression::parse(source).eval(variables);
    assert_eq!(read("b"), Some(12.5));
    assert_eq!(read("combo"), Some(30.0));
    assert_eq!(read("hit + miss"), Some(3.25));
    assert_eq!(read("level + low + mid + high + onset"), Some(2.625));
    // Before any hit, a fading flash is over.
    assert!(Expression::parse("exp(-hit)").eval(Variables::default()).unwrap() < 1e-9);
}

#[test]
fn only_play_makes_an_expression_reactive() {
    for source in ["p", "sin(t * tau) * d", "b % 4", "sin("] {
        assert!(!Expression::parse(source).is_reactive(), "{source}");
    }
    for source in [
        "combo",
        "-hit",
        "1 + miss",
        "max(p, level)",
        "if(onset > 0.5, 1, 0)",
        "low ^ 2",
    ] {
        assert!(Expression::parse(source).is_reactive(), "{source}");
    }
}

#[test]
fn inputs_read_from_json_with_defaults() {
    let inputs: Inputs = serde_json::from_str(r#"{ "b": 4, "combo": 2 }"#).unwrap();
    assert_eq!(inputs.beat, 4.0);
    assert_eq!(inputs.combo, 2.0);
    assert_eq!(inputs.hit, Inputs::NEVER);
    assert!(serde_json::from_str::<Inputs>(r#"{ "beat": 4 }"#).is_err());
}
