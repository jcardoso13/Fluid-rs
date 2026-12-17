//! Shopify color filters (`color_to_rgb`, `color_to_hex`, `color_to_hsl`,
//! `color_extract`, `color_modify`, `color_brightness`, `color_saturate`,
//! `color_desaturate`, `color_lighten`, `color_darken`, `color_difference`,
//! `brightness_difference`, `color_contrast`), mirroring Fluid v3 `ColorFilters`.

use crate::context::TemplateContext;
use crate::error::{LiquidError, Result};
use crate::filters::{FilterArgs, FilterRegistry};
use crate::number::Number;
use crate::value::Value;
use rust_decimal::prelude::ToPrimitive;
use rust_decimal::Decimal;

/// Registers all 13 Shopify color filters.
pub fn register(registry: &mut FilterRegistry) {
    registry.register("color_to_rgb", color_to_rgb);
    registry.register("color_to_hex", color_to_hex);
    registry.register("color_to_hsl", color_to_hsl);
    registry.register("color_extract", color_extract);
    registry.register("color_modify", color_modify);
    registry.register("color_brightness", color_brightness);
    registry.register("color_saturate", color_saturate);
    registry.register("color_desaturate", color_desaturate);
    registry.register("color_lighten", color_lighten);
    registry.register("color_darken", color_darken);
    registry.register("color_difference", color_difference);
    registry.register("brightness_difference", brightness_difference);
    registry.register("color_contrast", color_contrast);
}

#[derive(Clone, Copy)]
struct HexColor {
    r: i32,
    g: i32,
    b: i32,
}

#[derive(Clone, Copy)]
struct RgbColor {
    r: i32,
    g: i32,
    b: i32,
    a: f64,
}

#[derive(Clone, Copy)]
struct HslColor {
    h: f64,
    s: f64,
    l: f64,
    a: f64,
}

enum ParsedColor {
    Hex(HexColor),
    Rgb(RgbColor),
    Hsl(HslColor),
}

fn round_ties_even(x: f64) -> f64 {
    x.round_ties_even()
}

fn round_digits_ties_even(x: f64, digits: i32) -> f64 {
    let factor = 10f64.powi(digits);
    let r = (x * factor).round_ties_even() / factor;
    if r == 0.0 { 0.0 } else { r }
}

fn fmt_double(v: f64) -> String {
    let v = if v == 0.0 { 0.0 } else { v };
    if v.fract() == 0.0 && v.abs() < 1e15 {
        format!("{}", v as i64)
    } else {
        // Trim float representation artifacts while keeping invariant formatting.
        let s = format!("{v:.10}");
        let s = s.trim_end_matches('0').trim_end_matches('.');
        if s == "-0" { "0".to_string() } else { s.to_string() }
    }
}

fn is_color_separator(c: char) -> bool {
    matches!(c, '(' | ')' | ',' | ' ' | '\t' | '\r' | '\n' | '\x0C')
}

fn try_read_component<'a>(remaining: &mut &'a str) -> Option<&'a str> {
    let trimmed = remaining.trim_start_matches(is_color_separator);
    if trimmed.is_empty() {
        *remaining = trimmed;
        return None;
    }
    let end = trimmed.find(is_color_separator).unwrap_or(trimmed.len());
    let component = &trimmed[..end];
    *remaining = &trimmed[end..];
    Some(component)
}

fn try_read_components(mut remaining: &str) -> Option<(&str, &str, &str, &str)> {
    let first = try_read_component(&mut remaining)?;
    let second = try_read_component(&mut remaining)?;
    let third = try_read_component(&mut remaining)?;
    let alpha = try_read_component(&mut remaining).unwrap_or("");
    if try_read_component(&mut remaining).is_some() {
        return None;
    }
    Some((first, second, third, alpha))
}

fn try_parse_number(s: &str) -> Option<f64> {
    if s.is_empty() || !s.as_bytes().last()?.is_ascii_digit() {
        return None;
    }
    let n: f64 = s.parse().ok()?;
    if n.is_nan() || n.is_infinite() {
        return None;
    }
    Some(n)
}

fn clamp(value: f64, max: f64) -> f64 {
    value.clamp(0.0, max)
}

fn try_parse_percentage(s: &str) -> Option<f64> {
    let inner = s.strip_suffix('%')?;
    let n = try_parse_number(inner)?;
    Some(clamp(n, 100.0) / 100.0)
}

