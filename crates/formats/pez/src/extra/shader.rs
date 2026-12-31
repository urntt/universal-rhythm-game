//! Shaders a Phira package brings for its screen effects (D802).
//!
//! Phira runs a package's GLSL ES 1.00 fragment shader over the chart picture, with `uv` across it, the picture as
//! `screenTexture`, and the uniforms `time`, `screenSize`, `UVScale` and those the file sets. A declaration such as
//! `uniform float power; // %0.5%` gives a default. The shader is untrusted, so [`Program::prepare`] reads it
//! first: the picture as the only texture, at most [`MAX_UNIFORMS`] uniforms and no macros with arguments. It then
//! writes the shader for each host, with a counter in every loop that stops all loops of a pixel after
//! [`MAX_WORK`] iterations in all, so no shader can run without end. Both read the uniforms
//! from one array of [`SLOTS`] four-number slots the host fills, the first [`FIRST_PARAM`] with what the host
//! knows. The desktop text is GLSL 4.50 for naga, the web text stays GLSL ES 1.00 for WebGL.

use std::collections::HashMap;

/// The four-number slots of the uniform array.
pub const SLOTS: usize = 32;
/// The first slot of the shader's own uniforms. Slot 0 holds the picture size in pixels, chart time and whether the
/// desktop target is sRGB; slots 1 and 2 are for the desktop's placement of the stage in its frame.
pub const FIRST_PARAM: usize = 3;
/// The most uniforms of the shader's own.
pub const MAX_UNIFORMS: usize = SLOTS - FIRST_PARAM;
/// The longest shader read, in bytes.
pub const MAX_SOURCE: usize = 64 * 1024;
/// The most loop iterations for one pixel, every loop and call counted. Phira's own blur at its default size takes
/// 400, and a pixel of a large stage can afford a few thousand texture reads.
pub const MAX_WORK: u32 = 1024;

/// The type of a uniform.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// `float`
    Float,
    /// `vec2`
    Vec2,
    /// `vec3`
    Vec3,
    /// `vec4`
    Vec4,
    /// `int`
    Int,
    /// `bool`
    Bool,
}

impl Kind {
    fn named(name: &str) -> Option<Self> {
        Some(match name {
            "float" => Self::Float,
            "vec2" => Self::Vec2,
            "vec3" => Self::Vec3,
            "vec4" => Self::Vec4,
            "int" => Self::Int,
            "bool" => Self::Bool,
            _ => return None,
        })
    }

    fn read(self, slot: usize) -> String {
        match self {
            Self::Float => format!("(urg_p[{slot}].x)"),
            Self::Vec2 => format!("(urg_p[{slot}].xy)"),
            Self::Vec3 => format!("(urg_p[{slot}].xyz)"),
            Self::Vec4 => format!("(urg_p[{slot}])"),
            Self::Int => format!("(int(urg_p[{slot}].x))"),
            Self::Bool => format!("(urg_p[{slot}].x != 0.0)"),
        }
    }
}

/// A uniform of the shader's own, read from slot `slot`.
#[derive(Debug, Clone, PartialEq)]
pub struct Param {
    /// Its name.
    pub name: String,
    /// Its type.
    pub kind: Kind,
    /// Its slot in the uniform array.
    pub slot: usize,
    /// Its value when the file sets none: the default in its declaration, or zero.
    pub default: [f32; 4],
}

/// Why a package shader is not drawn.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Rejection {
    /// The package has no such file.
    #[error("the package has no such file")]
    Missing,
    /// Longer than [`MAX_SOURCE`].
    #[error("the shader is longer than {MAX_SOURCE} bytes")]
    TooLong,
    /// Not UTF-8.
    #[error("the shader is not UTF-8 text")]
    NotText,
    /// Something the player does not run, named.
    #[error("the shader uses {0}, which the player does not run")]
    Unsupported(String),
    /// More than [`MAX_UNIFORMS`] uniforms.
    #[error("the shader declares more than {MAX_UNIFORMS} uniforms")]
    TooManyUniforms,
    /// A default the way Phira reads them is not a number of the uniform's type.
    #[error("the default of `{0}` is not a number of its type")]
    Default(String),
}

