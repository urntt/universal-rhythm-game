//! Math expressions that shape an animation (D220), as VISION's visual effects and animation allow for periodic
//! motion: an event's easing can be a formula of its progress instead of a fixed curve.
//!
//! The language is small and safe to run on any chart: numbers, the variables `p` (progress from 0 to 1), `t`
//! (beats since the event started) and `d` (the event's length in beats), the constants `pi`, `tau` and `e`, the
//! operators `+ - * / % ^` (`%` is the floored remainder, so it repeats cleanly below zero, and `^` is a power that
//! groups to the right), comparisons that give 1 or 0, and these functions:
//!
//! | Function | Value |
//! | --- | --- |
//! | `sin`, `cos`, `tan`, `asin`, `acos`, `atan`, `atan2(y, x)` | Trigonometry, in radians |
//! | `abs`, `sign`, `floor`, `ceil`, `round`, `fract` | Rounding and sign |
//! | `sqrt`, `exp`, `ln`, `log10` | Roots, powers and logarithms |
//! | `min`, `max` | The least or greatest of one or more values |
//! | `clamp(x, low, high)`, `lerp(a, b, f)`, `step(edge, x)`, `smoothstep(low, high, x)` | Shaping |
//! | `if(condition, then, else)` | `then` when `condition` is not 0 |
//!
//! Animations can also follow the song and the game (D223), as VISION asks of them: `b` is the song's beat, `combo`
//! the current combo, `hit` and `miss` the beats since the last hit and the last miss ([`Inputs::NEVER`] before the
//! first), and `level`, `low`, `mid`, `high` and `onset` the music's loudness, its three bands and how sharply a
//! sound starts, each from 0 to 1. Anything without a game or a song to follow, such as a chart writer, sees
//! [`Inputs::default`], where the music is silent and nothing has been hit or missed; [`Expression::is_reactive`]
//! tells such places that the value will differ in play.
//!
//! There are no loops, assignments or calls out, and [`MAX_LENGTH`], [`MAX_DEPTH`] and [`MAX_NODES`] bound how long
//! any expression takes.
//!
//! ```
//! use urg_urc::expression::{Expression, Inputs, Variables};
//!
//! // Swing between `from` and `to` four times over the event.
//! let wave = Expression::parse("(1 - cos(p * tau * 4)) / 2");
//! let variables = Variables { p: 0.125, t: 0.5, d: 4.0, ..Variables::default() };
//! assert_eq!(wave.eval(variables), Some(1.0));
//! assert!(Expression::parse("sin(").error().is_some());
//!
//! // Flash when a note is hit, fading over a quarter beat.
//! let flash = Expression::parse("exp(-hit * 16)");
//! assert!(flash.is_reactive());
//! let inputs = Inputs { hit: 0.0, ..Inputs::default() };
//! assert_eq!(flash.eval(Variables { inputs, ..Variables::default() }), Some(1.0));
//! assert!(flash.eval(Variables::default()).unwrap() < 1e-9);
//! ```

use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// The longest expression, in bytes.
pub const MAX_LENGTH: usize = 1024;

/// How deeply an expression may nest.
pub const MAX_DEPTH: usize = 32;

/// The most numbers, names, operators and calls an expression may have.
pub const MAX_NODES: usize = 256;

/// The values an expression is evaluated with.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Variables {
    /// Progress through the event, from 0 to 1.
    pub p: f64,
    /// Beats since the event started.
    pub t: f64,
    /// The event's length in beats.
    pub d: f64,
    /// What the song and the game are doing.
    pub inputs: Inputs,
}

/// What the song and the game are doing when an expression is evaluated, for animations that react to them.
///
/// The default is the song's first beat, in silence, with nothing hit or missed yet.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Inputs {
    /// The song's beat, `b`.
    #[serde(rename = "b")]
    pub beat: f64,
    /// The current combo.
    pub combo: f64,
    /// Beats since the last hit, or [`Inputs::NEVER`].
    pub hit: f64,
    /// Beats since the last miss, or [`Inputs::NEVER`].
    pub miss: f64,
    /// The music's loudness, from 0 (silent) to 1.
    pub level: f64,
    /// The level of the low band, below 250 Hz.
    pub low: f64,
    /// The level of the middle band, 250 Hz to 4 kHz.
    pub mid: f64,
    /// The level of the high band, above 4 kHz.
    pub high: f64,
    /// How sharply a sound starts, from 0 to 1.
    pub onset: f64,
}