fn try_parse_alpha(s: &str) -> Option<f64> {
    if s.is_empty() {
        return Some(1.0);
    }
    if s.ends_with('%') {
        return try_parse_percentage(s);
    }
    let n = try_parse_number(s)?;
    Some(clamp(n, 1.0))
}

fn try_parse_rgb_component(s: &str) -> Option<i32> {
    let number = if s.ends_with('%') {
        try_parse_percentage(s)? * 255.0
    } else {
        clamp(try_parse_number(s)?, 255.0)
    };
    // Fluid uses MidpointRounding.AwayFromZero here (`f64::round` rounds half away from zero).
    Some(number.round() as i32)
}

fn try_parse_hue(s: &str) -> Option<f64> {
    let lower = s.to_ascii_lowercase();
    let (revolution, suffix_len) = if lower.ends_with("grad") {
        (400.0, 4)
    } else if lower.ends_with("rad") {
        (2.0 * std::f64::consts::PI, 3)
    } else if lower.ends_with("turn") {
        (1.0, 4)
    } else if lower.ends_with("deg") {
        (360.0, 3)
    } else {
        (360.0, 0)
    };

    let mut hue = try_parse_number(&s[..s.len() - suffix_len])?;
    hue %= revolution;
    if suffix_len != 0 && revolution != 360.0 {
        hue = hue / revolution * 360.0;
    }
    if hue < 0.0 {
        hue += 360.0;
    }
    if hue >= 360.0 {
        hue = 0.0;
    }
    Some(hue)
}

impl HexColor {
    fn try_parse(s: &str) -> Option<Self> {
        let bytes = s.as_bytes();
        if (bytes.len() != 4 && bytes.len() != 7) || bytes[0] != b'#' {
            return None;
        }
        let mut num: u32 = 0;
        for &b in &bytes[1..] {
            let d = match b {
                b'0'..=b'9' => (b - b'0') as u32,
                b'a'..=b'f' => (b - b'a' + 10) as u32,
                b'A'..=b'F' => (b - b'A' + 10) as u32,
                _ => return None,
            };
            num = (num << 4) | d;
        }
        if bytes.len() == 4 {
            Some(HexColor {
                r: ((num >> 8) * 17) as i32,
                g: (((num >> 4) & 15) * 17) as i32,
                b: ((num & 15) * 17) as i32,
            })
        } else {
            Some(HexColor {
                r: (num >> 16) as i32,
                g: ((num >> 8) & 255) as i32,
                b: (num & 255) as i32,
            })
        }
    }

    fn from_rgb(c: RgbColor) -> Self {
        HexColor { r: c.r, g: c.g, b: c.b }
    }

    fn from_hsl(c: HslColor) -> Result<Self> {
        Ok(Self::from_rgb(RgbColor::from_hsl(c)?))
    }

    fn to_css(self) -> String {
        format!("#{:02x}{:02x}{:02x}", self.r, self.g, self.b)
    }
}

impl RgbColor {
    fn new(r: i32, g: i32, b: i32, a: f64) -> Result<Self> {
        if !(0..=255).contains(&r) {
            return Err(LiquidError::runtime("The red value must in rage [0-255]"));
        }
        if !(0..=255).contains(&g) {
            return Err(LiquidError::runtime("The green value must in rage [0-255]"));
        }
        if !(0..=255).contains(&b) {
            return Err(LiquidError::runtime("The blue value must in rage [0-255]"));
        }
        if !(0.0..=1.0).contains(&a) {
            return Err(LiquidError::runtime("The alpha value must in rage [0-1]"));
        }
        Ok(RgbColor { r, g, b, a })
    }

    fn from_hex(c: HexColor) -> Self {
        RgbColor { r: c.r, g: c.g, b: c.b, a: 1.0 }
    }

    fn try_parse(s: &str) -> Option<Self> {
        let rest = s
            .strip_prefix("rgb(")
            .or_else(|| s.strip_prefix("rgba("))?
            .strip_suffix(')')?;
        let (r_s, g_s, b_s, a_s) = try_read_components(rest)?;
        let pct = r_s.ends_with('%');
        if g_s.ends_with('%') != pct || b_s.ends_with('%') != pct {
            return None;
        }
        let r = try_parse_rgb_component(r_s)?;
        let g = try_parse_rgb_component(g_s)?;
        let b = try_parse_rgb_component(b_s)?;
        let a = try_parse_alpha(a_s)?;
        RgbColor::new(r, g, b, a).ok()
    }