/// A package shader, ready for both hosts.
#[derive(Debug, Clone, PartialEq)]
pub struct Program {
    /// The uniforms of its own, in slot order.
    pub params: Vec<Param>,
    /// GLSL 4.50 for the desktop. Bindings in group 0: 0 the uniform array, 1 the picture, 2 its sampler. It reads
    /// `uv` at location 0 and writes location 0.
    pub desktop: String,
    /// GLSL ES 1.00 for the web. It reads `uv` and the uniforms `urg_p` and `screenTexture`.
    pub web: String,
}

#[derive(Debug, Clone, PartialEq)]
enum Token {
    Word(String),
    Number(f64),
    Mark(&'static str),
}

const MARKS: [&str; 30] = [
    "<<=", ">>=", "++", "--", "+=", "-=", "*=", "/=", "%=", "<=", ">=", "==", "!=", "&&", "||", "^^", "<<", ">>", "&=",
    "|=", "^=", "(", ")", "{", "}", "[", "]", ";", ",", ".",
];
const SINGLE: &str = "+-*/%<>=!&|^~?:";

// Blank out comments, keeping their line breaks, so offsets stay put.
fn uncomment(source: &str) -> String {
    let bytes = source.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        if bytes[at..].starts_with(b"//") {
            while at < bytes.len() && bytes[at] != b'\n' {
                out.push(b' ');
                at += 1;
            }
        } else if bytes[at..].starts_with(b"/*") {
            let end = source[at + 2..].find("*/").map_or(bytes.len(), |end| at + 2 + end + 2);
            out.extend(bytes[at..end].iter().map(|&b| if b == b'\n' { b'\n' } else { b' ' }));
            at = end;
        } else {
            out.push(bytes[at]);
            at += 1;
        }
    }
    // Only ASCII bytes were replaced, so the text stays UTF-8.
    String::from_utf8(out).unwrap_or_default()
}

struct Line<'a> {
    start: usize,
    text: &'a str,
}

fn lines(text: &str) -> impl Iterator<Item = Line<'_>> {
    let mut start = 0;
    text.split_inclusive('\n').map(move |text| {
        let line = Line { start, text };
        start += text.len();
        line
    })
}

fn tokens(code: &str) -> Result<Vec<(Token, std::ops::Range<usize>)>, Rejection> {
    let bytes = code.as_bytes();
    let mut list = Vec::new();
    let mut at = 0;
    while at < bytes.len() {
        let c = bytes[at];
        if c.is_ascii_whitespace() {
            at += 1;
        } else if c.is_ascii_alphabetic() || c == b'_' {
            let end = at
                + bytes[at..]
                    .iter()
                    .take_while(|b| b.is_ascii_alphanumeric() || **b == b'_')
                    .count();
            list.push((Token::Word(code[at..end].to_owned()), at..end));
            at = end;
        } else if c.is_ascii_digit() || (c == b'.' && bytes.get(at + 1).is_some_and(u8::is_ascii_digit)) {
            let mut end = at;
            while end < bytes.len() {
                let b = bytes[end];
                let exponent_sign = (b == b'+' || b == b'-') && matches!(bytes[end - 1], b'e' | b'E');
                if b.is_ascii_alphanumeric() || b == b'.' || exponent_sign {
                    end += 1;
                } else {
                    break;
                }
            }
            let text = code[at..end].trim_end_matches(['f', 'F', 'u', 'U']);
            let value = if let Some(hex) = text.strip_prefix("0x").or_else(|| text.strip_prefix("0X")) {
                i64::from_str_radix(hex, 16).ok().map(|n| n as f64)
            } else {
                text.parse::<f64>().ok()
            };
            let value = value.ok_or_else(|| Rejection::Unsupported(format!("the number `{}`", &code[at..end])))?;
            list.push((Token::Number(value), at..end));
            at = end;
        } else if let Some(mark) = MARKS.iter().find(|mark| code[at..].starts_with(**mark)) {
            list.push((Token::Mark(mark), at..at + mark.len()));
            at += mark.len();
        } else if let Some(index) = SINGLE.find(c as char) {
            list.push((Token::Mark(&SINGLE[index..=index]), at..at + 1));
            at += 1;
        } else {
            return Err(Rejection::Unsupported(format!("the character `{}`", c as char)));
        }
    }
    Ok(list)
}

