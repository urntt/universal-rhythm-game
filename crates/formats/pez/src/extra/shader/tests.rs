use super::*;

// Written for these tests in the form Phira expects; not taken from any package.
const TINT: &str = "#version 100
precision mediump float;

varying lowp vec2 uv;
uniform sampler2D screenTexture;
uniform float time;
uniform vec2 screenSize;
uniform float strength; // %0.5%
uniform vec4 tint; // %1.0, 0.5, 0.25, 1.0%
uniform vec2 shift;

#define SAMPLES 4
const int ROUNDS = 3;

vec4 blurred(vec2 at) {
    vec4 sum = vec4(0.0);
    for (int i = 0; i < SAMPLES; i++) {
        sum += texture2D(screenTexture, at + vec2(float(i) / screenSize.x, 0.0));
    }
    return sum / float(SAMPLES);
}

void main() {
    vec4 color = texture2D(screenTexture, uv + shift);
    for (int r = 0; r < ROUNDS; ++r) {
        color = mix(color, blurred(uv), 0.25);
    }
    float wave = 0.5 + 0.5 * sin(time + gl_FragCoord.x * 0.01);
    gl_FragColor = mix(color, color * tint, strength * wave);
}
";

fn shader(body: &str) -> String {
    format!(
        "precision mediump float;\nvarying vec2 uv;\nuniform sampler2D screenTexture;\nvoid main() {{\n{body}\n}}\n"
    )
}

fn rejection(source: &str) -> Rejection {
    Program::prepare(source.as_bytes()).expect_err("rejected")
}

#[test]
fn a_package_shader_reads_its_defaults_and_phiras_uniforms_from_one_array() -> Result<(), Rejection> {
    let program = Program::prepare(TINT.as_bytes())?;
    let params: Vec<_> = program
        .params
        .iter()
        .map(|param| (param.name.as_str(), param.kind, param.slot, param.default))
        .collect();
    assert_eq!(
        params,
        [
            ("strength", Kind::Float, 3, [0.5, 0.0, 0.0, 0.0]),
            ("tint", Kind::Vec4, 4, [1.0, 0.5, 0.25, 1.0]),
            ("shift", Kind::Vec2, 5, [0.0; 4]),
        ]
    );
    for text in [&program.web, &program.desktop] {
        assert!(text.contains("#define strength (urg_p[3].x)"));
        assert!(text.contains("#define time (urg_p[0].z)"));
        assert!(text.contains("#define screenSize (urg_p[0].xy)"));
        assert!(!text.contains("uniform float strength"));
    }
    assert!(program.web.starts_with("#version 100\n"));
    assert_eq!(program.web.matches("#version").count(), 1);
    assert!(program.web.contains("uniform sampler2D screenTexture;"));
    assert!(!program.desktop.contains("sampler2D screenTexture"));
    assert!(program.desktop.contains("#define uv urg_uv"));
    // Line breaks survive, so a compiler's line numbers stay near the package's.
    let code = program.web.split("#define main urg_main\n").nth(1).unwrap_or_default();
    let code = code.split("\n#undef main").next().unwrap_or_default();
    assert_eq!(code.lines().count(), TINT.lines().count());
    Ok(())
}

#[test]
fn every_loop_counts_toward_one_limit_for_the_pixel() -> Result<(), Rejection> {
    assert!(GUARD.contains(&format!("> {MAX_WORK})")));
    let source = shader(
        "float s = 0.0;\nfor (float x = -uv.x; x < uv.y; x++) for (int i = 0; i < 4; i++) s += 1.0;\n\
         int k = 0;\nwhile (k < 3) k++;\ndo { k--; } while (k > 0);\ngl_FragColor = vec4(s);",
    );
    let program = Program::prepare(source.as_bytes())?;
    for text in [&program.web, &program.desktop] {
        assert_eq!(text.matches(GUARD).count(), 4, "{text}");
        assert!(text.contains(&format!(
            "for (float x = -uv.x; x < uv.y; x++) {{ {GUARD}for (int i = 0; i < 4; i++) {{ {GUARD}s += 1.0; }} }}"
        )));
        assert!(text.contains(&format!("while (k < 3) {{ {GUARD}k++; }}")), "{text}");
        assert!(text.contains(&format!("do {{ {GUARD} k--; }} while (k > 0);")));
        assert!(text.contains("urg_guard = 0;"));
    }
    let broken = shader("do k--;");
    assert!(matches!(rejection(&broken), Rejection::Unsupported(_)));
    Ok(())
}

