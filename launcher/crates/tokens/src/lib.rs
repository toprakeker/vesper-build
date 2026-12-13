//! Vesper design tokens: one JSON file (`design/tokens.json`) feeds the launcher
//! (generated Slint global) and the in-game client (generated Kotlin object).
//!
//! Springs are stored the way Compose wants them (stiffness + damping ratio, mass 1).
//! Slint has no spring easing, so for the launcher each spring is turned into a
//! duration (time to settle within 0.5 %) plus a cubic-bezier fitted to the spring curve.

mod spring;

pub use spring::Spring;

use serde_json::{Map, Value};
use std::fmt::Write as _;

#[derive(Debug, Clone, PartialEq)]
pub struct Rgba {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

impl Rgba {
    pub fn parse(s: &str) -> Result<Self, TokenError> {
        let hex = s
            .strip_prefix('#')
            .ok_or_else(|| TokenError(format!("colour {s:?} must start with #")))?;
        let byte = |i: usize| {
            u8::from_str_radix(&hex[i..i + 2], 16)
                .map_err(|_| TokenError(format!("bad colour {s:?}")))
        };
        match hex.len() {
            6 => Ok(Rgba { r: byte(0)?, g: byte(2)?, b: byte(4)?, a: 255 }),
            8 => Ok(Rgba { r: byte(0)?, g: byte(2)?, b: byte(4)?, a: byte(6)? }),
            _ => Err(TokenError(format!("colour {s:?} must be #RRGGBB or #RRGGBBAA"))),
        }
    }

    fn slint(&self) -> String {
        if self.a == 255 {
            format!("#{:02x}{:02x}{:02x}", self.r, self.g, self.b)
        } else {
            format!("#{:02x}{:02x}{:02x}{:02x}", self.r, self.g, self.b, self.a)
        }
    }

    /// ARGB, the layout `androidx.compose.ui.graphics.Color(Long)` expects.
    fn kotlin(&self) -> String {
        format!("0x{:02X}{:02X}{:02X}{:02X}L", self.a, self.r, self.g, self.b)
    }
}

#[derive(Debug)]
pub struct TokenError(pub String);

impl std::fmt::Display for TokenError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "design tokens: {}", self.0)
    }
}

impl std::error::Error for TokenError {}

#[derive(Debug, Clone)]
pub struct Tokens {
    pub name: String,
    pub version: u32,
    pub colors: Vec<(String, Rgba)>,
    pub radius: Vec<(String, f64)>,
    pub space: Vec<(String, f64)>,
    pub font_family: Vec<(String, String)>,
    pub font_weight: Vec<(String, u32)>,
    pub font_size: Vec<(String, f64)>,
    pub font_tracking: Vec<(String, f64)>,
    pub durations: Vec<(String, u32)>,
    pub easings: Vec<(String, [f64; 4])>,
    pub springs: Vec<(String, Spring)>,
    /// Optional `shadow` group: drop shadows (blur, y offset, colour).
    pub shadows: Vec<(String, Shadow)>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Shadow {
    pub blur: f64,
    pub y: f64,
    pub color: Rgba,
}

fn obj<'a>(v: &'a Value, path: &str) -> Result<&'a Map<String, Value>, TokenError> {
    let mut cur = v;
    for key in path.split('.') {
        cur = cur
            .get(key)
            .ok_or_else(|| TokenError(format!("missing group `{path}`")))?;
    }
    cur.as_object()
        .ok_or_else(|| TokenError(format!("`{path}` must be an object")))
}

fn num(v: &Value, what: &str) -> Result<f64, TokenError> {
    v.as_f64()
        .ok_or_else(|| TokenError(format!("`{what}` must be a number")))
}

fn numbers(v: &Value, path: &str) -> Result<Vec<(String, f64)>, TokenError> {
    obj(v, path)?
        .iter()
        .map(|(k, x)| Ok((k.clone(), num(x, &format!("{path}.{k}"))?)))
        .collect()
}

fn check_name(name: &str) -> Result<(), TokenError> {
    let ok = name.chars().next().is_some_and(|c| c.is_ascii_lowercase())
        && name.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-');
    if ok {
        Ok(())
    } else {
        Err(TokenError(format!(
            "token name {name:?} must be kebab-case and start with a letter"
        )))
    }
}

