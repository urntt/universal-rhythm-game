//! Exact rational numbers for chart time values.
//!
//! Chart authors write beat positions such as `1/3` and decimal values such as `175.5` BPM. Storing them as floating
//! point numbers would turn a triplet into `0.333…` and make every edit drift. [`Rational`] keeps the authored value
//! exactly and only becomes a float when the runtime asks for one.

use std::cmp::Ordering;
use std::fmt;
use std::ops::{Add, AddAssign, Div, Mul, Neg, Sub, SubAssign};
use std::str::FromStr;

use serde::de::{self, Visitor};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use thiserror::Error;

/// The largest power of ten accepted in a decimal exponent such as `1e18`.
///
/// Larger exponents cannot describe any value a chart needs and would overflow the numerator or denominator.
const MAX_DECIMAL_EXPONENT: i32 = 30;

/// An exact fraction with a positive denominator, always stored in lowest terms.
///
/// The numerator and denominator are `i128`, which leaves plenty of room for products of BPM values, seconds and
/// beat fractions found in real charts. Arithmetic that would overflow is reported by the `checked_*` methods; the
/// operator implementations panic instead, see [`Rational::checked_add`] for details.
///
/// # Examples
///
/// ```
/// use urg_core::Rational;
///
/// let third: Rational = "1/3".parse().unwrap();
/// assert_eq!(third + third + third, Rational::ONE);
/// assert_eq!("175.5".parse::<Rational>().unwrap(), Rational::new(351, 2).unwrap());
/// ```
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct Rational {
    num: i128,
    den: i128,
}

/// Errors produced when creating or parsing a [`Rational`].
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum RationalError {
    /// The denominator was zero.
    #[error("the denominator is zero")]
    ZeroDenominator,
    /// The value does not fit in the numerator or denominator.
    #[error("the value is too large to represent exactly")]
    Overflow,
    /// The text is not an integer, a decimal number or a fraction.
    #[error("`{0}` is not a number")]
    Invalid(String),
}

/// The greatest common divisor of `|a|` and `|b|`, worked out on magnitudes so that `i128::MIN` cannot overflow.
const fn magnitude_gcd(a: i128, b: i128) -> u128 {
    let (mut a, mut b) = (a.unsigned_abs(), b.unsigned_abs());
    while b != 0 {
        let t = a % b;
        a = b;
        b = t;
    }
    a
}

/// The greatest common divisor of `a` and a positive `b`, which is at most `b` and so fits in an `i128`.
const fn gcd(a: i128, b: i128) -> i128 {
    debug_assert!(b > 0);
    magnitude_gcd(a, b) as i128
}

impl Rational {
    /// Zero.
    pub const ZERO: Self = Self { num: 0, den: 1 };
    /// One.
    pub const ONE: Self = Self { num: 1, den: 1 };
    /// One half.
    pub const HALF: Self = Self { num: 1, den: 2 };

    /// Creates `num / den` in lowest terms.
    ///
    /// # Errors
    ///
    /// Returns [`RationalError::ZeroDenominator`] when `den` is zero and [`RationalError::Overflow`] when the sign
    /// cannot be normalized (`i128::MIN` denominators).
    pub fn new(num: i128, den: i128) -> Result<Self, RationalError> {
        if den == 0 {
            return Err(RationalError::ZeroDenominator);
        }
        // The divisor is 2^127 only for 0 or `i128::MIN` over `i128::MIN`, which are 0 and 1.
        let Ok(g) = i128::try_from(magnitude_gcd(num, den)) else {
            return Ok(if num == 0 { Self::ZERO } else { Self::ONE });
        };
        let (mut num, mut den) = (num / g, den / g);
        if den < 0 {
            num = num.checked_neg().ok_or(RationalError::Overflow)?;
            den = den.checked_neg().ok_or(RationalError::Overflow)?;
        }
        Ok(Self { num, den })
    }

    /// Creates an integer value.
    pub const fn from_integer(value: i64) -> Self {
        Self {
            num: value as i128,
            den: 1,
        }
    }

    /// Returns the numerator in lowest terms. Its sign is the sign of the value.
    pub const fn numer(self) -> i128 {
        self.num
    }

    /// Returns the denominator in lowest terms. It is always positive.
    pub const fn denom(self) -> i128 {
        self.den
    }

    /// Returns `true` for zero.
    pub const fn is_zero(self) -> bool {
        self.num == 0
    }

    /// Returns `true` for values below zero.
    pub const fn is_negative(self) -> bool {
        self.num < 0
    }

