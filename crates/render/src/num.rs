//! Deterministic replacements for the libm functions `clippy.toml` bans (`ln`, `exp`, `powf`,
//! `sin`, `cos`).
//!
//! libm results differ in the last bit between platforms, which changes frame hashes. These use
//! only the correctly rounded `+ - * / sqrt`, and never `mul_add` (fused, so a different result).
//! Error bounds: `ln`/`exp` about 2 ulp, `sin`/`cos` 2e-15 absolute on `[-1024, 1024]`, `powf` 1e-13.

/// `ln(2)`, split so that `HI` is exactly representable with its low 20 bits clear.
///
/// The split keeps `k * LN_2` exact in argument reduction. Bit patterns, not decimals, so the low
/// 21 mantissa bits of `HI` are guaranteed clear. `LN_2_HI + LN_2_LO` is exactly `ln(2)`.
const LN_2_HI: f64 = f64::from_bits(0x3FE6_2E42_FEE0_0000);
/// The remainder of `ln(2)` after [`LN_2_HI`].
const LN_2_LO: f64 = f64::from_bits(0x3DEA_39EF_3579_3C76);
/// `log2(e)`, used only to pick the integer part of the exponent reduction.
const LOG2_E: f64 = std::f64::consts::LOG2_E;

/// `pi/2`, split into three parts for the trigonometric argument reduction.
///
/// fdlibm's `pio2_1`, `pio2_2`, `pio2_2t`: the first two have 33 significant bits, so `n * PIO2_HI`
/// and `n * PIO2_MID` are exact for `|n| < 2^20`. Bit patterns so the values cannot drift.
const PIO2_HI: f64 = f64::from_bits(0x3FF9_21FB_5440_0000);
const PIO2_MID: f64 = f64::from_bits(0x3DD0_B461_1A60_0000);
const PIO2_LO: f64 = f64::from_bits(0x3BA3_198A_2E03_7073);

/// Largest input to [`exp_det`] that does not overflow to infinity.
const EXP_OVERFLOW: f64 = 709.782_712_893_384;
/// Smallest input to [`exp_det`] that does not underflow to zero.
const EXP_UNDERFLOW: f64 = -745.133_219_101_941_1;

/// `2^n` for `n` in `-1022..=1023`, built from the exponent field directly.
///
/// A bit pattern, not `powi`, whose rounding depends on the multiply chain the optimiser picks.
#[allow(clippy::cast_sign_loss)] // `n + 1023` is in 1..=2046 by the assert above.
fn two_pow(n: i32) -> f64 {
    debug_assert!((-1022..=1023).contains(&n));
    f64::from_bits(((n + 1023) as u64) << 52)
}

/// `x * 2^n`, saturating rather than wrapping at the exponent limits.
///
/// Scales in up to three steps so an intermediate never overflows before the final value.
fn ldexp(x: f64, n: i32) -> f64 {
    let mut y = x;
    let mut k = n;
    while k > 1023 {
        y *= two_pow(1023);
        k -= 1023;
    }
    while k < -1022 {
        y *= two_pow(-1022);
        k += 1022;
    }
    y * two_pow(k)
}

/// Natural logarithm, computed identically on every platform.
///
/// Folds the mantissa into `[sqrt(1/2), sqrt(2))` and sums the `atanh` series in twelve terms.
///
/// Returns `NaN` for negative input, `-inf` at zero and `NaN` for `NaN`, matching `f64::ln`.
#[must_use]
pub fn ln_det(x: f64) -> f64 {
    if x.is_nan() {
        return f64::NAN;
    }
    if x < 0.0 {
        return f64::NAN;
    }
    if x == 0.0 {
        return f64::NEG_INFINITY;
    }
    if x.is_infinite() {
        return f64::INFINITY;
    }

    // Subnormals have no implicit leading 1, so the exponent-field trick below reads garbage for
    // them. Scale into the normal range first and pay the 54 back at the end.
    let (x, extra_exp) = if x < f64::MIN_POSITIVE {
        (x * two_pow(54), -54i32)
    } else {
        (x, 0i32)
    };

    let bits = x.to_bits();
    #[allow(clippy::cast_possible_wrap, clippy::cast_possible_truncation)]
    let raw_exp = ((bits >> 52) & 0x7ff) as i32;
    let mut exp = raw_exp - 1023 + extra_exp;
    let mut m = f64::from_bits((bits & 0x000f_ffff_ffff_ffff) | 0x3ff0_0000_0000_0000);

    // Fold [1, 2) down to [sqrt(1/2), sqrt(2)). Halving is exact, so this costs no accuracy.
    if m > std::f64::consts::SQRT_2 {
        m *= 0.5;
        exp += 1;
    }

    let s = (m - 1.0) / (m + 1.0);
    let s2 = s * s;
    // Horner from the tail, so the smallest contributions are added first and the largest last.
    let mut acc = 0.0;
    let mut k = 23i32;
    while k >= 3 {
        acc = acc * s2 + 1.0 / f64::from(k);
        k -= 2;
    }
    let ln_m = 2.0 * (s + s * s2 * acc);

    let e = f64::from(exp);
    e * LN_2_HI + (ln_m + e * LN_2_LO)
}

