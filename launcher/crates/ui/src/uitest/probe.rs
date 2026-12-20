//! Walks the live Slint item tree (geometry, clipping, accessibility, text metrics) and runs the
//! layout checks on one rendered frame: text cut off or overlapping, controls outside the window or
//! overlapping each other, unnamed controls, small targets and WCAG AA text contrast.

use i_slint_core::accessibility::AccessibleStringProperty;
use i_slint_core::item_tree::{ItemRc, ParentItemTraversalMode};
use i_slint_core::items::{AccessibleRole, TextHorizontalAlignment, TextOverflow, TextVerticalAlignment, TextWrap};
use i_slint_core::layout::Orientation;
use slint::ComponentHandle;

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Rect { x, y, w: w.max(0.0), h: h.max(0.0) }
    }
    pub fn right(&self) -> f32 {
        self.x + self.w
    }
    pub fn bottom(&self) -> f32 {
        self.y + self.h
    }
    pub fn area(&self) -> f32 {
        self.w * self.h
    }
    pub fn intersect(&self, o: &Rect) -> Rect {
        let x = self.x.max(o.x);
        let y = self.y.max(o.y);
        Rect::new(x, y, self.right().min(o.right()) - x, self.bottom().min(o.bottom()) - y)
    }
    pub fn contains(&self, o: &Rect, tol: f32) -> bool {
        o.x >= self.x - tol && o.y >= self.y - tol && o.right() <= self.right() + tol && o.bottom() <= self.bottom() + tol
    }
    pub fn center(&self) -> (f32, f32) {
        (self.x + self.w / 2.0, self.y + self.h / 2.0)
    }
    pub fn fmt(&self) -> String {
        format!("{:.0},{:.0} {:.0}x{:.0}", self.x, self.y, self.w, self.h)
    }
}

#[derive(Debug, Clone)]
pub struct TextInfo {
    pub text: String,
    pub size: f32,
    pub weight: i32,
    pub color: [f32; 4],
    pub need_w: f32,
    pub need_h: f32,
    pub wrap: bool,
    pub elide: bool,
    pub halign: i32,
    pub valign: i32,
}

#[derive(Debug, Clone)]
pub enum Kind {
    Text(TextInfo),
    Touch { enabled: bool },
    Input { focused: bool, text: String },
    Flick,
    /// A Path (line icon or filled glyph) and the colour it is drawn in.
    Icon { color: [f32; 4] },
    Other,
}

#[derive(Debug, Clone)]
pub struct Node {
    pub parent: Option<usize>,
    pub rect: Rect,
    /// Part of `rect` not clipped away by ancestors and the window.
    pub vis: Rect,
    pub in_flick: bool,
    /// Clip rect from non-scrolling ancestors only (Clip items, the window).
    pub hard_clip: Rect,
    pub opacity: f32,
    pub role: AccessibleRole,
    pub label: String,
    pub enabled: bool,
    /// A tab/nav item that is already the current one.
    pub selected: bool,
    pub kind: Kind,
    pub ty: String,
    /// Inside a control that reports itself disabled.
    pub disabled_ctx: bool,
    /// Part of an open popup (drop-down list), drawn over everything else.
    pub popup: bool,
}

impl Node {
    pub fn is_control(&self) -> bool {
        matches!(
            self.role,
            AccessibleRole::Button
                | AccessibleRole::Checkbox
                | AccessibleRole::Combobox
                | AccessibleRole::Slider
                | AccessibleRole::Tab
                | AccessibleRole::Switch
                | AccessibleRole::ListItem
                | AccessibleRole::TextInput
                | AccessibleRole::Spinbox
        )
    }
    pub fn role_name(&self) -> &'static str {
        match self.role {
            AccessibleRole::Button => "button",
            AccessibleRole::Checkbox => "checkbox",
            AccessibleRole::Combobox => "combobox",
            AccessibleRole::Slider => "slider",
            AccessibleRole::Tab => "tab",
            AccessibleRole::Switch => "switch",
            AccessibleRole::ListItem => "list-item",
            AccessibleRole::TextInput => "text-input",
            AccessibleRole::Spinbox => "spinbox",
            AccessibleRole::Text => "text",
            _ => "other",
        }
    }
}