    /// Returns `true` for values above zero.
    pub const fn is_positive(self) -> bool {
        self.num > 0
    }

    /// Returns `true` when the denominator is one.
    pub const fn is_integer(self) -> bool {
        self.den == 1
    }

    /// Returns the absolute value.
    ///
    /// # Panics
    ///
    /// Panics when the numerator is `i128::MIN`, which no parsed chart value can reach.
    #[must_use]
    pub fn abs(self) -> Self {
        Self {
            num: self.num.checked_abs().expect("rational overflow in abs"),
            den: self.den,
        }
    }

    /// Returns the largest integer not greater than the value.
    pub const fn floor(self) -> i128 {
        self.num.div_euclid(self.den)
    }

    /// Returns the smallest integer not less than the value.
    pub const fn ceil(self) -> i128 {
        -((-self.num).div_euclid(self.den))
    }

    /// Returns the value minus its floor, in `[0, 1)`.
    #[must_use]
    pub fn fract(self) -> Self {
        Self {
            num: self.num.rem_euclid(self.den),
            den: self.den,
        }
    }

    /// Rounds to the nearest multiple of `1 / steps`. A value halfway between two multiples rounds up.
    ///
    /// # Errors
    ///
    /// Returns an error when `steps` is not positive or the result overflows.
    pub fn round_to(self, steps: i128) -> Result<Self, RationalError> {
        if steps <= 0 {
            return Err(RationalError::ZeroDenominator);
        }
        // floor(x × steps + 1/2) is the whole part times `steps` plus the rounded fraction, so only the fraction,
        // which is below 1, is scaled. When even that overflows, the denominator is far finer than any step, and
        // the float quotient decides the step.
        let (fraction, whole) = (self.num.rem_euclid(self.den), self.floor());
        let steps_up = match fraction.checked_mul(steps) {
            Some(scaled) => {
                let (quotient, remainder) = (scaled / self.den, scaled % self.den);
                quotient + i128::from(remainder >= self.den - remainder)
            }
            None => ((fraction as f64 / self.den as f64) * steps as f64 + 0.5).floor() as i128,
        };
        let base = whole.checked_mul(steps).ok_or(RationalError::Overflow)?;
        Self::new(base.checked_add(steps_up).ok_or(RationalError::Overflow)?, steps)
    }

    /// Returns `1 / self`.
    ///
    /// # Errors
    ///
    /// Returns [`RationalError::ZeroDenominator`] for zero.
    pub fn checked_recip(self) -> Result<Self, RationalError> {
        Self::new(self.den, self.num)
    }

    /// Adds two values.
    ///
    /// # Errors
    ///
    /// Returns [`RationalError::Overflow`] when the exact result does not fit.
    pub fn checked_add(self, rhs: Self) -> Result<Self, RationalError> {
        let g = gcd(self.den, rhs.den);
        let left = self.num.checked_mul(rhs.den / g).ok_or(RationalError::Overflow)?;
        let right = rhs.num.checked_mul(self.den / g).ok_or(RationalError::Overflow)?;
        let num = left.checked_add(right).ok_or(RationalError::Overflow)?;
        let den = (self.den / g).checked_mul(rhs.den).ok_or(RationalError::Overflow)?;
        Self::new(num, den)
    }

    /// Subtracts `rhs` from `self`.
    ///
    /// # Errors
    ///
    /// Returns [`RationalError::Overflow`] when the exact result does not fit.
    pub fn checked_sub(self, rhs: Self) -> Result<Self, RationalError> {
        self.checked_add(rhs.checked_neg()?)
    }

    /// Negates the value.
    ///
    /// # Errors
    ///
    /// Returns [`RationalError::Overflow`] for an `i128::MIN` numerator.
    pub fn checked_neg(self) -> Result<Self, RationalError> {
        Ok(Self {
            num: self.num.checked_neg().ok_or(RationalError::Overflow)?,
            den: self.den,
        })
    }

    /// Multiplies two values.
    ///
    /// # Errors
    ///
    /// Returns [`RationalError::Overflow`] when the exact result does not fit.
    pub fn checked_mul(self, rhs: Self) -> Result<Self, RationalError> {
        // Cross-reduce first so that the intermediate products stay as small as possible.
        let g1 = gcd(self.num, rhs.den);
        let g2 = gcd(rhs.num, self.den);
        let g1 = if g1 == 0 { 1 } else { g1 };
        let g2 = if g2 == 0 { 1 } else { g2 };
        let num = (self.num / g1)
            .checked_mul(rhs.num / g2)
            .ok_or(RationalError::Overflow)?;
        let den = (self.den / g2)
            .checked_mul(rhs.den / g1)
            .ok_or(RationalError::Overflow)?;
        Self::new(num, den)
    }