    fn qqh_to_rgb(q1: f64, q2: f64, mut hue: f64) -> f64 {
        if hue > 360.0 {
            hue -= 360.0;
        } else if hue < 0.0 {
            hue += 360.0;
        }
        if hue < 60.0 {
            q1 + (q2 - q1) * hue / 60.0
        } else if hue < 180.0 {
            q2
        } else if hue < 240.0 {
            q1 + (q2 - q1) * (240.0 - hue) / 60.0
        } else {
            q1
        }
    }

    fn from_hsl(hsl: HslColor) -> Result<Self> {
        let p2 = if hsl.l <= 0.5 {
            hsl.l * (1.0 + hsl.s)
        } else {
            hsl.l + hsl.s - hsl.l * hsl.s
        };
        let p1 = 2.0 * hsl.l - p2;
        let (r, g, b) = if hsl.s == 0.0 {
            (hsl.l, hsl.l, hsl.l)
        } else {
            (
                Self::qqh_to_rgb(p1, p2, hsl.h + 120.0),
                Self::qqh_to_rgb(p1, p2, hsl.h),
                Self::qqh_to_rgb(p1, p2, hsl.h - 120.0),
            )
        };
        RgbColor::new(
            round_ties_even(r * 255.0) as i32,
            round_ties_even(g * 255.0) as i32,
            round_ties_even(b * 255.0) as i32,
            hsl.a,
        )
    }

    fn to_css(self) -> String {
        if self.a == 1.0 {
            format!("rgb({}, {}, {})", self.r, self.g, self.b)
        } else {
            let a = round_digits_ties_even(self.a, 1);
            format!("rgba({}, {}, {}, {})", self.r, self.g, self.b, fmt_double(a))
        }
    }
}

impl HslColor {
    fn new(h: f64, s: f64, l: f64, a: f64) -> Result<Self> {
        if !(0.0..=360.0).contains(&h) {
            return Err(LiquidError::runtime("The hue value must in rage [0-360]"));
        }
        if !(0.0..=1.0).contains(&s) {
            return Err(LiquidError::runtime("The saturation value must in rage [0-1]"));
        }
        if !(0.0..=1.0).contains(&l) {
            return Err(LiquidError::runtime("The lightness value must in rage [0-1]"));
        }
        if !(0.0..=1.0).contains(&a) {
            return Err(LiquidError::runtime("The alpha value must in rage [0-1]"));
        }
        Ok(HslColor { h, s, l, a })
    }

    fn try_parse(s: &str) -> Option<Self> {
        let rest = s
            .strip_prefix("hsl(")
            .or_else(|| s.strip_prefix("hsla("))?
            .strip_suffix(')')?;
        let (h_s, s_s, l_s, a_s) = try_read_components(rest)?;
        let h = try_parse_hue(h_s)?;
        let sat = try_parse_percentage(s_s)?;
        let lig = try_parse_percentage(l_s)?;
        let a = try_parse_alpha(a_s)?;
        HslColor::new(h, sat, lig, a).ok()
    }

    fn from_hex(c: HexColor) -> Self {
        Self::from_rgb(RgbColor::from_hex(c))
    }

    fn from_rgb(c: RgbColor) -> Self {
        let r = c.r as f64 / 255.0;
        let g = c.g as f64 / 255.0;
        let b = c.b as f64 / 255.0;
        let max = r.max(g).max(b);
        let min = r.min(g).min(b);
        let diff = max - min;
        let l = (max + min) / 2.0;

        let (h, s) = if diff.abs() < 0.00001 {
            (0.0, 0.0)
        } else {
            let s = if l <= 0.5 {
                diff / (max + min)
            } else {
                diff / (2.0 - max - min)
            };
            let r_dist = (max - r) / diff;
            let g_dist = (max - g) / diff;
            let b_dist = (max - b) / diff;
            let mut h = if r == max {
                b_dist - g_dist
            } else if g == max {
                2.0 + r_dist - b_dist
            } else {
                4.0 + g_dist - r_dist
            };
            h *= 60.0;
            if h < 0.0 {
                h += 360.0;
            }
            (h, s)
        };

        HslColor {
            h: round_ties_even(h),
            s: round_digits_ties_even(s, 2),
            l: round_digits_ties_even(l, 2),
            a: c.a,
        }
    }

