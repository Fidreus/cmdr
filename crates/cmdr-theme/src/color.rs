//! The strict color grammar a theme value must match, and its one canonical form.
//!
//! Accepted: `#rgb`, `#rrggbb`, `#rrggbbaa`, `rgb(r, g, b)`, `rgba(r, g, b, a)` (channels
//! integers 0–255, alpha a decimal 0–1), and `transparent`. Nothing else: no named colors,
//! no `hsl()`, no percentages, no `var()`, so a value can never smuggle CSS. Every color
//! leaves as `#rrggbbaa` (`Rgba::to_hex`), the only shape that reaches a style property.

use std::fmt;

/// One sRGB color with straight (not premultiplied) alpha, 8 bits per channel.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Rgba {
    /// Red, 0–255.
    pub r: u8,
    /// Green, 0–255.
    pub g: u8,
    /// Blue, 0–255.
    pub b: u8,
    /// Alpha, 0 (clear) – 255 (opaque).
    pub a: u8,
}

impl Rgba {
    /// An opaque color from `0xrrggbb`, for the key table's house values.
    pub const fn from_rgb_hex(hex: u32) -> Self {
        Self {
            r: (hex >> 16) as u8,
            g: (hex >> 8) as u8,
            b: hex as u8,
            a: 255,
        }
    }

    /// A color from `0xrrggbbaa`, for the key table's translucent house values.
    pub const fn from_rgba_hex(hex: u32) -> Self {
        Self {
            r: (hex >> 24) as u8,
            g: (hex >> 16) as u8,
            b: (hex >> 8) as u8,
            a: hex as u8,
        }
    }

    /// Whether the color hides what's beneath it completely.
    pub const fn is_opaque(self) -> bool {
        self.a == 255
    }

    /// The canonical form, `#rrggbbaa` in lowercase: the only shape a theme color takes on
    /// its way to CSS.
    pub fn to_hex(self) -> String {
        format!("#{:02x}{:02x}{:02x}{:02x}", self.r, self.g, self.b, self.a)
    }
}

impl fmt::Display for Rgba {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.to_hex())
    }
}

/// Parses one color value under the strict grammar. `None` means "not a color we take",
/// whatever the reason; the caller reports it as `BadColor` with the raw text.
pub(crate) fn parse_color(input: &str) -> Option<Rgba> {
    let s = input.trim();
    if s.eq_ignore_ascii_case("transparent") {
        return Some(Rgba { r: 0, g: 0, b: 0, a: 0 });
    }
    if let Some(hex) = s.strip_prefix('#') {
        return parse_hex(hex);
    }
    let lower = s.to_ascii_lowercase();
    if let Some(args) = lower.strip_prefix("rgba(").and_then(|rest| rest.strip_suffix(')')) {
        return parse_function(args, true);
    }
    if let Some(args) = lower.strip_prefix("rgb(").and_then(|rest| rest.strip_suffix(')')) {
        return parse_function(args, false);
    }
    None
}

fn parse_hex(hex: &str) -> Option<Rgba> {
    if !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let nibble = |i: usize| u8::from_str_radix(&hex[i..=i], 16).ok();
    let byte = |i: usize| u8::from_str_radix(&hex[i..i + 2], 16).ok();
    match hex.len() {
        3 => Some(Rgba {
            r: nibble(0)? * 17,
            g: nibble(1)? * 17,
            b: nibble(2)? * 17,
            a: 255,
        }),
        6 => Some(Rgba {
            r: byte(0)?,
            g: byte(2)?,
            b: byte(4)?,
            a: 255,
        }),
        8 => Some(Rgba {
            r: byte(0)?,
            g: byte(2)?,
            b: byte(4)?,
            a: byte(6)?,
        }),
        _ => None,
    }
}