    /// Divides `self` by `rhs`.
    ///
    /// # Errors
    ///
    /// Returns [`RationalError::ZeroDenominator`] when `rhs` is zero and [`RationalError::Overflow`] when the exact
    /// result does not fit.
    pub fn checked_div(self, rhs: Self) -> Result<Self, RationalError> {
        self.checked_mul(rhs.checked_recip()?)
    }

    /// Converts to the nearest `f64`, rounding ties to even.
    ///
    /// The rounding is exact, so a decimal that is the shortest representation of some `f64`, such as the value
    /// [`Rational::from_f64_decimal`] reads, converts back to that same `f64`. Writers rely on this to write back
    /// the number they read.
    pub fn to_f64(self) -> f64 {
        let (num, den) = (self.num.unsigned_abs(), self.den.unsigned_abs());
        // Both parts are exact as floats here, and IEEE 754 division rounds the exact quotient to the nearest float,
        // ties to even, so it gives what the long division below does, many times faster. Charts convert beats to
        // floats in their hot loops, such as integrating a line's scroll speed (D295).
        let magnitude = if num <= EXACT_F64 && den <= EXACT_F64 {
            num as f64 / den as f64
        } else {
            nearest_f64(num, den)
        };
        if self.num < 0 { -magnitude } else { magnitude }
    }

    /// Converts an `f64` through its shortest round-trip decimal representation.
    ///
    /// Formats that store numbers as floating point (such as JSON charts) usually mean the decimal the author typed.
    /// `175.3_f64` becomes `1753/10` rather than the binary fraction the float actually holds.
    ///
    /// # Errors
    ///
    /// Returns [`RationalError::Invalid`] for NaN and infinities, and [`RationalError::Overflow`] for values too
    /// large to represent.
    pub fn from_f64_decimal(value: f64) -> Result<Self, RationalError> {
        if !value.is_finite() {
            return Err(RationalError::Invalid(value.to_string()));
        }
        Self::parse_decimal(&format!("{value}"))
    }

    /// Parses an integer, a decimal number or a number in exponent notation, such as `-12`, `175.25`, `.5` or
    /// `1.5e-3`.
    ///
    /// # Errors
    ///
    /// Returns [`RationalError::Invalid`] when the text is not a decimal number and [`RationalError::Overflow`] when
    /// it has too many digits to represent exactly.
    pub fn parse_decimal(text: &str) -> Result<Self, RationalError> {
        let invalid = || RationalError::Invalid(text.to_owned());
        let trimmed = text.trim();
        let (mantissa, exponent) = match trimmed.find(['e', 'E']) {
            Some(index) => {
                let exponent: i32 = trimmed[index + 1..].parse().map_err(|_| invalid())?;
                (&trimmed[..index], exponent)
            }
            None => (trimmed, 0),
        };
        if !(-MAX_DECIMAL_EXPONENT..=MAX_DECIMAL_EXPONENT).contains(&exponent) {
            return Err(RationalError::Overflow);
        }
        let (negative, digits) = match mantissa.as_bytes().first() {
            Some(b'-') => (true, &mantissa[1..]),
            Some(b'+') => (false, &mantissa[1..]),
            _ => (false, mantissa),
        };
        let (int_part, frac_part) = match digits.split_once('.') {
            Some((int_part, frac_part)) => (int_part, frac_part),
            None => (digits, ""),
        };
        if int_part.is_empty() && frac_part.is_empty() {
            return Err(invalid());
        }
        if !int_part.bytes().chain(frac_part.bytes()).all(|b| b.is_ascii_digit()) {
            return Err(invalid());
        }
        let mut num: i128 = 0;
        for b in int_part.bytes().chain(frac_part.bytes()) {
            num = num
                .checked_mul(10)
                .and_then(|n| n.checked_add(i128::from(b - b'0')))
                .ok_or(RationalError::Overflow)?;
        }
        let scale = i32::try_from(frac_part.len()).map_err(|_| RationalError::Overflow)? - exponent;
        let mut value = if scale >= 0 {
            Self::new(num, pow10(scale)?)?
        } else {
            Self::new(num.checked_mul(pow10(-scale)?).ok_or(RationalError::Overflow)?, 1)?
        };
        if negative {
            value = value.checked_neg()?;
        }
        Ok(value)
    }