fn word(token: Option<&Token>) -> Option<&str> {
    match token {
        Some(Token::Word(word)) => Some(word),
        _ => None,
    }
}

fn is(token: Option<&Token>, mark: &str) -> bool {
    matches!(token, Some(Token::Mark(m)) if *m == mark)
}

// The index after the group opened at `open`.
fn close(list: &[Token], open: usize) -> Result<usize, Rejection> {
    let (start, end) = match list.get(open) {
        Some(Token::Mark("(")) => ("(", ")"),
        Some(Token::Mark("{")) => ("{", "}"),
        Some(Token::Mark("[")) => ("[", "]"),
        // Also a loop or `if` that is the last word of the shader, with nothing after it.
        _ => return Err(Rejection::Unsupported("unbalanced brackets".into())),
    };
    let mut depth = 0usize;
    for (index, token) in list.iter().enumerate().skip(open) {
        if is(Some(token), start) {
            depth += 1;
        } else if is(Some(token), end) {
            depth -= 1;
            if depth == 0 {
                return Ok(index + 1);
            }
        }
    }
    Err(Rejection::Unsupported("unbalanced brackets".into()))
}

// The index after the statement starting at `at`.
fn statement(list: &[Token], at: usize) -> Result<usize, Rejection> {
    match list.get(at) {
        Some(Token::Mark("{")) => close(list, at),
        Some(Token::Word(w)) if w == "for" => statement(list, close(list, at + 1)?),
        Some(Token::Word(w)) if w == "if" => {
            let end = statement(list, close(list, at + 1)?)?;
            if word(list.get(end)) == Some("else") {
                statement(list, end + 1)
            } else {
                Ok(end)
            }
        }
        Some(_) => {
            let mut index = at;
            while index < list.len() {
                match &list[index] {
                    Token::Mark(";") => return Ok(index + 1),
                    Token::Mark("(" | "[" | "{") => index = close(list, index)?,
                    _ => index += 1,
                }
            }
            Err(Rejection::Unsupported("a statement without `;`".into()))
        }
        None => Err(Rejection::Unsupported("a statement without `;`".into())),
    }
}

const PRECISIONS: [&str; 3] = ["lowp", "mediump", "highp"];

#[derive(Default)]
struct Declarations {
    // Byte ranges of the code to leave out, for the desktop and for the web.
    desktop: Vec<std::ops::Range<usize>>,
    web: Vec<std::ops::Range<usize>>,
    uniforms: Vec<(String, Kind)>,
    has_uv: bool,
}