#[test]
fn only_the_picture_and_plain_uniforms_come_in() {
    let other_texture = "uniform sampler2D noise;\nvoid main() { gl_FragColor = texture2D(noise, vec2(0.0)); }";
    assert!(matches!(rejection(other_texture), Rejection::Unsupported(_)));
    let array = "uniform float weights[4];\nvoid main() { gl_FragColor = vec4(weights[0]); }";
    assert!(matches!(rejection(array), Rejection::Unsupported(_)));
    let input = "varying vec4 color;\nvoid main() { gl_FragColor = color; }";
    assert!(matches!(rejection(input), Rejection::Unsupported(_)));
    let function_macro = "#define BLEND(a) (a * 0.5)\nvoid main() { gl_FragColor = vec4(BLEND(1.0)); }";
    assert!(matches!(rejection(function_macro), Rejection::Unsupported(_)));
    let hidden_loop = "#define AGAIN while\nvoid main() { gl_FragColor = vec4(1.0); }";
    assert!(matches!(rejection(hidden_loop), Rejection::Unsupported(_)));
    let ours = "void main() { vec4 urg_p = vec4(1.0); gl_FragColor = urg_p; }";
    assert!(matches!(rejection(ours), Rejection::Unsupported(_)));
    assert_eq!(
        rejection("void helper() {}"),
        Rejection::Unsupported("no `main`".into())
    );
    let many: String = (0..=MAX_UNIFORMS).map(|i| format!("uniform float u{i};\n")).collect();
    assert_eq!(
        rejection(&format!("{many}void main() {{}}")),
        Rejection::TooManyUniforms
    );
    let mistyped = "uniform vec2 time;\nvoid main() { gl_FragColor = vec4(time, 0.0, 1.0); }";
    assert!(matches!(rejection(mistyped), Rejection::Unsupported(_)));
    // Phira refuses a default it cannot read, so the effect is left out there too.
    let bad_default = "uniform vec2 at; // %0.5%\nvoid main() { gl_FragColor = vec4(at, 0.0, 1.0); }";
    assert_eq!(rejection(bad_default), Rejection::Default("at".into()));
    assert_eq!(Program::prepare(&[0xff, 0xfe]), Err(Rejection::NotText));
    assert_eq!(
        Program::prepare(" ".repeat(MAX_SOURCE + 1).as_bytes()),
        Err(Rejection::TooLong)
    );
}

#[test]
fn extensions_lead_the_web_text_and_leave_the_desktop() -> Result<(), Rejection> {
    let source = "#version 100\n#extension GL_OES_standard_derivatives : enable\nprecision mediump float;\n\
                  varying vec2 uv;\nvoid main() { gl_FragColor = vec4(fwidth(uv), 0.0, 1.0); }";
    let program = Program::prepare(source.as_bytes())?;
    assert!(
        program
            .web
            .starts_with("#version 100\n#extension GL_OES_standard_derivatives : enable\n")
    );
    assert!(!program.desktop.contains("#extension"));
    Ok(())
}

#[test]
fn a_loop_or_if_at_the_very_end_is_refused_rather_than_read_past() {
    for tail in ["while (true) for", "for (;;) if", "if (true) for", "do for"] {
        let source = format!("void main() {{ gl_FragColor = vec4(1.0); }} {tail}");
        assert!(matches!(rejection(&source), Rejection::Unsupported(_)), "{tail}");
    }
}