    /// Formats the value as a terminating decimal such as `175.5`, or returns `None` when the decimal expansion does
    /// not terminate (for example `1/3`).
    pub fn to_decimal_string(self) -> Option<String> {
        let mut den = self.den;
        let mut twos = 0u32;
        let mut fives = 0u32;
        while den % 2 == 0 {
            den /= 2;
            twos += 1;
        }
        while den % 5 == 0 {
            den /= 5;
            fives += 1;
        }
        if den != 1 {
            return None;
        }
        let digits = twos.max(fives);
        let scale = 10i128.checked_pow(digits)?;
        let scaled = self.num.checked_mul(scale / self.den)?;
        let negative = scaled < 0;
        let magnitude = scaled.unsigned_abs();
        let scale = scale.unsigned_abs();
        let whole = magnitude / scale;
        let frac = magnitude % scale;
        let sign = if negative { "-" } else { "" };
        if digits == 0 {
            return Some(format!("{sign}{whole}"));
        }
        let frac = format!("{frac:0width$}", width = digits as usize);
        let frac = frac.trim_end_matches('0');
        if frac.is_empty() {
            Some(format!("{sign}{whole}"))
        } else {
            Some(format!("{sign}{whole}.{frac}"))
        }
    }

    /// Returns the smaller of two values.
    #[must_use]
    pub fn min(self, other: Self) -> Self {
        if other < self { other } else { self }
    }

    /// Returns the larger of two values.
    #[must_use]
    pub fn max(self, other: Self) -> Self {
        if other > self { other } else { self }
    }
}

fn pow10(exponent: i32) -> Result<i128, RationalError> {
    let exponent = u32::try_from(exponent).map_err(|_| RationalError::Overflow)?;
    10i128.checked_pow(exponent).ok_or(RationalError::Overflow)
}

/// Compares `a/b` with `c/d` (positive denominators) through their continued fraction expansions, which never
/// overflows.
fn compare_fractions(mut a: i128, mut b: i128, mut c: i128, mut d: i128) -> Ordering {
    let mut flipped = false;
    loop {
        let q1 = a.div_euclid(b);
        let q2 = c.div_euclid(d);
        if q1 != q2 {
            let ordering = q1.cmp(&q2);
            return if flipped { ordering.reverse() } else { ordering };
        }
        let r1 = a.rem_euclid(b);
        let r2 = c.rem_euclid(d);
        match (r1 == 0, r2 == 0) {
            (true, true) => return Ordering::Equal,
            (true, false) => return if flipped { Ordering::Greater } else { Ordering::Less },
            (false, true) => return if flipped { Ordering::Less } else { Ordering::Greater },
            (false, false) => {}
        }
        // Compare b/r1 with d/r2, which reverses the order.
        (a, b, c, d) = (b, r1, d, r2);
        flipped = !flipped;
    }
}

impl Ord for Rational {
    fn cmp(&self, other: &Self) -> Ordering {
        match (self.num.checked_mul(other.den), other.num.checked_mul(self.den)) {
            (Some(left), Some(right)) => left.cmp(&right),
            _ => compare_fractions(self.num, self.den, other.num, other.den),
        }
    }
}

impl PartialOrd for Rational {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Default for Rational {
    fn default() -> Self {
        Self::ZERO
    }
}

impl From<i64> for Rational {
    fn from(value: i64) -> Self {
        Self::from_integer(value)
    }
}

impl From<i32> for Rational {
    fn from(value: i32) -> Self {
        Self::from_integer(i64::from(value))
    }
}

impl From<u32> for Rational {
    fn from(value: u32) -> Self {
        Self::from_integer(i64::from(value))
    }
}

macro_rules! impl_operator {
    ($trait:ident, $method:ident, $checked:ident, $name:literal) => {
        impl $trait for Rational {
            type Output = Rational;

            /// # Panics
            ///
            /// Panics when the exact result does not fit or when dividing by zero. Use the `checked_*` method to
            /// handle these cases.
            fn $method(self, rhs: Self) -> Self {
                self.$checked(rhs).expect(concat!("rational overflow in ", $name))
            }
        }
    };
}

impl_operator!(Add, add, checked_add, "add");
impl_operator!(Sub, sub, checked_sub, "sub");
impl_operator!(Mul, mul, checked_mul, "mul");
impl_operator!(Div, div, checked_div, "div");

impl AddAssign for Rational {
    fn add_assign(&mut self, rhs: Self) {
        *self = *self + rhs;
    }
}

impl SubAssign for Rational {
    fn sub_assign(&mut self, rhs: Self) {
        *self = *self - rhs;
    }
}

impl Neg for Rational {
    type Output = Rational;