impl Tokens {
    pub fn from_json(text: &str) -> Result<Self, TokenError> {
        let v: Value =
            serde_json::from_str(text).map_err(|e| TokenError(format!("invalid JSON: {e}")))?;
        let t = Tokens {
            name: v["name"].as_str().unwrap_or("vesper").to_owned(),
            version: v["version"].as_u64().unwrap_or(1) as u32,
            colors: obj(&v, "color")?
                .iter()
                .map(|(k, x)| {
                    let s = x
                        .as_str()
                        .ok_or_else(|| TokenError(format!("color.{k} must be a string")))?;
                    Ok((k.clone(), Rgba::parse(s)?))
                })
                .collect::<Result<_, TokenError>>()?,
            radius: numbers(&v, "radius")?,
            space: numbers(&v, "space")?,
            font_family: obj(&v, "font.family")?
                .iter()
                .map(|(k, x)| {
                    x.as_str()
                        .map(|s| (k.clone(), s.to_owned()))
                        .ok_or_else(|| TokenError(format!("font.family.{k} must be a string")))
                })
                .collect::<Result<_, _>>()?,
            font_weight: numbers(&v, "font.weight")?
                .into_iter()
                .map(|(k, w)| (k, w as u32))
                .collect(),
            font_size: numbers(&v, "font.size")?,
            font_tracking: numbers(&v, "font.tracking")?,
            durations: numbers(&v, "motion.duration")?
                .into_iter()
                .map(|(k, d)| (k, d as u32))
                .collect(),
            easings: obj(&v, "motion.easing")?
                .iter()
                .map(|(k, x)| {
                    let a = x
                        .as_array()
                        .filter(|a| a.len() == 4)
                        .ok_or_else(|| TokenError(format!("motion.easing.{k} needs 4 numbers")))?;
                    let mut out = [0.0; 4];
                    for (i, n) in a.iter().enumerate() {
                        out[i] = num(n, &format!("motion.easing.{k}"))?;
                    }
                    Ok((k.clone(), out))
                })
                .collect::<Result<_, TokenError>>()?,
            springs: obj(&v, "motion.spring")?
                .iter()
                .map(|(k, x)| {
                    let s = Spring {
                        stiffness: num(&x["stiffness"], &format!("motion.spring.{k}.stiffness"))?,
                        damping_ratio: num(
                            &x["damping-ratio"],
                            &format!("motion.spring.{k}.damping-ratio"),
                        )?,
                    };
                    if s.stiffness <= 0.0 || s.damping_ratio <= 0.0 {
                        return Err(TokenError(format!("motion.spring.{k} must be positive")));
                    }
                    Ok((k.clone(), s))
                })
                .collect::<Result<_, TokenError>>()?,
            shadows: match v.get("shadow") {
                None => Vec::new(),
                Some(_) => obj(&v, "shadow")?
                    .iter()
                    .map(|(k, x)| {
                        let color = x["color"]
                            .as_str()
                            .ok_or_else(|| TokenError(format!("shadow.{k}.color must be a string")))?;
                        Ok((
                            k.clone(),
                            Shadow {
                                blur: num(&x["blur"], &format!("shadow.{k}.blur"))?,
                                y: num(&x["y"], &format!("shadow.{k}.y"))?,
                                color: Rgba::parse(color)?,
                            },
                        ))
                    })
                    .collect::<Result<_, TokenError>>()?,
            },
        };
        t.validate()?;
        Ok(t)
    }

    fn validate(&self) -> Result<(), TokenError> {
        let names = self
            .colors
            .iter()
            .map(|(k, _)| k)
            .chain(self.radius.iter().map(|(k, _)| k))
            .chain(self.space.iter().map(|(k, _)| k))
            .chain(self.font_family.iter().map(|(k, _)| k))
            .chain(self.font_weight.iter().map(|(k, _)| k))
            .chain(self.font_size.iter().map(|(k, _)| k))
            .chain(self.font_tracking.iter().map(|(k, _)| k))
            .chain(self.durations.iter().map(|(k, _)| k))
            .chain(self.easings.iter().map(|(k, _)| k))
            .chain(self.springs.iter().map(|(k, _)| k))
            .chain(self.shadows.iter().map(|(k, _)| k));
        for n in names {
            check_name(n)?;
        }
        for (k, e) in &self.easings {
            if !(0.0..=1.0).contains(&e[0]) || !(0.0..=1.0).contains(&e[2]) {
                return Err(TokenError(format!("motion.easing.{k}: x1/x2 must be in 0..1")));
            }
        }
        Ok(())
    }

