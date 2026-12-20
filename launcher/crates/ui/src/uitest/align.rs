//! Pixel alignment pass (2026-12-20): measures where text and icons are actually drawn (ink found in
//! the rendered frame, not the layout boxes) and compares them with their control or row:
//!
//! - `align-center`: the content of a single-row control/row (text, icons, status dots) is not
//!   vertically centred in it;
//! - `align-row`: items on one line (icon next to text, text next to a button) have different
//!   optical centres;
//! - `align-icon`: an icon-only button whose icon is off-centre (x or y);
//! - `height-mismatch`: buttons side by side on one line with different heights.
//!
//! Text centre = middle of cap-top..baseline (the dense band of glyph rows ends at the baseline, so
//! descenders do not pull it down). Tolerance in physical pixels: 1.5 at 100 %, 2.5 at 150/200 %
//! (1 px / 2 px plus half a pixel of measuring slack). Findings are `warn`: a report for review.

use super::probe::{self, Finding, Frame, Kind, Rect, Tree};

/// An ink box in logical px: vertical optical extent and horizontal extent.
#[derive(Clone, Copy)]
struct Ink {
    top: f32,
    bottom: f32,
    left: f32,
    right: f32,
}

impl Ink {
    fn cy(&self) -> f32 {
        (self.top + self.bottom) / 2.0
    }
    fn cx(&self) -> f32 {
        (self.left + self.right) / 2.0
    }
}

fn ink(frame: &Frame, r: &Rect, fg: [f32; 4], text: bool) -> Option<Ink> {
    let s = frame.scale;
    let (x0, y0) = ((r.x * s).floor().max(0.0) as usize, (r.y * s).floor().max(0.0) as usize);
    let (x1, y1) = (((r.right() * s).ceil() as usize).min(frame.w), ((r.bottom() * s).ceil() as usize).min(frame.h));
    if x1 <= x0 + 1 || y1 <= y0 + 1 {
        return None;
    }
    let bg = frame.median(r)?;
    let d = [fg[0] - bg[0], fg[1] - bg[1], fg[2] - bg[2]];
    let dd = d[0] * d[0] + d[1] * d[1] + d[2] * d[2];
    if dd < 0.03 {
        return None;
    }
    let mut rows = vec![0u32; y1 - y0];
    let (mut l, mut rr) = (usize::MAX, 0usize);
    for y in y0..y1 {
        for x in x0..x1 {
            let p = frame.px[y * frame.w + x];
            let v = [p.r as f32 / 255.0 - bg[0], p.g as f32 / 255.0 - bg[1], p.b as f32 / 255.0 - bg[2]];
            let t = (v[0] * d[0] + v[1] * d[1] + v[2] * d[2]) / dd;
            if t > 0.5 {
                rows[y - y0] += 1;
                l = l.min(x);
                rr = rr.max(x);
            }
        }
    }
    let max = *rows.iter().max()?;
    if max == 0 {
        return None;
    }
    let (top, bottom) = if text {
        let cap = rows.iter().position(|&c| c as f32 >= (max as f32 * 0.12).max(1.0))?;
        let base = rows.iter().rposition(|&c| c as f32 >= max as f32 * 0.4)?;
        (cap, base + 1)
    } else {
        (rows.iter().position(|&c| c > 0)?, rows.iter().rposition(|&c| c > 0)? + 1)
    };
    Some(Ink { top: (y0 + top) as f32 / s, bottom: (y0 + bottom) as f32 / s, left: l as f32 / s, right: (rr + 1) as f32 / s })
}

const COMPONENTS: &[&str] = &[
    "Button", "Chip", "Badge", "Tab", "Pill", "SideItem", "NavLink", "Segmented", "Select", "TextField", "Toggle", "Checkbox", "TaskCard", "LauncherItem",
    "SourceRow", "ReviewRow", "ResultRow", "ContentRow", "WorldRow", "AccountListRow", "InfoRow", "FieldRow", "StepPill", "toast", "Link",
];

fn short_ty(ty: &str) -> String {
    ty.split('<').rev().find(|p| COMPONENTS.iter().any(|c| p.contains(c))).unwrap_or(ty.split('<').next().unwrap_or("")).to_string()
}

/// A control, or the root element of one of our components ("Rectangle#Badge::root").
fn is_container(n: &probe::Node) -> bool {
    let own = n.ty.split('<').next().unwrap_or("");
    n.is_control() || (own.ends_with("::root") && COMPONENTS.iter().any(|c| own.contains(c)))
}

fn is_row(n: &probe::Node) -> bool {
    n.ty.starts_with("HorizontalLayout") && n.rect.h <= 80.0
}