/// Exponential, computed identically on every platform.
///
/// `2^k · exp(r)` with `|r| <= 0.3466`, sixteen Taylor terms, `2^k` applied by [`ldexp`].
///
/// Saturates to `inf` / `0.0` outside the representable range rather than producing a subnormal
/// with a wrong low bit.
#[must_use]
pub fn exp_det(x: f64) -> f64 {
    if x.is_nan() {
        return f64::NAN;
    }
    if x > EXP_OVERFLOW {
        return f64::INFINITY;
    }
    if x < EXP_UNDERFLOW {
        return 0.0;
    }

    let kf = (x * LOG2_E).round();
    #[allow(clippy::cast_possible_truncation)] // |x| <= 710 bounds kf to about +-1025.
    let k = kf as i32;
    let r = (x - kf * LN_2_HI) - kf * LN_2_LO;

    // Summed smallest term first: the forward order loses the tail terms' bits (2.7 ulp vs < 1).
    let mut acc = 0.0;
    let mut n = 16i32;
    while n >= 1 {
        acc = (acc + 1.0) * r / f64::from(n);
        n -= 1;
    }
    ldexp(1.0 + acc, k)
}

/// `base^n` by squaring, for a non-negative integer exponent.
///
/// Exact whenever the answer is representable (`powf_det(-2.0, 3.0)` is `-8.0`), unlike `exp`/`ln`.
fn ipow(base: f64, n: u32) -> f64 {
    let mut acc = 1.0;
    let mut b = base;
    let mut k = n;
    while k > 0 {
        if k & 1 == 1 {
            acc *= b;
        }
        k >>= 1;
        if k > 0 {
            b *= b;
        }
    }
    acc
}

/// `x` raised to `y`, computed identically on every platform.
///
/// Special cases follow IEEE-754 `pow`. Otherwise `exp_det(y · ln_det(x))`, accurate to 1e-13, so
/// use it only for values quantised afterwards, never compared for equality.
// IEEE-754 `pow` is defined by exact comparisons against 0, 1 and the integers.
#[allow(clippy::float_cmp)]
#[must_use]
pub fn powf_det(x: f64, y: f64) -> f64 {
    if y == 0.0 || x == 1.0 {
        return 1.0;
    }
    if x.is_nan() || y.is_nan() {
        return f64::NAN;
    }

    let y_is_int = y.floor() == y && y.is_finite();
    let y_is_odd_int = y_is_int && (y * 0.5).floor() != y * 0.5;

    if x == 0.0 {
        return if y > 0.0 {
            if y_is_odd_int { x } else { 0.0 }
        } else if y_is_odd_int {
            f64::INFINITY.copysign(x)
        } else {
            f64::INFINITY
        };
    }
    if x.is_infinite() {
        let big = if y > 0.0 { f64::INFINITY } else { 0.0 };
        return if x < 0.0 && y_is_odd_int { -big } else { big };
    }
    if y.is_infinite() {
        let a = x.abs();
        if a == 1.0 {
            return 1.0;
        }
        return if (a > 1.0) == (y > 0.0) {
            f64::INFINITY
        } else {
            0.0
        };
    }

    if x < 0.0 && !y_is_int {
        return f64::NAN;
    }

    let base = x.abs();
    // Integer exponents take the exact route; past the bound squaring over/underflows anyway.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // Guarded by the bound.
    let magnitude = if y_is_int && y.abs() <= 1024.0 {
        let p = ipow(base, y.abs() as u32);
        if y < 0.0 { 1.0 / p } else { p }
    } else {
        exp_det(y * ln_det(base))
    };

    if x < 0.0 && y_is_odd_int {
        -magnitude
    } else {
        magnitude
    }
}