    /// Source of the `Tokens` Slint global.
    pub fn to_slint(&self) -> String {
        let mut s = String::new();
        let _ = writeln!(s, "// Generated from design/tokens.json by vesper-tokens. Do not edit.");
        let _ = writeln!(s, "// Theme: {} (v{})", self.name, self.version);
        s.push_str("export global Tokens {\n");
        for (k, c) in &self.colors {
            let _ = writeln!(s, "    out property <color> color-{k}: {};", c.slint());
        }
        for (k, v) in &self.radius {
            let _ = writeln!(s, "    out property <length> radius-{k}: {}px;", fmt_num(*v));
        }
        for (k, v) in &self.space {
            let _ = writeln!(s, "    out property <length> space-{k}: {}px;", fmt_num(*v));
        }
        for (k, v) in &self.font_family {
            let _ = writeln!(s, "    out property <string> font-family-{k}: \"{}\";", v.replace('"', ""));
        }
        for (k, v) in &self.font_weight {
            let _ = writeln!(s, "    out property <int> font-weight-{k}: {v};");
        }
        for (k, v) in &self.font_size {
            let _ = writeln!(s, "    out property <length> font-size-{k}: {}px;", fmt_num(*v));
        }
        for (k, v) in &self.font_tracking {
            let _ = writeln!(s, "    // letter-spacing = font size * tracking");
            let _ = writeln!(s, "    out property <float> font-tracking-{k}: {};", fmt_num(*v));
        }
        for (k, v) in &self.durations {
            let _ = writeln!(s, "    out property <duration> duration-{k}: {v}ms;");
        }
        for (k, e) in &self.easings {
            let _ = writeln!(s, "    out property <easing> easing-{k}: {};", bezier(e));
        }
        for (k, sp) in &self.springs {
            let fit = sp.fit_bezier();
            let _ = writeln!(
                s,
                "    // spring {k}: stiffness {}, damping ratio {}, overshoot {:.1}%",
                fmt_num(sp.stiffness),
                fmt_num(sp.damping_ratio),
                sp.overshoot() * 100.0
            );
            let _ = writeln!(s, "    out property <duration> spring-{k}-duration: {}ms;", sp.settle_ms());
            let _ = writeln!(s, "    out property <easing> spring-{k}-easing: {};", bezier(&fit));
        }
        for (k, sh) in &self.shadows {
            let _ = writeln!(s, "    out property <length> shadow-{k}-blur: {}px;", fmt_num(sh.blur));
            let _ = writeln!(s, "    out property <length> shadow-{k}-y: {}px;", fmt_num(sh.y));
            let _ = writeln!(s, "    out property <color> shadow-{k}-color: {};", sh.color.slint());
        }
        s.push_str("}\n");
        s
    }