pub struct Tree {
    pub nodes: Vec<Node>,
    pub win: Rect,
    /// Index of the item that has keyboard focus.
    pub focus: Option<usize>,
}

fn brush_rgba(b: &i_slint_core::Brush) -> [f32; 4] {
    let c = b.color();
    [c.red() as f32 / 255.0, c.green() as f32 / 255.0, c.blue() as f32 / 255.0, c.alpha() as f32 / 255.0]
}

fn item_rect(item: &ItemRc, popup: bool) -> Rect {
    let g = item.geometry();
    // map_to_* map a point of the parent's coordinate system (they do not add the item's own x/y).
    let p = if popup { item.map_to_native_window(g.origin) } else { item.map_to_window(g.origin) };
    Rect::new(p.x, p.y, g.size.width, g.size.height)
}

fn text_info(item: &ItemRc, wa: &std::rc::Rc<dyn i_slint_core::window::WindowAdapter>, rect: &Rect) -> Option<TextInfo> {
    use i_slint_core::items::{ComplexText, SimpleText};
    let lay = |o: Orientation, cross: f32| item.borrow().as_ref().layout_info(o, cross, wa, item);
    if let Some(t) = item.downcast::<ComplexText>() {
        let p = t.as_pin_ref();
        let wrap = ComplexText::FIELD_OFFSETS.wrap().apply_pin(p).get() != TextWrap::NoWrap;
        return Some(TextInfo {
            text: ComplexText::FIELD_OFFSETS.text().apply_pin(p).get().to_string(),
            size: ComplexText::FIELD_OFFSETS.font_size().apply_pin(p).get().get(),
            weight: ComplexText::FIELD_OFFSETS.font_weight().apply_pin(p).get(),
            color: brush_rgba(&ComplexText::FIELD_OFFSETS.color().apply_pin(p).get()),
            need_w: lay(Orientation::Horizontal, -1.0).preferred,
            need_h: lay(Orientation::Vertical, rect.w).preferred,
            wrap,
            elide: ComplexText::FIELD_OFFSETS.overflow().apply_pin(p).get() == TextOverflow::Elide,
            halign: match ComplexText::FIELD_OFFSETS.horizontal_alignment().apply_pin(p).get() {
                TextHorizontalAlignment::Center => 1,
                TextHorizontalAlignment::Right => 2,
                _ => 0,
            },
            valign: match ComplexText::FIELD_OFFSETS.vertical_alignment().apply_pin(p).get() {
                TextVerticalAlignment::Center => 1,
                TextVerticalAlignment::Bottom => 2,
                _ => 0,
            },
        });
    }
    if let Some(t) = item.downcast::<SimpleText>() {
        let p = t.as_pin_ref();
        return Some(TextInfo {
            text: SimpleText::FIELD_OFFSETS.text().apply_pin(p).get().to_string(),
            size: SimpleText::FIELD_OFFSETS.font_size().apply_pin(p).get().get(),
            weight: SimpleText::FIELD_OFFSETS.font_weight().apply_pin(p).get(),
            color: brush_rgba(&SimpleText::FIELD_OFFSETS.color().apply_pin(p).get()),
            need_w: lay(Orientation::Horizontal, -1.0).preferred,
            need_h: lay(Orientation::Vertical, rect.w).preferred,
            wrap: false,
            elide: false,
            halign: match SimpleText::FIELD_OFFSETS.horizontal_alignment().apply_pin(p).get() {
                TextHorizontalAlignment::Center => 1,
                TextHorizontalAlignment::Right => 2,
                _ => 0,
            },
            valign: match SimpleText::FIELD_OFFSETS.vertical_alignment().apply_pin(p).get() {
                TextVerticalAlignment::Center => 1,
                TextVerticalAlignment::Bottom => 2,
                _ => 0,
            },
        });
    }
    None
}

struct Walk<'a> {
    nodes: Vec<Node>,
    in_popup: bool,
    wa: &'a std::rc::Rc<dyn i_slint_core::window::WindowAdapter>,
    focus_item: Option<ItemRc>,
    focus: Option<usize>,
}