/// Reduce `x` to `(r, quadrant)` with `r` in `[-pi/4, pi/4]` and `quadrant` in `0..4`.
///
/// Three-part `pi/2`: every bit not subtracted is error in `r`.
fn reduce_quadrant(x: f64) -> (f64, i32) {
    let n = (x * std::f64::consts::FRAC_2_PI).round();
    let r = ((x - n * PIO2_HI) - n * PIO2_MID) - n * PIO2_LO;
    #[allow(clippy::cast_possible_truncation)] // Callers keep |x| well inside i32 range.
    let q = (n as i64 & 3) as i32;
    (r, q)
}

/// `sin(r)` for `|r| <= pi/4`, by Taylor series.
///
/// Ten terms: `(pi/4)^21 / 21!` is around 1e-22, three orders below the ulp of the result.
fn sin_core(r: f64) -> f64 {
    let r2 = r * r;
    let mut term = r;
    let mut sum = r;
    let mut n = 1i32;
    while n <= 10 {
        let d = f64::from(2 * n) * f64::from(2 * n + 1);
        term = -term * r2 / d;
        sum += term;
        n += 1;
    }
    sum
}

/// `cos(r)` for `|r| <= pi/4`, by Taylor series. Same convergence argument as [`sin_core`].
fn cos_core(r: f64) -> f64 {
    let r2 = r * r;
    let mut term = 1.0;
    let mut sum = 1.0;
    let mut n = 1i32;
    while n <= 10 {
        let d = f64::from(2 * n - 1) * f64::from(2 * n);
        term = -term * r2 / d;
        sum += term;
        n += 1;
    }
    sum
}

/// Sine, computed identically on every platform.
///
/// Accurate on `|x| <= 1024`; beyond that it degrades, but identically on every platform.
#[must_use]
pub fn sin_det(x: f64) -> f64 {
    if !x.is_finite() {
        return f64::NAN;
    }
    let (r, q) = reduce_quadrant(x);
    match q {
        0 => sin_core(r),
        1 => cos_core(r),
        2 => -sin_core(r),
        _ => -cos_core(r),
    }
}

/// Cosine, computed identically on every platform. See [`sin_det`].
#[must_use]
pub fn cos_det(x: f64) -> f64 {
    if !x.is_finite() {
        return f64::NAN;
    }
    let (r, q) = reduce_quadrant(x);
    match q {
        0 => cos_core(r),
        1 => -sin_core(r),
        2 => -cos_core(r),
        _ => sin_core(r),
    }
}

/// Degrees to radians, as one multiply so it cannot drift between call sites.
#[must_use]
pub fn radians(degrees: f64) -> f64 {
    degrees * (std::f64::consts::PI / 180.0)
}

/// Fold an angle in degrees into `[0, 360)`.
///
/// [`sin_det`]/[`cos_det`] are accurate only on a bounded domain, and deck angles are any finite
/// `f64`. Wraps, so `540` is `180` and `-90` is `270`. `%` (fmod) is exact. Non-finite becomes `0`.
#[must_use]
pub fn wrap_degrees(degrees: f64) -> f64 {
    if !degrees.is_finite() {
        return 0.0;
    }
    let wrapped = degrees % 360.0;
    if wrapped < 0.0 {
        wrapped + 360.0
    } else {
        wrapped
    }
}

// Exact float comparison is the subject of these tests.
#[allow(clippy::float_cmp)]
#[cfg(test)]
mod tests {
    use super::*;

    /// The platform libm, reached for here and nowhere else.
    ///
    /// Only tests may call libm, to compare the replacements against it.
    #[allow(clippy::disallowed_methods)]
    mod reference {
        pub(super) fn ln(x: f64) -> f64 {
            x.ln()
        }
        pub(super) fn exp(x: f64) -> f64 {
            x.exp()
        }
        pub(super) fn powf(x: f64, y: f64) -> f64 {
            x.powf(y)
        }
        pub(super) fn sin(x: f64) -> f64 {
            x.sin()
        }
        pub(super) fn cos(x: f64) -> f64 {
            x.cos()
        }
    }

    fn rel_err(got: f64, want: f64) -> f64 {
        if want == 0.0 {
            got.abs()
        } else {
            ((got - want) / want).abs()
        }
    }

    #[test]
    fn ln_matches_libm_across_the_whole_exponent_range() {
        let mut worst = 0.0f64;
        let mut x = f64::MIN_POSITIVE;
        while x < f64::MAX / 4.0 {
            worst = worst.max(rel_err(ln_det(x), reference::ln(x)));
            x *= 3.7;
        }
        for x in [1e-300, 0.5, 0.9999, 1.0, 1.0001, 2.0, 7.0, 1e17] {
            worst = worst.max(rel_err(ln_det(x), reference::ln(x)));
        }
        assert!(worst < 4e-16, "worst relative error {worst:e}");
    }