    fn neg(self) -> Self {
        self.checked_neg().expect("rational overflow in neg")
    }
}

impl std::iter::Sum for Rational {
    fn sum<I: Iterator<Item = Self>>(iter: I) -> Self {
        iter.fold(Self::ZERO, |acc, value| acc + value)
    }
}

impl fmt::Display for Rational {
    /// Formats integers as `n` and other values as `n/d`.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.den == 1 {
            write!(f, "{}", self.num)
        } else {
            write!(f, "{}/{}", self.num, self.den)
        }
    }
}

impl fmt::Debug for Rational {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, f)
    }
}

impl FromStr for Rational {
    type Err = RationalError;

    /// Parses `n/d` fractions and anything [`Rational::parse_decimal`] accepts.
    fn from_str(text: &str) -> Result<Self, Self::Err> {
        match text.split_once('/') {
            Some((num, den)) => {
                let invalid = || RationalError::Invalid(text.to_owned());
                let num = Self::parse_decimal(num).map_err(|_| invalid())?;
                let den = Self::parse_decimal(den).map_err(|_| invalid())?;
                num.checked_div(den)
            }
            None => Self::parse_decimal(text),
        }
    }
}

impl Serialize for Rational {
    /// Serializes as a string such as `"7/3"` or `"4"`, so that JSON readers never round the value.
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for Rational {
    /// Accepts strings (`"7/3"`, `"1.25"`) and JSON integers.
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct RationalVisitor;

        impl Visitor<'_> for RationalVisitor {
            type Value = Rational;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a fraction string such as \"7/3\" or an integer")
            }

            fn visit_str<E: de::Error>(self, value: &str) -> Result<Rational, E> {
                value.parse().map_err(E::custom)
            }

            fn visit_i64<E: de::Error>(self, value: i64) -> Result<Rational, E> {
                Ok(Rational::from_integer(value))
            }

            fn visit_u64<E: de::Error>(self, value: u64) -> Result<Rational, E> {
                Rational::new(i128::from(value), 1).map_err(E::custom)
            }
        }

        deserializer.deserialize_any(RationalVisitor)
    }
}

#[cfg(feature = "schema")]
impl schemars::JsonSchema for Rational {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        "Rational".into()
    }

    fn json_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
        schemars::json_schema!({
            "description": concat!(
                "An exact number: an integer (`\"3\"`), a fraction (`\"1/3\"`) ",
                "or a finite decimal (`\"-0.25\"`)."
            ),
            "type": "string",
            "pattern": "^-?[0-9]+(/[0-9]+|\\.[0-9]+)?$"
        })
    }
}

/// The `f64` nearest to `num / den`, ties to even, for `den > 0`.
///
/// Both values are below 2^127, so the quotient lies between 2^-127 and 2^127, well inside the normal range of
/// `f64`. Binary long division gives the 53 significant bits, the next bit and whether anything is left over, and
/// the remainder always fits in a `u128` after doubling.
/// The largest integer below which every integer is exactly an `f64`: 2^53.
const EXACT_F64: u128 = 1 << 53;