fn parse_function(args: &str, with_alpha: bool) -> Option<Rgba> {
    let parts: Vec<&str> = args.split(',').map(str::trim).collect();
    let expected = if with_alpha { 4 } else { 3 };
    if parts.len() != expected {
        return None;
    }
    let channel = |p: &str| -> Option<u8> {
        if p.is_empty() || p.len() > 3 || !p.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        p.parse::<u16>().ok().and_then(|v| u8::try_from(v).ok())
    };
    let a = if with_alpha { parse_alpha(parts[3])? } else { 255 };
    Some(Rgba {
        r: channel(parts[0])?,
        g: channel(parts[1])?,
        b: channel(parts[2])?,
        a,
    })
}

/// A decimal 0–1 (`0`, `1`, `0.4`, `.4`, `1.0`), rounded to the nearest of 256 steps.
fn parse_alpha(p: &str) -> Option<u8> {
    if p.is_empty() || p.len() > 8 || !p.bytes().all(|b| b.is_ascii_digit() || b == b'.') {
        return None;
    }
    if p.bytes().filter(|&b| b == b'.').count() > 1 || p == "." {
        return None;
    }
    let value: f64 = p.parse().ok()?;
    if !(0.0..=1.0).contains(&value) {
        return None;
    }
    // In range by the check above, so the cast can't truncate.
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "0..=255 by the range check"
    )]
    Some((value * 255.0).round() as u8)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(input: &str) -> Option<String> {
        parse_color(input).map(Rgba::to_hex)
    }

    #[test]
    fn every_accepted_shape_canonicalizes_to_rrggbbaa() {
        let cases = [
            ("#abc", "#aabbccff"),
            ("#ABC", "#aabbccff"),
            ("#0000aa", "#0000aaff"),
            ("#0000AA80", "#0000aa80"),
            ("rgb(255, 213, 0)", "#ffd500ff"),
            ("RGB(1,2,3)", "#010203ff"),
            ("rgba(255, 213, 0, 0.4)", "#ffd50066"),
            ("rgba(255, 213, 100, .9)", "#ffd564e6"),
            ("rgba(0, 0, 0, 1)", "#000000ff"),
            ("rgba(0, 0, 0, 0)", "#00000000"),
            ("transparent", "#00000000"),
            ("  #fff  ", "#ffffffff"),
        ];
        for (input, want) in cases {
            assert_eq!(hex(input).as_deref(), Some(want), "{input}");
        }
    }

    #[test]
    fn anything_outside_the_grammar_is_refused() {
        let cases = [
            "",
            "#",
            "#ab",
            "#abcd",
            "#abcde",
            "#abcdefa",
            "#abcdefabc",
            "#ggg",
            "red",
            "system",
            "hsl(0, 100%, 50%)",
            "rgb(256, 0, 0)",
            "rgb(-1, 0, 0)",
            "rgb(1, 2)",
            "rgb(1, 2, 3, 0.5)",
            "rgba(1, 2, 3)",
            "rgba(1, 2, 3, 1.5)",
            "rgba(1, 2, 3, 50%)",
            "rgba(1, 2, 3, 1e-1)",
            "rgb(1 2 3)",
            "rgb(10%, 0, 0)",
            "var(--color-accent)",
            "#fff; } body { display:none",
            "url(https://example.invalid/x.png)",
            "rgb(1, 2, 3))",
            "#１２３",
        ];
        for input in cases {
            assert_eq!(hex(input), None, "{input:?} must be refused");
        }
    }

    #[test]
    fn opacity_means_alpha_one() {
        assert!(Rgba::from_rgb_hex(0x123456).is_opaque());
        assert!(!Rgba::from_rgba_hex(0x123456fe).is_opaque());
    }

    #[test]
    fn the_const_constructors_split_channels_in_order() {
        assert_eq!(Rgba::from_rgb_hex(0x0a0b0c).to_hex(), "#0a0b0cff");
        assert_eq!(Rgba::from_rgba_hex(0x0a0b0c0d).to_hex(), "#0a0b0c0d");
    }
}