impl Walk<'_> {
    #[allow(clippy::too_many_arguments)]
    fn visit(&mut self, item: &ItemRc, parent: Option<usize>, clip: Rect, hard: Rect, in_flick: bool, opacity: f32, disabled: bool, popup: bool) {
        if !item.is_visible() {
            return;
        }
        let rect = item_rect(item, popup);
        let mut opacity = opacity;
        if let Some(o) = item.downcast::<i_slint_core::items::Opacity>() {
            opacity *= i_slint_core::items::Opacity::FIELD_OFFSETS.opacity().apply_pin(o.as_pin_ref()).get();
        }
        let role = item.accessible_role();
        let label = item.accessible_string_property(AccessibleStringProperty::Label).map(|s| s.to_string()).unwrap_or_default();
        let enabled = item.accessible_string_property(AccessibleStringProperty::Enabled).is_none_or(|s| s != "false");
        let selected = item.accessible_string_property(AccessibleStringProperty::ItemSelected).is_some_and(|s| s == "true");
        let disabled = disabled || (role != AccessibleRole::None && !enabled);
        let kind = if let Some(t) = text_info(item, self.wa, &rect) {
            Kind::Text(t)
        } else if let Some(t) = item.downcast::<i_slint_core::items::TouchArea>() {
            Kind::Touch { enabled: i_slint_core::items::TouchArea::FIELD_OFFSETS.enabled().apply_pin(t.as_pin_ref()).get() }
        } else if let Some(t) = item.downcast::<i_slint_core::items::TextInput>() {
            let p = t.as_pin_ref();
            Kind::Input {
                focused: i_slint_core::items::TextInput::FIELD_OFFSETS.has_focus().apply_pin(p).get(),
                text: i_slint_core::items::TextInput::FIELD_OFFSETS.text().apply_pin(p).get().to_string(),
            }
        } else if item.downcast::<i_slint_core::items::Flickable>().is_some() {
            Kind::Flick
        } else if let Some(pth) = item.downcast::<i_slint_core::items::Path>() {
            let p = pth.as_pin_ref();
            let stroke = brush_rgba(&i_slint_core::items::Path::FIELD_OFFSETS.stroke().apply_pin(p).get());
            let fill = brush_rgba(&i_slint_core::items::Path::FIELD_OFFSETS.fill().apply_pin(p).get());
            Kind::Icon { color: if stroke[3] > 0.05 { stroke } else { fill } }
        } else {
            Kind::Other
        };
        let ty = item
            .element_type_names_and_ids(0)
            .map(|v| v.iter().map(|(t, id)| if id.is_empty() { t.to_string() } else { format!("{t}#{id}") }).collect::<Vec<_>>().join("<"))
            .unwrap_or_default();
        let vis = rect.intersect(&clip);
        let idx = self.nodes.len();
        // The toast slides over the page for a few seconds: treat it like a popup.
        let was_popup = self.in_popup;
        if ty.contains("::toast") {
            self.in_popup = true;
        }
        if self.focus_item.as_ref() == Some(item) {
            self.focus = Some(idx);
        }
        self.nodes.push(Node { parent, rect, vis, in_flick, hard_clip: hard, opacity, role, label, enabled, selected, kind: kind.clone(), ty, disabled_ctx: disabled, popup: self.in_popup });
        let mut child_clip = clip;
        let mut child_hard = hard;
        let mut child_flick = in_flick;
        if let Some(c) = item.downcast::<i_slint_core::items::Clip>()
            && i_slint_core::items::Clip::FIELD_OFFSETS.clip().apply_pin(c.as_pin_ref()).get()
        {
            child_clip = child_clip.intersect(&rect);
            child_hard = child_hard.intersect(&rect);
        }
        if matches!(kind, Kind::Flick) {
            child_clip = child_clip.intersect(&rect);
            child_flick = true;
        }
        let mut c = item.first_child();
        while let Some(ch) = c {
            self.visit(&ch, Some(idx), child_clip, child_hard, child_flick, opacity, disabled, popup);
            c = ch.next_sibling();
        }
        self.in_popup = was_popup;
    }
}