struct Item {
    node: usize,
    ink: Ink,
    icon: bool,
    /// A child control (its box, not ink) on the container's line.
    control: bool,
    what: String,
}

pub fn check(t: &Tree, frame: &Frame, step: &str) -> Vec<Finding> {
    let mut out = Vec::new();
    let sc = probe::scrim(t);
    let s = frame.scale;
    let tolp = if s > 1.2 { 2.5 } else { 1.5 };
    let usable = |i: usize| {
        let n = &t.nodes[i];
        !probe::covered(t, sc, i) && n.opacity > 0.6 && n.vis.area() > 1.0 && n.vis.area() >= n.rect.area() * 0.97
    };
    // Innermost container (control / component root) and innermost row of each node.
    let container_of = |mut i: usize, h: f32| -> Option<usize> {
        while let Some(p) = t.nodes[i].parent {
            let n = &t.nodes[p];
            if is_container(n) && n.rect.h <= 72.0 && n.rect.h >= h + 3.0 {
                return Some(p);
            }
            i = p;
        }
        None
    };
    let mut groups: std::collections::BTreeMap<usize, Vec<Item>> = Default::default();
    let mut all: Vec<Item> = Vec::new();
    for (i, n) in t.nodes.iter().enumerate() {
        if !usable(i) {
            continue;
        }
        let (ink, icon, control, what) = match &n.kind {
            Kind::Text(ti) if ti.text.chars().any(|c| c.is_alphanumeric()) && (!ti.wrap || ti.need_h < ti.size * 1.8) => {
                let r = probe::ink_rect(n, ti).intersect(&n.vis);
                let Some(k) = ink(frame, &Rect::new(r.x - 1.0, r.y - 1.0, r.w + 2.0, r.h + 2.0), ti.color, true) else { continue };
                (k, false, false, format!("\"{}\"", ti.text.chars().take(32).collect::<String>()))
            }
            Kind::Icon { color } if n.rect.w <= 48.0 && n.rect.h <= 48.0 => {
                let Some(k) = ink(frame, &n.vis, *color, false) else { continue };
                (k, true, false, "icon".to_string())
            }
            _ if n.is_control() && n.rect.h <= 72.0 => {
                let r = n.rect;
                (Ink { top: r.y, bottom: r.bottom(), left: r.x, right: r.right() }, false, true, format!("{} \"{}\"", n.role_name(), n.label.chars().take(24).collect::<String>()))
            }
            _ => continue,
        };
        all.push(Item { node: i, ink, icon, control, what: what.clone() });
        if !control && let Some(c) = container_of(i, ink.bottom - ink.top) {
            groups.entry(c).or_default().push(Item { node: i, ink, icon, control, what });
        }
    }
    // Rows: every HorizontalLayout; its items are the texts/icons under it that are not inside a
    // control under it, plus those controls as whole boxes.
    let nearest_control = |mut i: usize| -> Option<usize> {
        while let Some(p) = t.nodes[i].parent {
            if t.nodes[p].is_control() {
                return Some(p);
            }
            i = p;
        }
        None
    };
    let mut rows: std::collections::BTreeMap<usize, Vec<Item>> = Default::default();
    for (r, rn) in t.nodes.iter().enumerate() {
        if !is_row(rn) {
            continue;
        }
        for it in &all {
            if !probe::is_ancestor(t, r, it.node) {
                continue;
            }
            let inner = if it.control { t.nodes[it.node].parent.and_then(nearest_control) } else { nearest_control(it.node) };
            if inner.is_some_and(|c| probe::is_ancestor(t, r, c)) {
                continue;
            }
            rows.entry(r).or_default().push(Item { node: it.node, ink: it.ink, icon: it.icon, control: it.control, what: it.what.clone() });
        }
    }
    let mut seen = std::collections::HashSet::new();
    let mut add = |check: &'static str, what: String, r: &Rect| {
        if seen.insert(format!("{check}{what}")) {
            out.push(Finding { severity: "warn", check, step: step.to_string(), what, rect: r.fmt() });
        }
    };
    let name = |c: usize| {
        let cn = &t.nodes[c];
        format!("{} \"{}\"", short_ty(&cn.ty), cn.label.chars().take(28).collect::<String>())
    };
    for (c, items) in &groups {
        let cn = &t.nodes[*c];
        if !usable(*c) || cn.role == i_slint_core::items::AccessibleRole::TextInput {
            continue;
        }
        let owner = name(*c);
        // One line of content (no stacked title + subtitle): centred in the container.
        let top = items.iter().map(|i| i.ink.top).fold(f32::MAX, f32::min);
        let bottom = items.iter().map(|i| i.ink.bottom).fold(f32::MIN, f32::max);
        let single_line = items.iter().all(|a| items.iter().all(|b| a.ink.top < b.ink.bottom && b.ink.top < a.ink.bottom));
        let dy = ((top + bottom) / 2.0 - cn.rect.center().1) * s;
        if single_line && dy.abs() > tolp {
            let names: Vec<&str> = items.iter().map(|i| i.what.as_str()).collect();
            add("align-center", format!("{} in {owner} ({:.0}px tall): {dy:+.1}px off the vertical centre", names.join(" + "), cn.rect.h), &cn.rect);
        }
        // Icon-only button: centred both ways.
        if cn.is_control() && cn.rect.w <= 64.0 && items.len() == 1 && items[0].icon {
            let dx = (items[0].ink.cx() - cn.rect.center().0) * s;
            let dyi = (items[0].ink.cy() - cn.rect.center().1) * s;
            if dx.abs() > tolp || dyi.abs() > tolp {
                add("align-icon", format!("icon in {owner} is off-centre by {dx:+.1}px x, {dyi:+.1}px y"), &cn.rect);
            }
        }
    }
    for (r, items) in &rows {
        if !usable(*r) {
            continue;
        }
        let rn = &t.nodes[*r];
        let owner = name(*r);
        // The row's columns: everything under one direct child of the row. A column of stacked
        // lines (title over subtitle) counts as one block when it is centred in the row, else (a
        // top-aligned design: icon next to a heading) by its first line.
        let column_of = |mut i: usize| -> usize {
            while let Some(p) = t.nodes[i].parent {
                if p == *r {
                    return i;
                }
                i = p;
            }
            i
        };
        let mut cols: std::collections::BTreeMap<usize, Vec<&Item>> = Default::default();
        for it in items {
            cols.entry(column_of(it.node)).or_default().push(it);
        }
        struct Col {
            block: Ink,
            first: Ink,
            what: String,
            control: bool,
            primary: bool,
            role: i_slint_core::items::AccessibleRole,
        }
        let cols: Vec<Col> = cols
            .values()
            .map(|v| {
                let block = Ink {
                    top: v.iter().map(|i| i.ink.top).fold(f32::MAX, f32::min),
                    bottom: v.iter().map(|i| i.ink.bottom).fold(f32::MIN, f32::max),
                    left: v.iter().map(|i| i.ink.left).fold(f32::MAX, f32::min),
                    right: v.iter().map(|i| i.ink.right).fold(f32::MIN, f32::max),
                };
                let first = v.iter().min_by(|a, b| a.ink.top.partial_cmp(&b.ink.top).unwrap()).unwrap();
                let what = if v.len() == 1 { first.what.clone() } else { format!("{} (+{} more)", first.what, v.len() - 1) };
                let primary = v.iter().any(|i| t.nodes[i.node].ty.contains("PrimaryButton"));
                Col { block, first: first.ink, what, control: v.len() == 1 && v[0].control, primary, role: t.nodes[first.node].role }
            })
            .collect();
        // Columns on one line share an optical centre: a stacked column passes when either its
        // whole block (centred design) or its first line (top-aligned design: icon next to a
        // heading) lines up.
        for (k, a) in cols.iter().enumerate() {
            for b in cols.iter().skip(k + 1) {
                let (ha, hb) = (a.block.bottom - a.block.top, b.block.bottom - b.block.top);
                let overlap = a.block.bottom.min(b.block.bottom) - a.block.top.max(b.block.top);
                if overlap < 0.3 * ha.min(hb) {
                    continue;
                }
                let best = [(a.block, b.block), (a.first, b.block), (a.block, b.first), (a.first, b.first)]
                    .iter()
                    .map(|(x, y)| (x.cy() - y.cy()) * s)
                    .min_by(|x, y| x.abs().partial_cmp(&y.abs()).unwrap())
                    .unwrap_or(0.0);
                if best.abs() > tolp {
                    add("align-row", format!("{} and {} in {owner}: centres {best:+.1}px apart", a.what, b.what), &rn.rect);
                }
            }
        }
        // Buttons side by side: one height (the Play button's box carries hover room: skipped).
        let btns: Vec<&Col> = cols.iter().filter(|c| c.control && !c.primary && c.role == i_slint_core::items::AccessibleRole::Button).collect();
        for (k, a) in btns.iter().enumerate() {
            for b in btns.iter().skip(k + 1) {
                let (ha, hb) = (a.block.bottom - a.block.top, b.block.bottom - b.block.top);
                if (ha - hb).abs() * s > tolp {
                    add("height-mismatch", format!("{} ({ha:.0}px) and {} ({hb:.0}px) side by side in {owner}", a.what, b.what), &rn.rect);
                }
            }
        }
    }
    let _ = probe::is_ancestor;
    out
}