impl Inputs {
    /// The value of `hit` and `miss` before the first hit or miss: far enough away that any fading effect is over.
    pub const NEVER: f64 = 1.0e6;
}

impl Default for Inputs {
    fn default() -> Self {
        Self {
            beat: 0.0,
            combo: 0.0,
            hit: Self::NEVER,
            miss: Self::NEVER,
            level: 0.0,
            low: 0.0,
            mid: 0.0,
            high: 0.0,
            onset: 0.0,
        }
    }
}

/// Why an expression can't be used.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ExpressionError {
    /// It is longer than [`MAX_LENGTH`].
    #[error("the expression is longer than {MAX_LENGTH} bytes")]
    TooLong,
    /// It nests deeper than [`MAX_DEPTH`].
    #[error("the expression nests deeper than {MAX_DEPTH} levels")]
    TooDeep,
    /// It has more than [`MAX_NODES`] parts.
    #[error("the expression has more than {MAX_NODES} parts")]
    TooBig,
    /// Something unexpected at byte `at`.
    #[error("unexpected {found} at byte {at}")]
    Unexpected {
        /// The byte offset.
        at: usize,
        /// What was found, such as "`)`" or "the end".
        found: String,
    },
    /// A name that is no variable, constant or function.
    #[error("unknown name `{name}` at byte {at}")]
    UnknownName {
        /// The byte offset.
        at: usize,
        /// The name.
        name: String,
    },
    /// A function given the wrong number of values.
    #[error("`{name}` takes {expected}, at byte {at}")]
    Arity {
        /// The byte offset of the function's name.
        at: usize,
        /// The function.
        name: &'static str,
        /// How many values it takes, in words.
        expected: &'static str,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Variable {
    P,
    T,
    D,
    Beat,
    Combo,
    Hit,
    Miss,
    Level,
    Low,
    Mid,
    High,
    Onset,
}

impl Variable {
    /// Whether the value comes from play, so it can't be known ahead of time.
    fn is_reactive(self) -> bool {
        !matches!(self, Self::P | Self::T | Self::D | Self::Beat)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Operator {
    Add,
    Subtract,
    Multiply,
    Divide,
    Remainder,
    Power,
    Less,
    LessOrEqual,
    Greater,
    GreaterOrEqual,
    Equal,
    NotEqual,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Function {
    Sin,
    Cos,
    Tan,
    Asin,
    Acos,
    Atan,
    Atan2,
    Abs,
    Sign,
    Floor,
    Ceil,
    Round,
    Fract,
    Sqrt,
    Exp,
    Ln,
    Log10,
    Min,
    Max,
    Clamp,
    Lerp,
    Step,
    Smoothstep,
    If,
}

/// How many values each function takes: exactly that many, or with `None`, one or more.
const FUNCTIONS: [(&str, Function, Option<usize>); 24] = [
    ("sin", Function::Sin, Some(1)),
    ("cos", Function::Cos, Some(1)),
    ("tan", Function::Tan, Some(1)),
    ("asin", Function::Asin, Some(1)),
    ("acos", Function::Acos, Some(1)),
    ("atan", Function::Atan, Some(1)),
    ("atan2", Function::Atan2, Some(2)),
    ("abs", Function::Abs, Some(1)),
    ("sign", Function::Sign, Some(1)),
    ("floor", Function::Floor, Some(1)),
    ("ceil", Function::Ceil, Some(1)),
    ("round", Function::Round, Some(1)),
    ("fract", Function::Fract, Some(1)),
    ("sqrt", Function::Sqrt, Some(1)),
    ("exp", Function::Exp, Some(1)),
    ("ln", Function::Ln, Some(1)),
    ("log10", Function::Log10, Some(1)),
    ("min", Function::Min, None),
    ("max", Function::Max, None),
    ("clamp", Function::Clamp, Some(3)),
    ("lerp", Function::Lerp, Some(3)),
    ("step", Function::Step, Some(2)),
    ("smoothstep", Function::Smoothstep, Some(3)),
    ("if", Function::If, Some(3)),
];

#[derive(Debug, Clone, PartialEq)]
enum Node {
    Number(f64),
    Variable(Variable),
    Negate(Box<Node>),
    Binary(Operator, Box<Node>, Box<Node>),
    Call(Function, Vec<Node>),
}

/// A parsed expression, kept with its source text. One that doesn't parse is kept too, so a chart that has one
/// still reads; validation reports it and animation falls back to the easing's curve.
#[derive(Debug, Clone)]
pub struct Expression {
    source: String,
    parsed: Result<Node, ExpressionError>,
}

impl PartialEq for Expression {
    fn eq(&self, other: &Self) -> bool {
        self.source == other.source
    }
}

impl Expression {
    /// Parses `source`.
    pub fn parse(source: impl Into<String>) -> Self {
        let source = source.into();
        let parsed = Parser::parse(&source);
        Self { source, parsed }
    }

    /// The text it was parsed from.
    pub fn source(&self) -> &str {
        &self.source
    }

    /// Why it can't be used, if it can't.
    pub fn error(&self) -> Option<&ExpressionError> {
        self.parsed.as_ref().err()
    }

    /// Whether its value depends on play (the combo, hits, misses or the music), so that it can only be known while
    /// the chart is played. A chart that didn't parse is not reactive.
    pub fn is_reactive(&self) -> bool {
        self.parsed.as_ref().is_ok_and(reacts)
    }

    /// Its value with `variables`, or `None` when it didn't parse or its value is not a finite number.
    pub fn eval(&self, variables: Variables) -> Option<f64> {
        let value = evaluate(self.parsed.as_ref().ok()?, variables);
        value.is_finite().then_some(value)
    }
}

impl Serialize for Expression {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.source)
    }
}

impl<'de> Deserialize<'de> for Expression {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        String::deserialize(deserializer).map(Self::parse)
    }
}