pub fn walk(app: &crate::AppWindow) -> Tree {
    let inner = i_slint_core::window::WindowInner::from_pub(app.window());
    let wa = inner.window_adapter();
    let size = app.window().size();
    let scale = app.window().scale_factor();
    let win = Rect::new(0.0, 0.0, size.width as f32 / scale, size.height as f32 / scale);
    let focus_item = inner.focus_item.borrow().upgrade();
    let mut w = Walk { nodes: Vec::new(), in_popup: false, wa: &wa, focus_item, focus: None };
    let root = ItemRc::new_root(inner.component());
    w.visit(&root, None, win, win, false, 1.0, false, false);
    let popups: Vec<_> = inner.active_popups().iter().map(|p| p.component.clone()).collect();
    w.in_popup = true;
    for comp in popups {
        let r = ItemRc::new_root(comp);
        w.visit(&r, None, win, win, false, 1.0, false, true);
    }
    Tree { nodes: w.nodes, win, focus: w.focus }
}

/// Label of the nearest labelled ancestor (or the item itself).
pub fn owner_label(t: &Tree, mut i: usize) -> String {
    loop {
        let n = &t.nodes[i];
        if !n.label.is_empty() && n.role != AccessibleRole::Text {
            return format!("{} \"{}\"", n.role_name(), n.label);
        }
        match n.parent {
            Some(p) => i = p,
            None => return format!("unlabelled item at {}", t.nodes[i].rect.fmt()),
        }
    }
}

pub fn is_ancestor(t: &Tree, anc: usize, mut i: usize) -> bool {
    while let Some(p) = t.nodes[i].parent {
        if p == anc {
            return true;
        }
        i = p;
    }
    false
}

/// Index of the topmost (last painted) full-window scrim: an enabled TouchArea covering the window.
/// Everything painted before it, except its own subtree, is covered by a modal.
pub fn scrim(t: &Tree) -> Option<usize> {
    t.nodes
        .iter()
        .enumerate()
        .rev()
        .find(|(_, n)| matches!(n.kind, Kind::Touch { enabled: true }) && n.rect.contains(&t.win, 1.0) && n.parent.is_some_and(|p| t.nodes[p].rect.contains(&t.win, 1.0)) && n.opacity > 0.5)
        .map(|(i, _)| i)
}

/// Covered by a modal scrim (painted before it, nodes are in paint order) or by an open popup.
pub fn covered(t: &Tree, scrim: Option<usize>, i: usize) -> bool {
    let n = &t.nodes[i];
    if !n.popup && t.nodes.iter().any(|p| p.popup && p.parent.is_none_or(|q| !t.nodes[q].popup) && p.vis.intersect(&n.vis).area() > 1.0) {
        return true;
    }
    match scrim {
        Some(s) => i < s && !is_ancestor(t, i, s),
        None => false,
    }
}

#[derive(Debug, Clone)]
pub struct Finding {
    pub severity: &'static str,
    pub check: &'static str,
    pub step: String,
    pub what: String,
    pub rect: String,
}

impl Finding {
    pub fn json(&self) -> serde_json::Value {
        serde_json::json!({ "severity": self.severity, "check": self.check, "step": self.step, "what": self.what, "rect": self.rect })
    }
}

pub struct Frame<'a> {
    pub px: &'a [slint::Rgb8Pixel],
    pub w: usize,
    pub h: usize,
    pub scale: f32,
}

fn lum(c: [f32; 3]) -> f32 {
    let f = |v: f32| if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) };
    0.2126 * f(c[0]) + 0.7152 * f(c[1]) + 0.0722 * f(c[2])
}

pub fn contrast(a: [f32; 3], b: [f32; 3]) -> f32 {
    let (la, lb) = (lum(a), lum(b));
    (la.max(lb) + 0.05) / (la.min(lb) + 0.05)
}

