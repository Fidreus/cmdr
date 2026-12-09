//! The contrast math completion needs, in one place: WCAG 2 relative luminance and
//! contrast ratio, `color-mix(in srgb, …)` as CSS computes it, compositing onto an opaque
//! backdrop, and the two pick shapes (black or white, and stepping toward a color until a
//! target ratio holds). Every result is 8-bit, so a ratio is measured on exactly the color
//! that ships.

use crate::color::Rgba;

/// Black, the dark end of every black-or-white pick.
pub(crate) const BLACK: Rgba = Rgba::from_rgb_hex(0x000000);
/// White, the light end of every black-or-white pick.
pub(crate) const WHITE: Rgba = Rgba::from_rgb_hex(0xffffff);

/// WCAG 2 relative luminance of a color's RGB channels (alpha ignored).
pub(crate) fn luminance(color: Rgba) -> f64 {
    let linear = |channel: u8| {
        let c = f64::from(channel) / 255.0;
        if c <= 0.040_45 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * linear(color.r) + 0.7152 * linear(color.g) + 0.0722 * linear(color.b)
}

/// WCAG 2 contrast ratio between two colors' RGB channels, 1–21. Composite a translucent
/// color first (`over`): the ratio of what shows is what counts.
pub(crate) fn contrast(a: Rgba, b: Rgba) -> f64 {
    let (la, lb) = (luminance(a), luminance(b));
    let (light, dark) = if la >= lb { (la, lb) } else { (lb, la) };
    (light + 0.05) / (dark + 0.05)
}

fn to_u8(value: f64) -> u8 {
    // Clamped to 0..=255 first, so the cast can't truncate or wrap.
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "clamped to 0..=255 above"
    )]
    let byte = value.round().clamp(0.0, 255.0) as u8;
    byte
}

/// `color-mix(in srgb, a <share_of_a × 100>%, b)`, as CSS computes it: alpha is
/// interpolated, and the channels are interpolated premultiplied, then un-premultiplied.
/// `share_of_a` is 0–1.
pub(crate) fn mix(a: Rgba, b: Rgba, share_of_a: f64) -> Rgba {
    let p = share_of_a.clamp(0.0, 1.0);
    let (aa, ba) = (f64::from(a.a) / 255.0, f64::from(b.a) / 255.0);
    let alpha = aa * p + ba * (1.0 - p);
    if alpha <= 0.0 {
        return Rgba { r: 0, g: 0, b: 0, a: 0 };
    }
    let channel = |x: u8, y: u8| to_u8((f64::from(x) * aa * p + f64::from(y) * ba * (1.0 - p)) / alpha);
    Rgba {
        r: channel(a.r, b.r),
        g: channel(a.g, b.g),
        b: channel(a.b, b.b),
        a: to_u8(alpha * 255.0),
    }
}

/// `color` painted over an opaque `backdrop`: what the eye sees, always opaque.
pub(crate) fn over(color: Rgba, backdrop: Rgba) -> Rgba {
    let alpha = f64::from(color.a) / 255.0;
    let channel = |x: u8, y: u8| to_u8(f64::from(x) * alpha + f64::from(y) * (1.0 - alpha));
    Rgba {
        r: channel(color.r, backdrop.r),
        g: channel(color.g, backdrop.g),
        b: channel(color.b, backdrop.b),
        a: 255,
    }
}

/// Black or white, whichever reads better on `backdrop` (opaque). One of the two always
/// reaches 4.58:1, so this is the floor every other pick falls back to.
pub(crate) fn black_or_white(backdrop: Rgba) -> Rgba {
    if contrast(BLACK, backdrop) >= contrast(WHITE, backdrop) {
        BLACK
    } else {
        WHITE
    }
}

/// The first color on the path from `start` toward `toward`, in 1% steps, that reaches
/// `target` against `backdrop` (all opaque). If even `toward` falls short, the path goes
/// on from `toward` to black or white, so the result always reaches any target up to
/// 4.58:1: the nearest passing step, keeping as much of `start`'s hue as the target allows.
pub(crate) fn step_until(start: Rgba, toward: Rgba, backdrop: Rgba, target: f64) -> Rgba {
    let floor = black_or_white(backdrop);
    for (from, to) in [(start, toward), (toward, floor)] {
        for step in 0..=100_u8 {
            let candidate = mix(to, from, f64::from(step) / 100.0);
            if contrast(candidate, backdrop) >= target {
                return candidate;
            }
        }
    }
    floor
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(value: u32) -> Rgba {
        Rgba::from_rgb_hex(value)
    }

    #[test]
    fn contrast_matches_the_wcag_reference_values() {
        assert!((contrast(BLACK, WHITE) - 21.0).abs() < 1e-9);
        assert!((contrast(WHITE, WHITE) - 1.0).abs() < 1e-9);
        // #767676 on white is the classic 4.54:1.
        assert!((contrast(hex(0x767676), WHITE) - 4.54).abs() < 0.01);
        // Symmetric.
        assert!((contrast(hex(0x123456), hex(0xabcdef)) - contrast(hex(0xabcdef), hex(0x123456))).abs() < 1e-12);
    }

    #[test]
    fn mix_follows_css_color_mix_in_srgb() {
        // `color-mix(in srgb, #262626, white 44%)` is the house control border, #858585.
        assert_eq!(mix(hex(0x262626), WHITE, 0.56), hex(0x858585));
        assert_eq!(mix(hex(0x102030), hex(0x405060), 1.0), hex(0x102030));
        assert_eq!(mix(hex(0x102030), hex(0x405060), 0.0), hex(0x405060));
        // Translucent mixes interpolate premultiplied: mixing with transparent keeps the hue.
        let clear = Rgba { r: 0, g: 0, b: 0, a: 0 };
        assert_eq!(mix(hex(0xff0000), clear, 0.15), Rgba::from_rgba_hex(0xff000026));
    }

    #[test]
    fn over_composites_onto_an_opaque_backdrop() {
        // The house light cursor, gold at 20%, over white.
        assert_eq!(over(Rgba::from_rgba_hex(0xd4a00633), WHITE), hex(0xf6eccd));
        assert_eq!(over(hex(0x123456), WHITE), hex(0x123456));
        assert_eq!(over(Rgba::from_rgba_hex(0x12345600), WHITE), WHITE);
    }

    #[test]
    fn black_or_white_always_reaches_aa() {
        for value in [0x000000, 0x777777, 0x767676, 0x808080, 0xff0000, 0x0000ff, 0xffffff] {
            let backdrop = hex(value);
            assert!(contrast(black_or_white(backdrop), backdrop) >= 4.58, "{value:06x}");
        }
    }

    #[test]
    fn step_until_takes_the_nearest_passing_step() {
        // Already passing: the start itself.
        assert_eq!(step_until(hex(0x000000), WHITE, WHITE, 4.5), BLACK);
        // House danger on its light tint falls short of 7:1, so it darkens toward the text.
        let picked = step_until(hex(0xd32f2f), hex(0x262626), hex(0xfcf2f2), 7.0);
        assert!(contrast(picked, hex(0xfcf2f2)) >= 7.0);
        assert_ne!(picked, hex(0x262626));
        // A `toward` that can't reach the target hands over to black or white.
        let gray = hex(0x808080);
        let picked = step_until(gray, hex(0x888888), gray, 4.5);
        assert!(contrast(picked, gray) >= 4.5);
    }
}