    fn to_css(self) -> String {
        let h = fmt_double(self.h);
        let s = fmt_double(round_digits_ties_even(self.s * 100.0, 10));
        let l = fmt_double(round_digits_ties_even(self.l * 100.0, 10));
        if self.a == 1.0 {
            format!("hsl({h}, {s}%, {l}%)")
        } else {
            let a = round_digits_ties_even(self.a, 1);
            format!("hsla({h}, {s}%, {l}%, {})", fmt_double(a))
        }
    }
}

fn parse_any_color(s: &str) -> Option<ParsedColor> {
    if let Some(c) = HexColor::try_parse(s) {
        Some(ParsedColor::Hex(c))
    } else if let Some(c) = RgbColor::try_parse(s) {
        Some(ParsedColor::Rgb(c))
    } else if let Some(c) = HslColor::try_parse(s) {
        Some(ParsedColor::Hsl(c))
    } else {
        None
    }
}

fn parse_as_rgb(s: &str) -> Option<RgbColor> {
    match parse_any_color(s)? {
        ParsedColor::Hex(c) => Some(RgbColor::from_hex(c)),
        ParsedColor::Rgb(c) => Some(c),
        ParsedColor::Hsl(c) => RgbColor::from_hsl(c).ok(),
    }
}

fn color_to_rgb(input: &Value, _args: &FilterArgs, _ctx: &mut TemplateContext) -> Result<Value> {
    let s = input.to_string_value();
    if let Some(hex) = HexColor::try_parse(&s) {
        Ok(Value::str(RgbColor::from_hex(hex).to_css()))
    } else if let Some(hsl) = HslColor::try_parse(&s) {
        Ok(Value::str(RgbColor::from_hsl(hsl)?.to_css()))
    } else {
        Ok(Value::Empty)
    }
}

fn color_to_hex(input: &Value, _args: &FilterArgs, _ctx: &mut TemplateContext) -> Result<Value> {
    let s = input.to_string_value();
    if let Some(rgb) = RgbColor::try_parse(&s) {
        Ok(Value::str(HexColor::from_rgb(rgb).to_css()))
    } else if let Some(hsl) = HslColor::try_parse(&s) {
        Ok(Value::str(HexColor::from_hsl(hsl)?.to_css()))
    } else {
        Ok(Value::Empty)
    }
}

fn color_to_hsl(input: &Value, _args: &FilterArgs, _ctx: &mut TemplateContext) -> Result<Value> {
    let s = input.to_string_value();
    if let Some(hex) = HexColor::try_parse(&s) {
        Ok(Value::str(HslColor::from_hex(hex).to_css()))
    } else if let Some(rgb) = RgbColor::try_parse(&s) {
        Ok(Value::str(HslColor::from_rgb(rgb).to_css()))
    } else {
        Ok(Value::Empty)
    }
}

fn color_extract(input: &Value, args: &FilterArgs, _ctx: &mut TemplateContext) -> Result<Value> {
    let s = input.to_string_value();
    let (rgb, hsl) = match parse_any_color(&s) {
        Some(ParsedColor::Hex(hex)) => (RgbColor::from_hex(hex), HslColor::from_hex(hex)),
        Some(ParsedColor::Rgb(rgb)) => (rgb, HslColor::from_rgb(rgb)),
        Some(ParsedColor::Hsl(hsl)) => (RgbColor::from_hsl(hsl)?, hsl),
        None => return Ok(Value::Empty),
    };

    let component = args.at(0).to_string_value();
    let out = match component.as_str() {
        "alpha" => fmt_double(rgb.a),
        "red" => rgb.r.to_string(),
        "green" => rgb.g.to_string(),
        "blue" => rgb.b.to_string(),
        "hue" => fmt_double(hsl.h),
        "saturation" => (round_ties_even(hsl.s * 100.0) as i32).to_string(),
        "lightness" => (round_ties_even(hsl.l * 100.0) as i32).to_string(),
        _ => return Ok(Value::Empty),
    };
    Ok(Value::str(out))
}