    /// Kotlin object for the in-game Compose UI. Plain constants, no Compose import,
    /// so the file compiles in any Kotlin module.
    pub fn to_kotlin(&self, package: &str) -> String {
        let mut s = String::new();
        let _ = writeln!(s, "// Generated from design/tokens.json by vesper-tokens. Do not edit.");
        let _ = writeln!(s, "package {package}\n");
        let _ = writeln!(s, "/**");
        let _ = writeln!(s, " * Vesper design tokens, theme \"{}\" v{}.", self.name, self.version);
        let _ = writeln!(s, " * Colours: ARGB longs for `Color(Long)`. Radius/space: dp. Font size: sp.");
        let _ = writeln!(s, " * Tracking: em. Durations: ms. Easing: cubic-bezier control points.");
        let _ = writeln!(s, " * Springs: `spring(dampingRatio, stiffness)` with mass 1.");
        let _ = writeln!(s, " */");
        s.push_str("@Suppress(\"unused\")\nobject VesperTokens {\n");
        let _ = writeln!(s, "    const val THEME: String = \"{}\"", self.name);
        let _ = writeln!(s, "    const val VERSION: Int = {}\n", self.version);

        s.push_str("    object Colors {\n");
        for (k, c) in &self.colors {
            let _ = writeln!(s, "        const val {}: Long = {}", camel(k), c.kotlin());
        }
        s.push_str("    }\n\n    object Radius {\n");
        for (k, v) in &self.radius {
            let _ = writeln!(s, "        const val {}: Float = {}", camel(k), kf(*v));
        }
        s.push_str("    }\n\n    object Space {\n");
        for (k, v) in &self.space {
            let _ = writeln!(s, "        const val {}: Float = {}", camel(k), kf(*v));
        }
        s.push_str("    }\n\n    object Font {\n        object Family {\n");
        for (k, v) in &self.font_family {
            let _ = writeln!(s, "            const val {}: String = \"{}\"", camel(k), v.replace('"', ""));
        }
        s.push_str("        }\n\n        object Weight {\n");
        for (k, v) in &self.font_weight {
            let _ = writeln!(s, "            const val {}: Int = {v}", camel(k));
        }
        s.push_str("        }\n\n        object Size {\n");
        for (k, v) in &self.font_size {
            let _ = writeln!(s, "            const val {}: Float = {}", camel(k), kf(*v));
        }
        s.push_str("        }\n\n        object Tracking {\n");
        for (k, v) in &self.font_tracking {
            let _ = writeln!(s, "            const val {}: Float = {}", camel(k), kf(*v));
        }
        s.push_str("        }\n    }\n\n    object Motion {\n        object Duration {\n");
        for (k, v) in &self.durations {
            let _ = writeln!(s, "            const val {}: Int = {v}", camel(k));
        }
        s.push_str("        }\n\n        object Easing {\n");
        for (k, e) in &self.easings {
            let _ = writeln!(
                s,
                "            val {}: FloatArray = floatArrayOf({}, {}, {}, {})",
                camel(k),
                kf(e[0]),
                kf(e[1]),
                kf(e[2]),
                kf(e[3])
            );
        }
        s.push_str("        }\n\n        object Spring {\n");
        for (i, (k, sp)) in self.springs.iter().enumerate() {
            if i > 0 {
                s.push('\n');
            }
            let _ = writeln!(s, "            object {} {{", pascal(k));
            let _ = writeln!(s, "                const val stiffness: Float = {}", kf(sp.stiffness));
            let _ = writeln!(s, "                const val dampingRatio: Float = {}", kf(sp.damping_ratio));
            let _ = writeln!(s, "                const val settleMillis: Int = {}", sp.settle_ms());
            s.push_str("            }\n");
        }
        s.push_str("        }\n    }\n");
        if !self.shadows.is_empty() {
            s.push_str("\n    object Shadow {\n");
            for (i, (k, sh)) in self.shadows.iter().enumerate() {
                if i > 0 {
                    s.push('\n');
                }
                let _ = writeln!(s, "        object {} {{", pascal(k));
                let _ = writeln!(s, "            const val blur: Float = {}", kf(sh.blur));
                let _ = writeln!(s, "            const val offsetY: Float = {}", kf(sh.y));
                let _ = writeln!(s, "            const val color: Long = {}", sh.color.kotlin());
                s.push_str("        }\n");
            }
            s.push_str("    }\n");
        }
        s.push_str("}\n");
        s
    }
}

fn fmt_num(v: f64) -> String {
    if v.fract() == 0.0 && v.abs() < 1e12 {
        format!("{}", v as i64)
    } else {
        let s = format!("{v:.4}");
        s.trim_end_matches('0').trim_end_matches('.').to_owned()
    }
}

fn kf(v: f64) -> String {
    format!("{}f", fmt_num(v))
}

fn bezier(e: &[f64; 4]) -> String {
    format!(
        "cubic-bezier({}, {}, {}, {})",
        fmt_num(e[0]),
        fmt_num(e[1]),
        fmt_num(e[2]),
        fmt_num(e[3])
    )
}