impl Frame<'_> {
    /// Per-channel median of the pixels in a logical rect.
    pub fn median(&self, r: &Rect) -> Option<[f32; 3]> {
        let (x0, y0) = ((r.x * self.scale).max(0.0) as usize, (r.y * self.scale).max(0.0) as usize);
        let (x1, y1) = (((r.right() * self.scale) as usize).min(self.w), ((r.bottom() * self.scale) as usize).min(self.h));
        if x1 <= x0 || y1 <= y0 {
            return None;
        }
        let step = (((x1 - x0) * (y1 - y0)) / 4000).max(1);
        let mut ch: [Vec<u8>; 3] = Default::default();
        let mut k = 0;
        for y in y0..y1 {
            for x in x0..x1 {
                k += 1;
                if k % step != 0 {
                    continue;
                }
                let p = self.px[y * self.w + x];
                ch[0].push(p.r);
                ch[1].push(p.g);
                ch[2].push(p.b);
            }
        }
        let mut out = [0.0; 3];
        for (i, c) in ch.iter_mut().enumerate() {
            c.sort_unstable();
            out[i] = c[c.len() / 2] as f32 / 255.0;
        }
        Some(out)
    }
}

/// Where the glyphs actually are inside a text item's rect (its measured size, aligned).
pub fn ink_rect(n: &Node, t: &TextInfo) -> Rect {
    let w = t.need_w.min(n.rect.w);
    let h = t.need_h.min(n.rect.h);
    let x = match t.halign {
        1 => n.rect.x + (n.rect.w - w) / 2.0,
        2 => n.rect.right() - w,
        _ => n.rect.x,
    };
    let y = match t.valign {
        1 => n.rect.y + (n.rect.h - h) / 2.0,
        2 => n.rect.bottom() - h,
        _ => n.rect.y,
    };
    Rect::new(x, y, if t.wrap { n.rect.w.min(t.need_w) } else { w }, h)
}

fn meaningful(s: &str) -> bool {
    s.chars().any(|c| c.is_alphanumeric())
}