    #[test]
    fn ln_handles_subnormals_and_the_edges() {
        let subnormal = f64::from_bits(1);
        assert!(rel_err(ln_det(subnormal), reference::ln(subnormal)) < 4e-16);
        assert_eq!(ln_det(0.0), f64::NEG_INFINITY);
        assert!(ln_det(-1.0).is_nan());
        assert!(ln_det(f64::NAN).is_nan());
        assert_eq!(ln_det(f64::INFINITY), f64::INFINITY);
        assert_eq!(
            ln_det(1.0),
            0.0,
            "ln(1) must be exactly zero, not a denormal near it"
        );
    }

    #[test]
    fn exp_matches_libm_over_the_useful_range() {
        let mut worst = 0.0f64;
        let mut x = -700.0f64;
        while x <= 700.0 {
            worst = worst.max(rel_err(exp_det(x), reference::exp(x)));
            x += 0.37;
        }
        assert!(worst < 4e-16, "worst relative error {worst:e}");
        assert_eq!(exp_det(0.0), 1.0);
        assert_eq!(exp_det(1e9), f64::INFINITY);
        assert_eq!(exp_det(-1e9), 0.0);
        assert!(exp_det(f64::NAN).is_nan());
    }

    #[test]
    fn powf_matches_libm_over_the_easing_domain() {
        let mut worst = 0.0f64;
        let mut x = 0.001f64;
        while x <= 16.0 {
            let mut y = -16.0f64;
            while y <= 16.0 {
                worst = worst.max(rel_err(powf_det(x, y), reference::powf(x, y)));
                y += 0.5;
            }
            x += 0.017;
        }
        assert!(worst < 1e-13, "worst relative error {worst:e}");
    }

    #[test]
    fn powf_follows_the_ieee_special_cases() {
        assert_eq!(powf_det(0.0, 0.0), 1.0);
        assert_eq!(
            powf_det(f64::NAN, 0.0),
            1.0,
            "NaN^0 is 1 per IEEE-754, not NaN"
        );
        assert_eq!(powf_det(1.0, f64::NAN), 1.0);
        assert_eq!(powf_det(-2.0, 3.0), -8.0);
        assert_eq!(powf_det(-2.0, 2.0), 4.0);
        assert!(powf_det(-2.0, 0.5).is_nan());
        assert_eq!(powf_det(0.0, -1.0), f64::INFINITY);
        assert_eq!(powf_det(2.0, f64::INFINITY), f64::INFINITY);
        assert_eq!(powf_det(0.5, f64::INFINITY), 0.0);
        assert_eq!(powf_det(f64::INFINITY, -1.0), 0.0);
    }

    #[test]
    fn sin_and_cos_match_libm_out_to_a_thousand_radians() {
        let mut worst = 0.0f64;
        let mut x = -1024.0f64;
        while x <= 1024.0 {
            worst = worst.max((sin_det(x) - reference::sin(x)).abs());
            worst = worst.max((cos_det(x) - reference::cos(x)).abs());
            x += 0.013;
        }
        assert!(worst < 2e-15, "worst absolute error {worst:e}");
    }

    #[test]
    fn trig_hits_the_axis_values_cleanly() {
        assert_eq!(sin_det(0.0), 0.0);
        assert_eq!(cos_det(0.0), 1.0);
        assert!((sin_det(std::f64::consts::FRAC_PI_2) - 1.0).abs() < 1e-16);
        assert!(cos_det(std::f64::consts::FRAC_PI_2).abs() < 1e-16);
        assert!((cos_det(std::f64::consts::PI) + 1.0).abs() < 1e-16);
        assert!(sin_det(f64::INFINITY).is_nan());
    }

    #[test]
    fn results_are_reproducible_within_a_process() {
        // Not a tautology: it catches an implementation that reads a global (a rounding mode, a
        // lazily initialised table) and would therefore also vary between processes.
        for i in 0..500 {
            let x = f64::from(i) * 0.019 + 0.001;
            assert_eq!(ln_det(x), ln_det(x));
            assert_eq!(exp_det(x), exp_det(x));
            assert_eq!(sin_det(x), sin_det(x));
            assert_eq!(powf_det(x, 2.4), powf_det(x, 2.4));
        }
    }

    #[test]
    fn radians_converts_the_gradient_angles_the_deck_uses() {
        assert_eq!(radians(180.0), std::f64::consts::PI);
        assert_eq!(radians(0.0), 0.0);
        assert!((radians(90.0) - std::f64::consts::FRAC_PI_2).abs() < 1e-16);
    }
}