fn nearest_f64(num: u128, den: u128) -> f64 {
    const BITS: u32 = 53;
    if num == 0 {
        return 0.0;
    }
    let quotient = num / den;
    let mut remainder = num % den;
    // `mantissa` collects significant bits; `exponent` is the power of two of its lowest bit.
    let (mut mantissa, mut exponent): (u128, i32) = (0, 0);
    let mut length = 0;
    if quotient > 0 {
        length = 128 - quotient.leading_zeros();
        mantissa = quotient;
    }
    // Keep two more bits than the mantissa needs (the rounding bit and one more) before folding the rest into
    // `sticky`.
    while length < BITS + 2 {
        remainder <<= 1;
        let bit = remainder >= den;
        if bit {
            remainder -= den;
        }
        mantissa = (mantissa << 1) | u128::from(bit);
        exponent -= 1;
        if mantissa > 0 {
            length += 1;
        }
    }
    let mut sticky = remainder != 0;
    let extra = length - BITS;
    if extra > 0 {
        let mask = (1u128 << (extra - 1)) - 1;
        sticky |= mantissa & mask != 0;
        let round = (mantissa >> (extra - 1)) & 1 == 1;
        mantissa >>= extra;
        exponent += i32::try_from(extra).unwrap_or(0);
        if round && (sticky || mantissa & 1 == 1) {
            mantissa += 1;
            if mantissa == 1u128 << BITS {
                mantissa >>= 1;
                exponent += 1;
            }
        }
    }
    // `mantissa` has at most 53 bits, so the conversion is exact, and so is the multiplication by a power of two in
    // the normal range.
    let scale = f64::from_bits(u64::try_from(1023 + exponent).unwrap_or(0) << 52);
    mantissa as f64 * scale
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_smallest_numerator_reduces_without_overflow() {
        assert_eq!(Rational::new(i128::MIN, 1).unwrap().numer(), i128::MIN);
        assert_eq!(
            Rational::new(i128::MIN, 2).unwrap(),
            Rational::new(-(1 << 126), 1).unwrap()
        );
        assert_eq!(Rational::new(i128::MIN, i128::MIN).unwrap(), Rational::ONE);
        assert_eq!(Rational::new(0, i128::MIN).unwrap(), Rational::ZERO);
        assert_eq!(Rational::new(1, i128::MIN), Err(RationalError::Overflow));
        let low = Rational::new(-(1 << 63), 1).unwrap();
        let high = Rational::new(1 << 64, 3).unwrap();
        assert_eq!(low.checked_mul(high).unwrap(), Rational::new(i128::MIN, 3).unwrap());
    }

    #[test]
    fn round_to_picks_the_nearest_step() {
        let value = Rational::new(1, 3).unwrap();
        assert_eq!(value.round_to(8).unwrap(), Rational::new(3, 8).unwrap());
        assert_eq!(
            Rational::new(-1, 3).unwrap().round_to(8).unwrap(),
            Rational::new(-3, 8).unwrap()
        );
        assert_eq!(
            Rational::new(1, 16).unwrap().round_to(8).unwrap(),
            Rational::new(1, 8).unwrap()
        );
        assert!(value.round_to(0).is_err());
    }

    #[test]
    fn round_to_takes_a_denominator_too_large_to_scale() {
        // 3 + 1/3 and a hair, with a denominator that overflows when multiplied by the steps.
        let den = i128::MAX / 8;
        let third = Rational::new(den / 3 + 1, den).unwrap();
        let value = third.checked_add(Rational::from_integer(3)).unwrap();
        assert_eq!(value.round_to(384).unwrap(), Rational::new(1280, 384).unwrap());
        assert_eq!(
            value.checked_neg().unwrap().round_to(384).unwrap(),
            Rational::new(-1280, 384).unwrap()
        );
        let tiny = Rational::new(1, den).unwrap();
        assert_eq!(tiny.round_to(384).unwrap(), Rational::ZERO);
        let half = Rational::new(den / 2 + 1, den).unwrap();
        assert_eq!(half.round_to(1).unwrap(), Rational::ONE);
    }

    use super::*;
    use proptest::prelude::*;

    fn r(text: &str) -> Rational {
        text.parse().unwrap()
    }

    #[test]
    fn new_reduces_and_normalizes_sign() {
        let value = Rational::new(6, -4).unwrap();
        assert_eq!(value.numer(), -3);
        assert_eq!(value.denom(), 2);
        assert_eq!(Rational::new(1, 0), Err(RationalError::ZeroDenominator));
    }

    #[test]
    fn parses_decimals_exactly() {
        assert_eq!(r("175.5"), Rational::new(351, 2).unwrap());
        assert_eq!(r("-0.25"), Rational::new(-1, 4).unwrap());
        assert_eq!(r(".5"), Rational::new(1, 2).unwrap());
        assert_eq!(r("2."), Rational::from_integer(2));
        assert_eq!(r("+3"), Rational::from_integer(3));
        assert_eq!(r("1.5e-3"), Rational::new(3, 2000).unwrap());
        assert_eq!(r("2E2"), Rational::from_integer(200));
        assert_eq!(r("8/3"), Rational::new(8, 3).unwrap());
        assert_eq!(r("1.5/0.5"), Rational::from_integer(3));
    }

    #[test]
    fn rejects_non_numbers() {
        for text in ["", ".", "-", "1.2.3", "abc", "1/0", "1e", "0x10", "1,5"] {
            assert!(text.parse::<Rational>().is_err(), "{text} should not parse");
        }
        assert_eq!(Rational::parse_decimal("1e400"), Err(RationalError::Overflow));
        assert_eq!(Rational::parse_decimal(&"9".repeat(60)), Err(RationalError::Overflow));
    }

    #[test]
    fn triplets_add_up_exactly() {
        let third = r("1/3");
        assert_eq!(third + third + third, Rational::ONE);
    }

    #[test]
    fn decimal_string_round_trips_terminating_values() {
        assert_eq!(r("175.5").to_decimal_string().as_deref(), Some("175.5"));
        assert_eq!(r("-1/8").to_decimal_string().as_deref(), Some("-0.125"));
        assert_eq!(r("120").to_decimal_string().as_deref(), Some("120"));
        assert_eq!(r("1/3").to_decimal_string(), None);
    }

    #[test]
    fn floor_ceil_and_fract_follow_the_number_line() {
        assert_eq!(r("-7/2").floor(), -4);
        assert_eq!(r("-7/2").ceil(), -3);
        assert_eq!(r("-7/2").fract(), r("1/2"));
        assert_eq!(r("7/2").floor(), 3);
    }

    #[test]
    fn from_f64_uses_the_shortest_decimal() {
        assert_eq!(Rational::from_f64_decimal(175.3).unwrap(), r("1753/10"));
        assert_eq!(Rational::from_f64_decimal(-0.5).unwrap(), r("-1/2"));
        assert!(Rational::from_f64_decimal(f64::NAN).is_err());
    }

    #[test]
    fn overflow_is_reported_by_checked_operations() {
        let huge = Rational::new(i128::MAX, 1).unwrap();
        assert_eq!(huge.checked_add(Rational::ONE), Err(RationalError::Overflow));
        assert_eq!(
            huge.checked_mul(Rational::from_integer(2)),
            Err(RationalError::Overflow)
        );
    }

    #[test]
    fn ordering_survives_large_cross_products() {
        let a = Rational::new(i128::MAX - 1, i128::MAX).unwrap();
        let b = Rational::new(i128::MAX - 2, i128::MAX - 1).unwrap();
        assert!(a > b);
        assert!(Rational::new(-1, 3).unwrap() < Rational::new(-1, 4).unwrap());
    }

    #[test]
    fn ordering_of_huge_fractions_follows_their_expansions() {
        let huge = Rational::new(i128::MAX, i128::MAX - 1).unwrap();
        assert_eq!(huge.cmp(&huge), Ordering::Equal);
        // Both are q + a fraction, with q near i128::MAX / 6, so the cross products overflow: q + 1/2 > q + 2/5.
        let n = (i128::MAX / 3) | 1;
        let half = Rational::new(n, 2).unwrap();
        let two_fifths = Rational::new(5 * (n / 2) + 2, 5).unwrap();
        assert_eq!(half.cmp(&two_fifths), Ordering::Greater);
        assert_eq!(two_fifths.cmp(&half), Ordering::Less);
    }

    #[test]
    fn operators_and_conversions_agree_with_checked_ones() {
        let mut value = Rational::from(3u32);
        value += r("1/2");
        value -= Rational::ONE;
        assert_eq!(value, r("5/2"));
        assert_eq!(-value, r("-5/2"));
        assert_eq!((-value).abs(), value);
        assert_eq!(
            [r("1/3"), r("2/3"), Rational::ONE].into_iter().sum::<Rational>(),
            r("2")
        );
        assert_eq!(format!("{:?} {:?}", value, Rational::ONE), "5/2 1");
        let value: Rational = serde_json::from_str("-3").unwrap();
        assert_eq!(value, Rational::from_integer(-3));
    }

    #[test]
    #[should_panic(expected = "rational overflow in add")]
    fn operators_panic_on_overflow() {
        let _ = Rational::new(i128::MAX, 1).unwrap() + Rational::ONE;
    }

    #[test]
    fn fractions_with_bad_parts_are_rejected() {
        assert!(matches!("1/x".parse::<Rational>(), Err(RationalError::Invalid(_))));
        assert!("1/0".parse::<Rational>().is_err());
        assert_eq!("1.5/0.5".parse::<Rational>().unwrap(), Rational::from_integer(3));
    }

    #[test]
    fn serializes_as_fraction_strings() {
        let json = serde_json::to_string(&r("7/3")).unwrap();
        assert_eq!(json, "\"7/3\"");
        let value: Rational = serde_json::from_str("\"-1.25\"").unwrap();
        assert_eq!(value, r("-5/4"));
        let value: Rational = serde_json::from_str("12").unwrap();
        assert_eq!(value, Rational::from_integer(12));
    }

    /// The exact value of a finite `f64`, when it fits.
    fn exact(value: f64) -> Option<Rational> {
        let bits = value.to_bits();
        let sign = if bits >> 63 == 1 { -1 } else { 1 };
        let biased = i32::try_from((bits >> 52) & 0x7ff).ok()?;
        let fraction = i128::from(bits & ((1 << 52) - 1));
        let (mantissa, exponent) = if biased == 0 {
            (fraction, -1074)
        } else {
            (fraction | 1 << 52, biased - 1075)
        };
        let signed = sign * mantissa;
        if exponent >= 0 {
            let factor = 1i128.checked_shl(u32::try_from(exponent).ok()?).filter(|&f| f > 0)?;
            Rational::new(signed.checked_mul(factor)?, 1).ok()
        } else {
            let factor = 1i128.checked_shl(u32::try_from(-exponent).ok()?).filter(|&f| f > 0)?;
            Rational::new(signed, factor).ok()
        }
    }

    #[test]
    fn to_f64_rounds_ties_to_even_and_reads_back_shortest_decimals() {
        let two_53 = 1i128 << 53;
        assert_eq!(Rational::new(two_53 + 1, 1).unwrap().to_f64(), (1u64 << 53) as f64);
        assert_eq!(
            Rational::new(two_53 + 3, 1).unwrap().to_f64(),
            ((1u64 << 53) + 4) as f64
        );
        assert_eq!(
            Rational::new(-(two_53 + 3), 2).unwrap().to_f64(),
            -(((1u64 << 53) + 4) as f64) / 2.0
        );
        assert_eq!(Rational::new(1, 3).unwrap().to_f64(), 1.0 / 3.0);
        assert_eq!(Rational::new(i128::MAX, 1).unwrap().to_f64(), 2f64.powi(127));
        assert_eq!(Rational::new(1, i128::MAX).unwrap().to_f64(), 2f64.powi(-127));
        assert_eq!(Rational::ZERO.to_f64(), 0.0);
        // The double rounding the old conversion did lost the last bit of this offset.
        let read = Rational::from_f64_decimal(1.355_253_000_000_000_3e-17).unwrap();
        assert_eq!(read.to_f64(), 1.355_253_000_000_000_3e-17);
    }

    fn small() -> impl Strategy<Value = Rational> {
        (-10_000i128..10_000, 1i128..1_000).prop_map(|(n, d)| Rational::new(n, d).unwrap())
    }

    proptest! {
        #[test]
        fn addition_and_subtraction_are_inverse(a in small(), b in small()) {
            prop_assert_eq!(a + b - b, a);
        }

        #[test]
        fn multiplication_and_division_are_inverse(a in small(), b in small()) {
            prop_assume!(!b.is_zero());
            prop_assert_eq!(a * b / b, a);
        }

        #[test]
        fn ordering_matches_floats(a in small(), b in small()) {
            let expected = a.to_f64().partial_cmp(&b.to_f64()).unwrap();
            if a != b {
                prop_assert_eq!(a.cmp(&b), expected);
            }
        }

        #[test]
        fn continued_fractions_match_cross_products(a in small(), b in small()) {
            // The overflow-free comparison must agree with the plain one wherever the plain one fits.
            let expected = (a.num * b.den).cmp(&(b.num * a.den));
            prop_assert_eq!(compare_fractions(a.num, a.den, b.num, b.den), expected);
        }

        #[test]
        fn to_f64_is_the_nearest_float(num in -1_000_000i128..1_000_000, den in 1i128..1_000_000) {
            let value = Rational::new(num, den).unwrap();
            let float = value.to_f64();
            let distance = |other: f64| exact(other).and_then(|other| other.checked_sub(value).ok()).map(Rational::abs);
            let (Some(here), Some(below), Some(above)) =
                (distance(float), distance(float.next_down()), distance(float.next_up()))
            else {
                return Ok(());
            };
            prop_assert!(here <= below && here <= above, "{value} became {float}");
        }

        #[test]
        fn dividing_floats_rounds_as_the_long_division_does(
            num in 0u128..=EXACT_F64,
            den in 1u128..=EXACT_F64,
            shift in 0u32..=53,
        ) {
            // Small and large parts, so quotients near ties and with long remainders both come up.
            let (num, den) = ((num >> shift).max(1), den);
            prop_assert_eq!(num as f64 / den as f64, nearest_f64(num, den));
        }

        #[test]
        fn shortest_decimals_convert_back_to_their_float(float in proptest::num::f64::NORMAL) {
            if let Ok(read) = Rational::from_f64_decimal(float) {
                prop_assert_eq!(read.to_f64(), float);
            }
        }

        #[test]
        fn display_round_trips(a in small()) {
            prop_assert_eq!(a.to_string().parse::<Rational>().unwrap(), a);
        }

        #[test]
        fn decimal_strings_round_trip(n in -1_000_000i128..1_000_000, digits in 0u32..6) {
            let value = Rational::new(n, 10i128.pow(digits)).unwrap();
            let text = value.to_decimal_string().unwrap();
            prop_assert_eq!(Rational::parse_decimal(&text).unwrap(), value);
        }
    }
}