/// All checks on one state.
pub fn check(t: &Tree, frame: &Frame, step: &str) -> Vec<Finding> {
    let mut out = Vec::new();
    let mut add = |sev: &'static str, check: &'static str, what: String, r: &Rect| {
        out.push(Finding { severity: sev, check, step: step.to_string(), what, rect: r.fmt() });
    };
    let sc = scrim(t);
    let mut texts: Vec<(usize, Rect)> = Vec::new();
    for (i, n) in t.nodes.iter().enumerate() {
        if covered(t, sc, i) || n.opacity < 0.6 || n.vis.area() < 1.0 {
            continue;
        }
        if let Kind::Text(ti) = &n.kind {
            if !meaningful(&ti.text) {
                continue;
            }
            let short: String = ti.text.chars().take(60).collect();
            let ink = ink_rect(n, ti);
            // Text that does not fit its box.
            if !ti.wrap && !ti.elide && ti.need_w > n.rect.w + 1.5 {
                add("fail", "text-cut", format!("\"{short}\" needs {:.0}px, has {:.0}px ({})", ti.need_w, n.rect.w, owner_label(t, i)), &n.rect);
            }
            if ti.elide && (ti.need_w > n.rect.w + 1.5 || (ti.wrap && ti.need_h > n.rect.h + 2.0)) {
                add("info", "text-elided", format!("\"{short}\" elided: needs {:.0}px, has {:.0}px", ti.need_w, n.rect.w), &n.rect);
            }
            let tol = if ti.wrap { 2.0 } else { ti.size * 0.35 };
            // A wrapped text with elide is a deliberate line clamp (reported as elided above).
            if ti.need_h > n.rect.h + tol && !(ti.wrap && ti.elide) {
                add("fail", "text-cut-vertical", format!("\"{short}\" needs {:.0}px height, has {:.0}px ({})", ti.need_h, n.rect.h, owner_label(t, i)), &n.rect);
            }
            // Glyphs cut by a container clip or the window edge (scrolling lists excluded).
            let inside = ink.intersect(&n.hard_clip);
            if !n.in_flick && inside.area() + 2.0 < ink.area() * 0.97 {
                add("fail", "text-clipped", format!("\"{short}\" is cut by its container or the window edge ({})", owner_label(t, i)), &ink);
            }
            // WCAG AA contrast: text colour over the rendered background.
            if !n.disabled_ctx
                && let Some(bg) = frame.median(&ink.intersect(&n.vis))
            {
                let a = ti.color[3] * n.opacity;
                let fg = [ti.color[0] * a + bg[0] * (1.0 - a), ti.color[1] * a + bg[1] * (1.0 - a), ti.color[2] * a + bg[2] * (1.0 - a)];
                let ratio = contrast(fg, bg);
                let large = ti.size >= 24.0 || (ti.size >= 18.66 && ti.weight >= 700);
                let need = if large { 3.0 } else { 4.5 };
                if ratio + 0.05 < need {
                    add("fail", "contrast", format!("\"{short}\" {ratio:.2}:1 (needs {need}:1, {:.0}px)", ti.size), &ink);
                }
            }
            texts.push((i, ink.intersect(&n.vis)));
        }
    }
    // Text drawn over other text.
    for a in 0..texts.len() {
        for b in a + 1..texts.len() {
            let (ia, ra) = texts[a];
            let (ib, rb) = texts[b];
            let ov = ra.intersect(&rb).area();
            if ov > 4.0 && ov > ra.area().min(rb.area()) * 0.2 && !is_ancestor(t, ia, ib) {
                let ta = if let Kind::Text(x) = &t.nodes[ia].kind { x.text.chars().take(40).collect::<String>() } else { String::new() };
                let tb = if let Kind::Text(x) = &t.nodes[ib].kind { x.text.chars().take(40).collect::<String>() } else { String::new() };
                add("fail", "text-overlap", format!("\"{ta}\" overlaps \"{tb}\""), &ra.intersect(&rb));
            }
        }
    }
    // Controls.
    let ctrls: Vec<usize> = t.nodes.iter().enumerate().filter(|(i, n)| n.is_control() && !covered(t, sc, *i) && n.opacity > 0.6 && n.vis.area() >= 1.0).map(|(i, _)| i).collect();
    for &i in &ctrls {
        let n = &t.nodes[i];
        if n.label.trim().is_empty() && n.role != AccessibleRole::TextInput {
            add("fail", "unnamed-control", format!("{} without an accessible name ({})", n.role_name(), n.ty), &n.rect);
        }
        if !n.in_flick && n.vis.area() < n.rect.area() * 0.9 {
            add("fail", "control-cut", format!("{} \"{}\" is partly outside the window or its container", n.role_name(), n.label), &n.rect);
        }
        if n.vis.area() >= n.rect.area() * 0.9 && (n.rect.w < 23.5 || n.rect.h < 23.5) {
            add("warn", "small-target", format!("{} \"{}\" is {:.0}x{:.0}px (WCAG 2.5.8 wants 24x24)", n.role_name(), n.label, n.rect.w, n.rect.h), &n.rect);
        }
    }
    for a in 0..ctrls.len() {
        for b in a + 1..ctrls.len() {
            let (ia, ib) = (ctrls[a], ctrls[b]);
            if is_ancestor(t, ia, ib) || is_ancestor(t, ib, ia) {
                continue;
            }
            let (ra, rb) = (t.nodes[ia].vis, t.nodes[ib].vis);
            let ov = ra.intersect(&rb).area();
            if ov > 4.0 && ov > ra.area().min(rb.area()) * 0.3 {
                add("fail", "control-overlap", format!("{} \"{}\" overlaps {} \"{}\"", t.nodes[ia].role_name(), t.nodes[ia].label, t.nodes[ib].role_name(), t.nodes[ib].label), &ra.intersect(&rb));
            }
        }
    }
    out
}

/// Visible, uncovered, enabled controls a user can click (for the dead-control crawl).
pub fn clickable(t: &Tree) -> Vec<(String, &'static str, Rect)> {
    let sc = scrim(t);
    t.nodes
        .iter()
        .enumerate()
        .filter(|(i, n)| n.is_control() && n.enabled && !n.selected && !covered(t, sc, *i) && n.opacity > 0.6 && n.vis.area() >= n.rect.area() * 0.5 && n.role != AccessibleRole::TextInput)
        .map(|(_, n)| (n.label.clone(), n.role_name(), n.vis))
        .collect()
}

pub fn item_parent(i: &ItemRc) -> Option<ItemRc> {
    i.parent_item(ParentItemTraversalMode::FindAllParents)
}