fn declarations(list: &[(Token, std::ops::Range<usize>)]) -> Result<Declarations, Rejection> {
    let tokens: Vec<Token> = list.iter().map(|(token, _)| token.clone()).collect();
    let mut found = Declarations::default();
    let mut at = 0;
    while at < tokens.len() {
        match word(tokens.get(at)) {
            Some(kind @ ("uniform" | "varying" | "attribute" | "precision" | "invariant")) => {
                let end = statement(&tokens, at)?;
                let span = list[at].1.start..list[end - 1].1.end;
                let mut parts = &tokens[at + 1..end - 1];
                if kind == "precision" {
                    found.desktop.push(span);
                    at = end;
                    continue;
                }
                if kind == "attribute" || kind == "invariant" {
                    return Err(Rejection::Unsupported(format!("`{kind}`")));
                }
                if word(parts.first()).is_some_and(|w| PRECISIONS.contains(&w)) {
                    parts = &parts[1..];
                }
                let Some(type_name) = word(parts.first()) else {
                    return Err(Rejection::Unsupported(format!("a `{kind}` declaration")));
                };
                let names: Vec<&[Token]> = parts[1..].split(|token| is(Some(token), ",")).collect();
                for name in names {
                    let [Token::Word(name)] = name else {
                        return Err(Rejection::Unsupported(format!("the `{kind}` declaration of an array")));
                    };
                    match (kind, type_name) {
                        ("varying", "vec2") if name == "uv" => found.has_uv = true,
                        ("varying", _) => return Err(Rejection::Unsupported(format!("the input `{name}`"))),
                        ("uniform", "sampler2D") if name == "screenTexture" => {}
                        ("uniform", _) if type_name.starts_with("sampler") => {
                            return Err(Rejection::Unsupported(format!("the texture `{name}`")));
                        }
                        _ => {
                            let kind = Kind::named(type_name)
                                .ok_or_else(|| Rejection::Unsupported(format!("a uniform of type `{type_name}`")))?;
                            match found.uniforms.iter().find(|(known, _)| known == name) {
                                Some((_, known)) if *known != kind => {
                                    return Err(Rejection::Unsupported(format!("two types for `{name}`")));
                                }
                                Some(_) => {}
                                None => found.uniforms.push((name.clone(), kind)),
                            }
                        }
                    }
                }
                found.desktop.push(span.clone());
                if kind == "uniform" && type_name != "sampler2D" {
                    found.web.push(span);
                }
                at = end;
            }
            _ if is(tokens.get(at), "{") => at = close(&tokens, at)?,
            _ => at += 1,
        }
    }
    Ok(found)
}

// Defaults the way Phira reads them: `uniform TYPE NAME; // %VALUE%` with no qualifier between.
fn defaults(source: &str) -> Result<HashMap<String, [f32; 4]>, Rejection> {
    let mut found = HashMap::new();
    let mut rest = source;
    fn parse(rest: &str) -> Option<(&str, &str, &str)> {
        let text = rest.strip_prefix(|c: char| c.is_whitespace())?.trim_start();
        let type_end = text.find(|c: char| !(c.is_alphanumeric() || c == '_'))?;
        let (type_name, text) = text.split_at(type_end);
        let text = text.strip_prefix(|c: char| c.is_whitespace())?.trim_start();
        let name_end = text.find(|c: char| !(c.is_alphanumeric() || c == '_'))?;
        let (name, text) = text.split_at(name_end);
        let text = text.strip_prefix(';')?;
        let text = text.strip_prefix(|c: char| c.is_whitespace())?.trim_start();
        let text = text.strip_prefix("//")?;
        let text = text.strip_prefix(|c: char| c.is_whitespace())?.trim_start();
        let text = text.strip_prefix('%')?;
        let value_end = text.find('%')?;
        (!type_name.is_empty() && !name.is_empty() && value_end > 0).then_some((type_name, name, &text[..value_end]))
    }
    while let Some(index) = rest.find("uniform") {
        rest = &rest[index + "uniform".len()..];
        let Some((type_name, name, value)) = parse(rest) else {
            continue;
        };
        let numbers: Option<Vec<f32>> = value.split(',').map(|part| part.trim().parse().ok()).collect();
        let width = match type_name {
            "float" => 1,
            "vec2" => 2,
            "vec4" => 4,
            _ => return Err(Rejection::Default(name.to_owned())),
        };
        let numbers = numbers
            .filter(|numbers| numbers.len() == width)
            .ok_or_else(|| Rejection::Default(name.to_owned()))?;
        let mut value = [0.0; 4];
        value[..width].copy_from_slice(&numbers);
        found.insert(name.to_owned(), value);
    }
    Ok(found)
}