fn color_modify(input: &Value, args: &FilterArgs, _ctx: &mut TemplateContext) -> Result<Value> {
    let s = input.to_string_value();
    let Some(parsed) = parse_any_color(&s) else {
        return Ok(Value::Empty);
    };

    let component = args.at(0).to_string_value();
    let num = args.at(1).to_number().to_decimal();
    let modified_f = num.to_f64().unwrap_or(0.0);
    let modified_i = num.trunc().to_i32().unwrap_or(0);

    match parsed {
        ParsedColor::Rgb(rgb) => {
            let hsl = HslColor::from_rgb(rgb);
            let out = match component.as_str() {
                "alpha" => RgbColor::new(rgb.r, rgb.g, rgb.b, modified_f)?.to_css(),
                "red" => RgbColor::new(modified_i, rgb.g, rgb.b, rgb.a)?.to_css(),
                "green" => RgbColor::new(rgb.r, modified_i, rgb.b, rgb.a)?.to_css(),
                "blue" => RgbColor::new(rgb.r, rgb.g, modified_i, rgb.a)?.to_css(),
                "hue" => RgbColor::from_hsl(HslColor::new(modified_i as f64, hsl.s, hsl.l, hsl.a)?)?.to_css(),
                "saturation" => RgbColor::from_hsl(HslColor::new(hsl.h, modified_f / 100.0, hsl.l, hsl.a)?)?.to_css(),
                "lightness" => RgbColor::from_hsl(HslColor::new(hsl.h, hsl.s, modified_f / 100.0, hsl.a)?)?.to_css(),
                _ => return Ok(Value::Empty),
            };
            Ok(Value::str(out))
        }
        ParsedColor::Hsl(hsl) => {
            let rgb = RgbColor::from_hsl(hsl)?;
            let out = match component.as_str() {
                "alpha" => HslColor::from_rgb(RgbColor::new(rgb.r, rgb.g, rgb.b, modified_f)?).to_css(),
                "red" => HslColor::from_rgb(RgbColor::new(modified_i, rgb.g, rgb.b, rgb.a)?).to_css(),
                "green" => HslColor::from_rgb(RgbColor::new(rgb.r, modified_i, rgb.b, rgb.a)?).to_css(),
                "blue" => HslColor::from_rgb(RgbColor::new(rgb.r, rgb.g, modified_i, rgb.a)?).to_css(),
                "hue" => HslColor::new(modified_i as f64, hsl.s, hsl.l, hsl.a)?.to_css(),
                "saturation" => HslColor::new(hsl.h, modified_f / 100.0, hsl.l, hsl.a)?.to_css(),
                "lightness" => HslColor::new(hsl.h, hsl.s, modified_f / 100.0, hsl.a)?.to_css(),
                _ => return Ok(Value::Empty),
            };
            Ok(Value::str(out))
        }
        ParsedColor::Hex(hex) => {
            let rgb = RgbColor::from_hex(hex);
            let hsl = HslColor::from_hex(hex);
            let out = match component.as_str() {
                "alpha" => RgbColor::new(rgb.r, rgb.g, rgb.b, modified_f)?.to_css(),
                "red" => HexColor::from_rgb(RgbColor::new(modified_i, rgb.g, rgb.b, rgb.a)?).to_css(),
                "green" => HexColor::from_rgb(RgbColor::new(rgb.r, modified_i, rgb.b, rgb.a)?).to_css(),
                "blue" => HexColor::from_rgb(RgbColor::new(rgb.r, rgb.g, modified_i, rgb.a)?).to_css(),
                "hue" => HexColor::from_hsl(HslColor::new(modified_i as f64, hsl.s, hsl.l, hsl.a)?)?.to_css(),
                "saturation" => HexColor::from_hsl(HslColor::new(hsl.h, modified_f / 100.0, hsl.l, hsl.a)?)?.to_css(),
                "lightness" => HexColor::from_hsl(HslColor::new(hsl.h, hsl.s, modified_f / 100.0, hsl.a)?)?.to_css(),
                _ => return Ok(Value::Empty),
            };
            Ok(Value::str(out))
        }
    }
}

fn color_brightness(input: &Value, _args: &FilterArgs, _ctx: &mut TemplateContext) -> Result<Value> {
    let Some(rgb) = parse_as_rgb(&input.to_string_value()) else {
        return Ok(Value::Empty);
    };
    let brightness = (rgb.r * 299 + rgb.g * 587 + rgb.b * 114) as f64 / 1000.0;
    let rounded = round_digits_ties_even(brightness, 2);
    let dec = Decimal::try_from(rounded).unwrap_or(Decimal::ZERO).normalize();
    Ok(Value::Number(Number(dec)))
}