fn reacts(node: &Node) -> bool {
    match node {
        Node::Number(_) => false,
        Node::Variable(variable) => variable.is_reactive(),
        Node::Negate(inner) => reacts(inner),
        Node::Binary(_, left, right) => reacts(left) || reacts(right),
        Node::Call(_, arguments) => arguments.iter().any(reacts),
    }
}

fn evaluate(node: &Node, variables: Variables) -> f64 {
    match node {
        Node::Number(value) => *value,
        Node::Variable(Variable::P) => variables.p,
        Node::Variable(Variable::T) => variables.t,
        Node::Variable(Variable::D) => variables.d,
        Node::Variable(Variable::Beat) => variables.inputs.beat,
        Node::Variable(Variable::Combo) => variables.inputs.combo,
        Node::Variable(Variable::Hit) => variables.inputs.hit,
        Node::Variable(Variable::Miss) => variables.inputs.miss,
        Node::Variable(Variable::Level) => variables.inputs.level,
        Node::Variable(Variable::Low) => variables.inputs.low,
        Node::Variable(Variable::Mid) => variables.inputs.mid,
        Node::Variable(Variable::High) => variables.inputs.high,
        Node::Variable(Variable::Onset) => variables.inputs.onset,
        Node::Negate(inner) => -evaluate(inner, variables),
        Node::Binary(operator, left, right) => {
            let (a, b) = (evaluate(left, variables), evaluate(right, variables));
            let truth = |is_true: bool| if is_true { 1.0 } else { 0.0 };
            match operator {
                Operator::Add => a + b,
                Operator::Subtract => a - b,
                Operator::Multiply => a * b,
                Operator::Divide => a / b,
                Operator::Remainder => a.rem_euclid(b),
                Operator::Power => a.powf(b),
                Operator::Less => truth(a < b),
                Operator::LessOrEqual => truth(a <= b),
                Operator::Greater => truth(a > b),
                Operator::GreaterOrEqual => truth(a >= b),
                Operator::Equal => truth(a == b),
                Operator::NotEqual => truth(a != b),
            }
        }
        Node::Call(Function::If, arguments) => {
            if evaluate(&arguments[0], variables) != 0.0 {
                evaluate(&arguments[1], variables)
            } else {
                evaluate(&arguments[2], variables)
            }
        }
        Node::Call(function, arguments) => {
            let values: Vec<f64> = arguments.iter().map(|argument| evaluate(argument, variables)).collect();
            call(*function, &values)
        }
    }
}