struct Directives {
    // `#extension` lines, which GLSL ES needs before any code.
    extensions: Vec<String>,
    // Byte ranges to leave out for each host.
    desktop: Vec<std::ops::Range<usize>>,
    web: Vec<std::ops::Range<usize>>,
}

fn directives(code: &str) -> Result<Directives, Rejection> {
    let mut found = Directives {
        extensions: Vec::new(),
        desktop: Vec::new(),
        web: Vec::new(),
    };
    for line in lines(code) {
        let text = line.text.trim();
        let Some(directive) = text.strip_prefix('#') else {
            continue;
        };
        let span = line.start..line.start + line.text.trim_end_matches('\n').len();
        let directive = directive.trim_start();
        let name_end = directive
            .find(|c: char| !c.is_ascii_alphabetic())
            .unwrap_or(directive.len());
        let (name, rest) = directive.split_at(name_end);
        match name {
            "version" | "pragma" | "line" => {
                found.desktop.push(span.clone());
                found.web.push(span);
            }
            "extension" => {
                found.extensions.push(text.to_owned());
                found.desktop.push(span.clone());
                found.web.push(span);
            }
            "ifdef" | "ifndef" | "if" | "elif" | "else" | "endif" | "undef" => {}
            "define" => {
                let rest = rest.trim_start();
                let name_end = rest
                    .find(|c: char| !(c.is_alphanumeric() || c == '_'))
                    .unwrap_or(rest.len());
                let (macro_name, body) = rest.split_at(name_end);
                if macro_name.is_empty() || body.starts_with('(') {
                    return Err(Rejection::Unsupported("macros with arguments".into()));
                }
                // A macro could hide a loop from the counters.
                let hides_code = tokens(body)?.iter().any(|(token, _)| {
                    matches!(
                        word(Some(token)),
                        Some("for" | "while" | "do" | "if" | "return" | "break")
                    ) || is(Some(token), "{")
                        || is(Some(token), "}")
                        || is(Some(token), ";")
                });
                if hides_code {
                    return Err(Rejection::Unsupported(format!("the macro `{macro_name}`")));
                }
            }
            _ => return Err(Rejection::Unsupported(format!("`#{name}`"))),
        }
    }
    Ok(found)
}

const GUARD: &str = "if (++urg_guard > 1024) break; ";

// Where each loop's body starts and ends, to put a counter at its start.
fn guards(list: &[(Token, std::ops::Range<usize>)]) -> Result<Vec<(usize, String)>, Rejection> {
    let tokens: Vec<Token> = list.iter().map(|(token, _)| token.clone()).collect();
    let mut inserts = Vec::new();
    let mut tails = Vec::new();
    let mut guard = |start: usize| -> Result<(), Rejection> {
        let end = statement(&tokens, start)?;
        if is(tokens.get(start), "{") {
            inserts.push((list[start].1.end, format!(" {GUARD}")));
        } else {
            inserts.push((list[start].1.start, format!("{{ {GUARD}")));
            inserts.push((list[end - 1].1.end, " }".to_owned()));
        }
        Ok(())
    };
    for (at, token) in tokens.iter().enumerate() {
        match word(Some(token)) {
            Some("for") | Some("while") if !tails.contains(&at) => {
                if !is(tokens.get(at + 1), "(") {
                    return Err(Rejection::Unsupported("a malformed loop".into()));
                }
                guard(close(&tokens, at + 1)?)?;
            }
            Some("do") => {
                guard(at + 1)?;
                let end = statement(&tokens, at + 1)?;
                if word(tokens.get(end)) != Some("while") {
                    return Err(Rejection::Unsupported("a malformed loop".into()));
                }
                tails.push(end);
            }
            _ => {}
        }
    }
    Ok(inserts)
}