fn adjust_hsl(
    input: &Value,
    args: &FilterArgs,
    adjust: impl FnOnce(HslColor, f64) -> Result<HslColor>,
) -> Result<Value> {
    let Some(parsed) = parse_any_color(&input.to_string_value()) else {
        return Ok(Value::Empty);
    };
    let delta = args.at(0).to_number().to_decimal().to_f64().unwrap_or(0.0);
    let out = match parsed {
        ParsedColor::Hex(hex) => {
            let hsl = adjust(HslColor::from_hex(hex), delta)?;
            HexColor::from_hsl(hsl)?.to_css()
        }
        ParsedColor::Hsl(hsl) => adjust(hsl, delta)?.to_css(),
        ParsedColor::Rgb(rgb) => {
            let hsl = adjust(HslColor::from_rgb(rgb), delta)?;
            RgbColor::from_hsl(hsl)?.to_css()
        }
    };
    Ok(Value::str(out))
}

fn color_saturate(input: &Value, args: &FilterArgs, _ctx: &mut TemplateContext) -> Result<Value> {
    adjust_hsl(input, args, |hsl, delta| {
        let s = (hsl.s * 100.0 + delta) / 100.0;
        HslColor::new(hsl.h, s, hsl.l, hsl.a)
    })
}

fn color_desaturate(input: &Value, args: &FilterArgs, _ctx: &mut TemplateContext) -> Result<Value> {
    adjust_hsl(input, args, |hsl, delta| {
        let s = (hsl.s * 100.0 - delta) / 100.0;
        HslColor::new(hsl.h, s, hsl.l, hsl.a)
    })
}

fn color_lighten(input: &Value, args: &FilterArgs, _ctx: &mut TemplateContext) -> Result<Value> {
    adjust_hsl(input, args, |hsl, delta| {
        let l = (hsl.l * 100.0 + delta) / 100.0;
        HslColor::new(hsl.h, hsl.s, l, hsl.a)
    })
}

fn color_darken(input: &Value, args: &FilterArgs, _ctx: &mut TemplateContext) -> Result<Value> {
    adjust_hsl(input, args, |hsl, delta| {
        let l = (hsl.l * 100.0 - delta) / 100.0;
        HslColor::new(hsl.h, hsl.s, l, hsl.a)
    })
}

fn color_difference(input: &Value, args: &FilterArgs, _ctx: &mut TemplateContext) -> Result<Value> {
    let Some(c1) = parse_as_rgb(&input.to_string_value()) else {
        return Ok(Value::Empty);
    };
    let Some(c2) = parse_as_rgb(&args.at(0).to_string_value()) else {
        return Ok(Value::Empty);
    };
    let diff = (c1.r - c2.r).abs() + (c1.g - c2.g).abs() + (c1.b - c2.b).abs();
    Ok(Value::int(diff as i64))
}

fn brightness_difference(
    input: &Value,
    args: &FilterArgs,
    _ctx: &mut TemplateContext,
) -> Result<Value> {
    let Some(c1) = parse_as_rgb(&input.to_string_value()) else {
        return Ok(Value::Empty);
    };
    let Some(c2) = parse_as_rgb(&args.at(0).to_string_value()) else {
        return Ok(Value::Empty);
    };
    let b1 = (c1.r * 299 + c1.g * 587 + c1.b * 114) / 1000;
    let b2 = (c2.r * 299 + c2.g * 587 + c2.b * 114) / 1000;
    Ok(Value::int((b1 - b2) as i64))
}

fn color_contrast(input: &Value, args: &FilterArgs, _ctx: &mut TemplateContext) -> Result<Value> {
    let Some(c1) = parse_as_rgb(&input.to_string_value()) else {
        return Ok(Value::Empty);
    };
    let Some(c2) = parse_as_rgb(&args.at(0).to_string_value()) else {
        return Ok(Value::Empty);
    };
    let lum1 = relative_luminance(c2);
    let lum2 = relative_luminance(c1);
    let contrast = round_digits_ties_even((lum1 + 0.05) / (lum2 + 0.05), 1);
    let dec = Decimal::try_from(contrast).unwrap_or(Decimal::ZERO).normalize();
    Ok(Value::Number(Number(dec)))
}

fn relative_luminance(c: RgbColor) -> f64 {
    let lin = |ch: i32| {
        let s = ch as f64 / 255.0;
        if s <= 0.03928 {
            s / 12.92
        } else {
            ((s + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * lin(c.r) + 0.7152 * lin(c.g) + 0.0722 * lin(c.b)
}