fn call(function: Function, values: &[f64]) -> f64 {
    let x = values[0];
    match function {
        Function::Sin => x.sin(),
        Function::Cos => x.cos(),
        Function::Tan => x.tan(),
        Function::Asin => x.asin(),
        Function::Acos => x.acos(),
        Function::Atan => x.atan(),
        Function::Atan2 => x.atan2(values[1]),
        Function::Abs => x.abs(),
        Function::Sign => {
            if x == 0.0 || x.is_nan() {
                x
            } else {
                x.signum()
            }
        }
        Function::Floor => x.floor(),
        Function::Ceil => x.ceil(),
        Function::Round => x.round(),
        Function::Fract => x - x.floor(),
        Function::Sqrt => x.sqrt(),
        Function::Exp => x.exp(),
        Function::Ln => x.ln(),
        Function::Log10 => x.log10(),
        Function::Min => values.iter().copied().fold(f64::INFINITY, f64::min),
        Function::Max => values.iter().copied().fold(f64::NEG_INFINITY, f64::max),
        Function::Clamp => x.max(values[1]).min(values[2]),
        Function::Lerp => x + (values[1] - x) * values[2],
        Function::Step => {
            if values[1] < x {
                0.0
            } else {
                1.0
            }
        }
        Function::Smoothstep => {
            let span = values[1] - x;
            let f = if span == 0.0 {
                f64::from(u8::from(values[2] >= x))
            } else {
                ((values[2] - x) / span).clamp(0.0, 1.0)
            };
            f * f * (3.0 - 2.0 * f)
        }
        // Handled before the values are worked out, so only one branch runs.
        Function::If => values[1],
    }
}

struct Parser<'a> {
    text: &'a str,
    at: usize,
    depth: usize,
    nodes: usize,
}

impl<'a> Parser<'a> {
    fn parse(text: &'a str) -> Result<Node, ExpressionError> {
        if text.len() > MAX_LENGTH {
            return Err(ExpressionError::TooLong);
        }
        let mut parser = Parser {
            text,
            at: 0,
            depth: 0,
            nodes: 0,
        };
        let node = parser.comparison()?;
        parser.skip_space();
        if parser.at < text.len() {
            return Err(parser.unexpected());
        }
        Ok(node)
    }

    fn skip_space(&mut self) {
        let rest = &self.text[self.at..];
        self.at += rest.len() - rest.trim_start().len();
    }

    fn peek(&mut self) -> Option<char> {
        self.skip_space();
        self.text[self.at..].chars().next()
    }

    fn eat(&mut self, token: &str) -> bool {
        self.skip_space();
        let is_here = self.text[self.at..].starts_with(token);
        if is_here {
            self.at += token.len();
        }
        is_here
    }

    fn unexpected(&mut self) -> ExpressionError {
        let found = match self.peek() {
            Some(character) => format!("`{character}`"),
            None => "the end".to_owned(),
        };
        ExpressionError::Unexpected { at: self.at, found }
    }

    fn node(&mut self, node: Node) -> Result<Node, ExpressionError> {
        self.nodes += 1;
        if self.nodes > MAX_NODES {
            Err(ExpressionError::TooBig)
        } else {
            Ok(node)
        }
    }

    fn nested<T>(&mut self, inner: impl FnOnce(&mut Self) -> Result<T, ExpressionError>) -> Result<T, ExpressionError> {
        self.depth += 1;
        if self.depth > MAX_DEPTH {
            return Err(ExpressionError::TooDeep);
        }
        let result = inner(self);
        self.depth -= 1;
        result
    }

    fn comparison(&mut self) -> Result<Node, ExpressionError> {
        let left = self.additive()?;
        let operators = [
            ("<=", Operator::LessOrEqual),
            (">=", Operator::GreaterOrEqual),
            ("==", Operator::Equal),
            ("!=", Operator::NotEqual),
            ("<", Operator::Less),
            (">", Operator::Greater),
        ];
        for (token, operator) in operators {
            if self.eat(token) {
                let right = self.additive()?;
                return self.node(Node::Binary(operator, Box::new(left), Box::new(right)));
            }
        }
        Ok(left)
    }

    fn additive(&mut self) -> Result<Node, ExpressionError> {
        let mut left = self.term()?;
        loop {
            let operator = if self.eat("+") {
                Operator::Add
            } else if self.eat("-") {
                Operator::Subtract
            } else {
                return Ok(left);
            };
            let right = self.term()?;
            left = self.node(Node::Binary(operator, Box::new(left), Box::new(right)))?;
        }
    }

    fn term(&mut self) -> Result<Node, ExpressionError> {
        let mut left = self.unary()?;
        loop {
            let operator = if self.eat("*") {
                Operator::Multiply
            } else if self.eat("/") {
                Operator::Divide
            } else if self.eat("%") {
                Operator::Remainder
            } else {
                return Ok(left);
            };
            let right = self.unary()?;
            left = self.node(Node::Binary(operator, Box::new(left), Box::new(right)))?;
        }
    }