fn camel(kebab: &str) -> String {
    let mut out = String::new();
    let mut up = false;
    for c in kebab.chars() {
        if c == '-' {
            up = true;
        } else if up {
            out.extend(c.to_uppercase());
            up = false;
        } else {
            out.push(c);
        }
    }
    out
}

fn pascal(kebab: &str) -> String {
    let c = camel(kebab);
    let mut chars = c.chars();
    match chars.next() {
        Some(f) => f.to_uppercase().chain(chars).collect(),
        None => c,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const REPO_TOKENS: &str = include_str!("../../../../design/tokens.json");

    #[test]
    fn repo_tokens_parse() {
        let t = Tokens::from_json(REPO_TOKENS).unwrap();
        assert!(t.colors.iter().any(|(k, _)| k == "accent"));
        assert!(t.colors.iter().any(|(k, _)| k == "bg"));
        assert_eq!(t.springs.len(), 5);
        assert!(t.shadows.iter().any(|(k, _)| k == "panel"));
    }

    #[test]
    fn colours() {
        assert_eq!(Rgba::parse("#0B0A14").unwrap().slint(), "#0b0a14");
        let c = Rgba::parse("#F2A54159").unwrap();
        assert_eq!(c.slint(), "#f2a54159");
        assert_eq!(c.kotlin(), "0x59F2A541L");
        assert!(Rgba::parse("0B0A14").is_err());
        assert!(Rgba::parse("#0B0A1").is_err());
    }

    #[test]
    fn slint_output_shape() {
        let t = Tokens::from_json(REPO_TOKENS).unwrap();
        let s = t.to_slint();
        assert!(s.contains("export global Tokens {"));
        assert!(s.contains("out property <color> color-bg: #10141b;"));
        assert!(s.contains("out property <color> color-accent: #1f4dff;"));
        assert!(s.contains("out property <length> radius-md: 10px;"));
        assert!(s.contains("out property <length> shadow-panel-blur: 64px;"));
        assert!(s.contains("out property <easing> easing-standard: cubic-bezier(0.2, 0, 0, 1);"));
        assert!(s.contains("out property <duration> spring-press-duration:"));
    }

    #[test]
    fn kotlin_output_shape() {
        let t = Tokens::from_json(REPO_TOKENS).unwrap();
        let k = t.to_kotlin(KOTLIN_PACKAGE);
        assert!(k.contains("object VesperTokens {"));
        assert!(k.contains("const val accentHover: Long = 0xFF3D65FFL"));
        assert!(k.contains("const val glassRim: Long = 0x1FFFFFFFL"));
        assert!(k.contains("object ButtonHover {"));
        assert!(k.contains("object Press {"));
        assert!(k.contains("const val bodySm: Float = 13f"));
    }

    /// The committed Kotlin file must match the JSON. `cargo build -p vesper` rewrites it.
    #[test]
    fn committed_kotlin_is_up_to_date() {
        let t = Tokens::from_json(REPO_TOKENS).unwrap();
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../../design/generated/VesperTokens.kt");
        let committed = std::fs::read_to_string(&path).unwrap_or_default();
        assert_eq!(
            t.to_kotlin(KOTLIN_PACKAGE).replace("\r\n", "\n"),
            committed.replace("\r\n", "\n"),
            "design/generated/VesperTokens.kt is stale: run `cargo build -p vesper`"
        );
    }

    #[test]
    fn rejects_bad_names_and_springs() {
        let bad = REPO_TOKENS.replace("\"bg\":", "\"Bg\":");
        assert!(Tokens::from_json(&bad).is_err());
        let bad = REPO_TOKENS.replace("\"stiffness\": 1500", "\"stiffness\": -1");
        assert!(Tokens::from_json(&bad).is_err());
    }

    #[test]
    fn name_conversion() {
        assert_eq!(camel("accent-hover"), "accentHover");
        assert_eq!(pascal("press"), "Press");
        assert_eq!(fmt_num(0.32), "0.32");
        assert_eq!(fmt_num(12.0), "12");
    }
}

/// Kotlin package of the generated file used by the in-game client.
pub const KOTLIN_PACKAGE: &str = "dev.toprak.vesper.design";