// The code with the given ranges blanked, keeping line breaks, and text inserted at the given offsets.
fn render(code: &str, ranges: &[std::ops::Range<usize>], inserts: &[(usize, String)]) -> String {
    let mut bytes = code.as_bytes().to_vec();
    for range in ranges {
        for byte in &mut bytes[range.clone()] {
            if *byte != b'\n' {
                *byte = b' ';
            }
        }
    }
    let mut inserts: Vec<_> = inserts.iter().collect();
    inserts.sort_by_key(|(at, _)| *at);
    let mut out = Vec::with_capacity(bytes.len() + inserts.len() * GUARD.len());
    let mut from = 0;
    for (at, text) in inserts {
        out.extend_from_slice(&bytes[from..*at]);
        out.extend_from_slice(text.as_bytes());
        from = *at;
    }
    out.extend_from_slice(&bytes[from..]);
    String::from_utf8(out).unwrap_or_default()
}

// The internal uniforms: what each name Phira provides reads, from slot 0.
fn provided(name: &str) -> Option<(Kind, &'static str)> {
    match name {
        "time" => Some((Kind::Float, "(urg_p[0].z)")),
        "screenSize" => Some((Kind::Vec2, "(urg_p[0].xy)")),
        // The picture covers the whole target, as Phira's chart picture does in a window of its size.
        "UVScale" => Some((Kind::Vec2, "(vec2(1.0))")),
        _ => None,
    }
}

const DESKTOP_HEAD: &str = "#version 450
layout(set = 0, binding = 0, std140) uniform UrgParams { vec4 urg_p[32]; };
layout(set = 0, binding = 1) uniform texture2D urg_t;
layout(set = 0, binding = 2) uniform sampler urg_s;
layout(location = 0) in vec2 urg_uv;
layout(location = 0) out vec4 urg_frag;
vec4 urg_coord;
int urg_guard;
vec3 urg_display(vec3 c) { return mix(c * 12.92, 1.055 * pow(c, vec3(1.0 / 2.4)) - 0.055, step(0.0031308, c)); }
vec3 urg_linear(vec3 c) { return mix(c / 12.92, pow((c + 0.055) / 1.055, vec3(2.4)), step(0.04045, c)); }
vec4 urg_read(vec4 c) { return urg_p[0].w > 0.5 ? vec4(urg_display(c.rgb), c.a) : c; }
// The stage is a part of the frame, upside down from GL's view.
vec4 urg_texture2D(int unit, vec2 c) {
    return urg_read(texture(sampler2D(urg_t, urg_s), urg_p[1].xy + clamp(c, 0.0, 1.0) * urg_p[1].zw));
}
vec4 urg_texture2D(int unit, vec2 c, float bias) {
    return urg_read(texture(sampler2D(urg_t, urg_s), urg_p[1].xy + clamp(c, 0.0, 1.0) * urg_p[1].zw, bias));
}
#define texture2D urg_texture2D
#define sampler2D int
#define screenTexture 0
#define gl_FragColor urg_frag
#define gl_FragCoord urg_coord
#define main urg_main
";

const DESKTOP_TAIL: &str = "
#undef main
#undef gl_FragCoord
#undef gl_FragColor
#undef sampler2D
void main() {
    vec2 urg_local = vec2(gl_FragCoord.x - urg_p[2].x, urg_p[2].y - gl_FragCoord.y);
    if (urg_local.x < 0.0 || urg_local.y < 0.0 || urg_local.x >= urg_p[0].x || urg_local.y >= urg_p[0].y) {
        urg_frag = texture(sampler2D(urg_t, urg_s), gl_FragCoord.xy / urg_p[2].zw);
        return;
    }
    urg_coord = vec4(urg_local, gl_FragCoord.zw);
    urg_frag = vec4(0.0);
    urg_guard = 0;
    urg_main();
    if (urg_p[0].w > 0.5) urg_frag = vec4(urg_linear(clamp(urg_frag.rgb, 0.0, 1.0)), urg_frag.a);
}
";