    fn unary(&mut self) -> Result<Node, ExpressionError> {
        self.nested(|parser| {
            if parser.eat("-") {
                let inner = parser.unary()?;
                parser.node(Node::Negate(Box::new(inner)))
            } else if parser.eat("+") {
                parser.unary()
            } else {
                parser.power()
            }
        })
    }

    fn power(&mut self) -> Result<Node, ExpressionError> {
        let base = self.primary()?;
        if self.eat("^") {
            let exponent = self.unary()?;
            return self.node(Node::Binary(Operator::Power, Box::new(base), Box::new(exponent)));
        }
        Ok(base)
    }

    fn primary(&mut self) -> Result<Node, ExpressionError> {
        match self.peek() {
            Some('(') => {
                self.at += 1;
                let inner = self.nested(Self::comparison)?;
                if !self.eat(")") {
                    return Err(self.unexpected());
                }
                Ok(inner)
            }
            Some(character) if character.is_ascii_digit() || character == '.' => self.number(),
            Some(character) if character.is_ascii_alphabetic() || character == '_' => self.name(),
            _ => Err(self.unexpected()),
        }
    }

    fn number(&mut self) -> Result<Node, ExpressionError> {
        let start = self.at;
        let bytes = self.text.as_bytes();
        let digits = |at: &mut usize| {
            while bytes.get(*at).is_some_and(u8::is_ascii_digit) {
                *at += 1;
            }
        };
        let mut end = start;
        digits(&mut end);
        if bytes.get(end) == Some(&b'.') {
            end += 1;
            digits(&mut end);
        }
        if matches!(bytes.get(end), Some(b'e' | b'E')) {
            let mut exponent = end + 1;
            if matches!(bytes.get(exponent), Some(b'+' | b'-')) {
                exponent += 1;
            }
            if bytes.get(exponent).is_some_and(u8::is_ascii_digit) {
                end = exponent;
                digits(&mut end);
            }
        }
        match self.text[start..end].parse::<f64>() {
            Ok(value) => {
                self.at = end;
                self.node(Node::Number(value))
            }
            Err(_) => Err(ExpressionError::Unexpected {
                at: start,
                found: "`.`".to_owned(),
            }),
        }
    }

    fn name(&mut self) -> Result<Node, ExpressionError> {
        let start = self.at;
        let length = self.text[start..]
            .find(|character: char| !(character.is_ascii_alphanumeric() || character == '_'))
            .unwrap_or(self.text.len() - start);
        let name = &self.text[start..start + length];
        self.at += length;
        if self.peek() == Some('(') {
            let Some(&(name, function, arity)) = FUNCTIONS.iter().find(|(known, _, _)| *known == name) else {
                return Err(ExpressionError::UnknownName {
                    at: start,
                    name: name.to_owned(),
                });
            };
            self.at += 1;
            let arguments = self.nested(|parser| {
                let mut arguments = Vec::new();
                if !parser.eat(")") {
                    loop {
                        arguments.push(parser.comparison()?);
                        if parser.eat(")") {
                            break;
                        }
                        if !parser.eat(",") {
                            return Err(parser.unexpected());
                        }
                    }
                }
                Ok(arguments)
            })?;
            let fits = match arity {
                Some(count) => arguments.len() == count,
                None => !arguments.is_empty(),
            };
            if !fits {
                let expected = match arity {
                    Some(1) => "one value",
                    Some(2) => "two values",
                    Some(_) => "three values",
                    None => "one or more values",
                };
                return Err(ExpressionError::Arity {
                    at: start,
                    name,
                    expected,
                });
            }
            return self.node(Node::Call(function, arguments));
        }
        let node = match name {
            "p" => Node::Variable(Variable::P),
            "t" => Node::Variable(Variable::T),
            "d" => Node::Variable(Variable::D),
            "b" => Node::Variable(Variable::Beat),
            "combo" => Node::Variable(Variable::Combo),
            "hit" => Node::Variable(Variable::Hit),
            "miss" => Node::Variable(Variable::Miss),
            "level" => Node::Variable(Variable::Level),
            "low" => Node::Variable(Variable::Low),
            "mid" => Node::Variable(Variable::Mid),
            "high" => Node::Variable(Variable::High),
            "onset" => Node::Variable(Variable::Onset),
            "pi" => Node::Number(std::f64::consts::PI),
            "tau" => Node::Number(std::f64::consts::TAU),
            "e" => Node::Number(std::f64::consts::E),
            _ => {
                return Err(ExpressionError::UnknownName {
                    at: start,
                    name: name.to_owned(),
                });
            }
        };
        self.node(node)
    }
}

#[cfg(test)]
mod tests;