impl Program {
    /// Check a package shader and write it for both hosts.
    ///
    /// # Errors
    ///
    /// Returns why the shader is not drawn: too long, not text, using something the player does not run, too many
    /// uniforms, or a default Phira would refuse.
    pub fn prepare(bytes: &[u8]) -> Result<Self, Rejection> {
        if bytes.len() > MAX_SOURCE {
            return Err(Rejection::TooLong);
        }
        let source = std::str::from_utf8(bytes).map_err(|_| Rejection::NotText)?;
        let source = source.strip_prefix('\u{feff}').unwrap_or(source).replace("\r\n", "\n");
        let defaults = defaults(&source)?;
        let code = uncomment(&source);
        let found = directives(&code)?;
        let directive_lines: Vec<_> = lines(&code)
            .filter(|line| line.text.trim_start().starts_with('#'))
            .map(|line| line.start..line.start + line.text.len())
            .collect();
        let body = render(&code, &directive_lines, &[]);
        let list = tokens(&body)?;
        for (token, _) in &list {
            if let Some(name @ ("gl_FragData" | "texture2DProj" | "textureCube" | "samplerCube" | "texture2DLod")) =
                word(Some(token))
            {
                return Err(Rejection::Unsupported(format!("`{name}`")));
            }
            if let Some(name) = word(Some(token))
                && (name.starts_with("urg_")
                    || name.starts_with("gl_") && name != "gl_FragColor" && name != "gl_FragCoord")
            {
                return Err(Rejection::Unsupported(format!("`{name}`")));
            }
        }
        let declared = declarations(&list)?;
        let tokens: Vec<Token> = list.iter().map(|(token, _)| token.clone()).collect();
        let has_main = tokens
            .windows(3)
            .any(|w| word(w.first()) == Some("void") && word(w.get(1)) == Some("main") && is(w.get(2), "("));
        if !has_main {
            return Err(Rejection::Unsupported("no `main`".into()));
        }
        let inserts = guards(&list)?;
        let mut params = Vec::new();
        let mut defines = String::new();
        for (name, kind) in &declared.uniforms {
            if let Some((expected, read)) = provided(name) {
                if *kind != expected {
                    return Err(Rejection::Unsupported(format!("`{name}` as another type")));
                }
                defines += &format!("#define {name} {read}\n");
                continue;
            }
            let slot = FIRST_PARAM + params.len();
            if slot >= SLOTS {
                return Err(Rejection::TooManyUniforms);
            }
            defines += &format!("#define {name} {}\n", kind.read(slot));
            params.push(Param {
                name: name.clone(),
                kind: *kind,
                slot,
                default: defaults.get(name).copied().unwrap_or_default(),
            });
        }
        let mut desktop_cut = declared.desktop.clone();
        desktop_cut.extend(found.desktop.iter().cloned());
        let mut web_cut = declared.web.clone();
        web_cut.extend(found.web.iter().cloned());
        let uv = if declared.has_uv { "#define uv urg_uv\n" } else { "" };
        let desktop = format!(
            "{DESKTOP_HEAD}{uv}{defines}{}{DESKTOP_TAIL}",
            render(&code, &desktop_cut, &inserts)
        );
        let extensions: String = found.extensions.iter().map(|line| format!("{line}\n")).collect();
        let web = format!(
            "#version 100\n{extensions}#ifdef GL_FRAGMENT_PRECISION_HIGH\nprecision highp float;\n#else\n\
             precision mediump float;\n#endif\nuniform vec4 urg_p[{SLOTS}];\nint urg_guard;\n{defines}\
             #define main urg_main\n{}\n#undef main\nvoid main() {{ urg_guard = 0; urg_main(); }}\n",
            render(&code, &web_cut, &inserts)
        );
        Ok(Self { params, desktop, web })
    }
}

#[cfg(test)]
mod tests;
