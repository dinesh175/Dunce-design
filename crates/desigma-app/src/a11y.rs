//! Accessibility checker (View -> Accessibility checker): finds text without enough contrast,
//! very small text and clickable layers that are hard to tap, on the page or in the selection.
//!
//! `audit` is a pure function over the document; `show` draws the floating results panel.
//! Contrast follows WCAG 2.2: 4.5:1 for body text and 3:1 for large text (24 px, or 18.66 px
//! bold). Colours come from the document, not from rendered pixels, so text over an image
//! cannot be measured and is listed for a manual check.

use crate::app::App;
use crate::icons::Icon;
use crate::panels::{clipped, scrollbar, wheel_scroll};
use crate::util::world_aabb;
use crate::widgets::{self, elide};
use crate::{i18n::tr, theme};
use desigma_doc::{resolve_node, Color, Document, Node, NodeId, NodeKind, Paint, PaintKind, Rect as DRect, Trigger, Vec2 as DV};
use egui::{Align2, Color32, Context, Id, Order, Pos2, Rect, Sense, Vec2};

/// Smaller text than this is flagged (WCAG sets no minimum; this is common guidance).
pub const MIN_TEXT_PX: f32 = 12.0;
/// WCAG 2.2, 2.5.8 Target Size (Minimum).
pub const MIN_TARGET_PX: f32 = 24.0;

#[derive(Clone, Debug, PartialEq)]
pub enum Problem {
    /// The measured ratio, the ratio needed, and a text colour that passes (when one can be applied).
    Contrast {
        ratio: f32,
        need: f32,
        fix: Option<Color>,
    },
    /// Text over an image: no single background colour to compare with.
    Unmeasured,
    SmallText(f32),
    SmallTarget(f32, f32),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Issue {
    pub node: NodeId,
    pub name: String,
    pub problem: Problem,
}

impl Issue {
    pub fn describe(&self) -> String {
        // floor, so that a failing 4.496 never reads as a passing "4.5"
        let r = |v: f32| format!("{:.2}", (v * 100.0).floor() / 100.0);
        match &self.problem {
            Problem::Contrast { ratio, need, .. } => format!("Contrast {}:1, needs {need}:1", r(*ratio)),
            Problem::Unmeasured => "Text over an image, check by eye".into(),
            Problem::SmallText(px) => format!("Text is {} px, use {MIN_TEXT_PX} or more", widgets::fmt_num(*px)),
            Problem::SmallTarget(w, h) => {
                format!("Tap target {} × {}, use {MIN_TARGET_PX} or more", widgets::fmt_num(*w), widgets::fmt_num(*h))
            }
        }
    }
}

// ---------------------------------------------------------------- colour maths
pub fn luminance(c: Color) -> f32 {
    let f = |v: f32| if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) };
    0.2126 * f(c.r) + 0.7152 * f(c.g) + 0.0722 * f(c.b)
}

/// WCAG contrast ratio of two opaque colours, 1..21.
pub fn contrast(a: Color, b: Color) -> f32 {
    let (a, b) = (luminance(a), luminance(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

/// `top` at its own alpha over the opaque `under`.
fn over(top: Color, under: Color) -> Color {
    let m = |t: f32, u: f32| t * top.a + u * (1.0 - top.a);
    Color { r: m(top.r, under.r), g: m(top.g, under.g), b: m(top.b, under.b), a: 1.0 }
}

/// The colour nearest to `text` (mixed towards black or white) reaching `need` on every
/// background, or `None` when neither direction can.
pub fn passing_color(text: Color, backs: &[Color], need: f32) -> Option<Color> {
    let quantize = |c: Color| Color::from_hex(&c.to_hex()).unwrap_or(c);
    let passes = |c: Color| backs.iter().all(|b| contrast(c, *b) >= need);
    let opaque = text.with_alpha(1.0);
    (1..=50).flat_map(|step| [Color::BLACK, Color::WHITE].map(|end| quantize(over(end.with_alpha(step as f32 / 50.0), opaque)))).find(|c| passes(*c))
}

// ---------------------------------------------------------------- the audit
/// What can be behind a text: the possible colours (several under a gradient), or an image.
#[derive(Clone)]
enum Backdrop {
    Colors(Vec<Color>),
    Image,
}

/// A painted surface: its bounds on the page and its paints, bottom first.
struct Surface {
    rect: DRect,
    paints: Vec<Paint>,
    opacity: f32,
}

fn paint_colors(p: &Paint, opacity: f32) -> Option<Vec<Color>> {
    let fade = |c: &Color| c.with_alpha(c.a * p.opacity * opacity);
    match &p.kind {
        PaintKind::Solid(c) => Some(vec![fade(c)]),
        PaintKind::LinearGradient { stops, .. }
        | PaintKind::RadialGradient { stops, .. }
        | PaintKind::AngularGradient { stops, .. }
        | PaintKind::DiamondGradient { stops, .. } => Some(stops.iter().map(|s| fade(&s.color)).collect()),
        PaintKind::Image { .. } => None,
    }
}

fn backdrop(base: Color, surfaces: &[Surface], at: DV) -> Backdrop {
    const MAX_COLORS: usize = 64;
    let mut out = Backdrop::Colors(vec![base]);
    let inside = |r: &DRect| at.x >= r.x && at.y >= r.y && at.x <= r.x + r.w && at.y <= r.y + r.h;
    for s in surfaces.iter().filter(|s| inside(&s.rect)) {
        for p in s.paints.iter().filter(|p| p.visible && p.opacity > 0.0) {
            let Some(tops) = paint_colors(p, s.opacity) else {
                out = Backdrop::Image;
                continue;
            };
            let covers = !tops.is_empty() && tops.iter().all(|c| c.a > 0.999);
            out = match out {
                _ if covers => Backdrop::Colors(tops),
                Backdrop::Image => Backdrop::Image,
                Backdrop::Colors(under) => {
                    let mut mixed: Vec<Color> = tops.iter().flat_map(|t| under.iter().map(|u| over(*t, *u))).collect();
                    if mixed.is_empty() {
                        mixed = under;
                    }
                    mixed.truncate(MAX_COLORS);
                    Backdrop::Colors(mixed)
                }
            };
        }
    }
    out
}

struct Walk<'a> {
    doc: &'a Document,
    base: Color,
    /// Surfaces painted so far, in paint order.
    surfaces: Vec<Surface>,
    /// Empty audits the whole page.
    roots: &'a [NodeId],
    out: Vec<Issue>,
}

impl Walk<'_> {
    fn visit(&mut self, id: NodeId, opacity: f32, in_scope: bool) {
        let doc = self.doc;
        let Some(raw) = doc.get(id) else { return };
        let n = resolve_node(doc, raw);
        if !n.visible {
            return;
        }
        let in_scope = in_scope || self.roots.contains(&id);
        let opacity = opacity * n.opacity;
        let rect = world_aabb(doc, id);
        if in_scope {
            if let NodeKind::Text(t) = &n.kind {
                self.text(raw, &n, t, rect, opacity);
            }
            let clickable = n.prototype.reactions.iter().any(|r| matches!(r.trigger, Trigger::OnClick));
            if clickable && (n.size.x < MIN_TARGET_PX - 0.01 || n.size.y < MIN_TARGET_PX - 0.01) {
                self.push(raw, Problem::SmallTarget(n.size.x, n.size.y));
            }
        }
        // a mask and a text are not surfaces other text sits on
        if !matches!(n.kind, NodeKind::Text(_) | NodeKind::Line) && !n.is_mask && !n.fills.is_empty() {
            self.surfaces.push(Surface { rect, paints: n.fills.clone(), opacity });
        }
        for c in &raw.children {
            self.visit(*c, opacity, in_scope);
        }
    }

    fn push(&mut self, n: &Node, problem: Problem) {
        self.out.push(Issue { node: n.id, name: n.name.clone(), problem });
    }

    fn text(&mut self, raw: &Node, n: &Node, t: &desigma_doc::TextProps, rect: DRect, opacity: f32) {
        if t.content.trim().is_empty() {
            return;
        }
        // every style in use: the runs, plus the base style where runs leave gaps
        let covered: usize = t.runs.iter().map(|r| r.end.saturating_sub(r.start)).sum();
        let mut styles: Vec<_> = t.runs.iter().filter(|r| r.end > r.start).map(|r| &r.style).collect();
        if covered < t.content.len() {
            styles.push(&t.style);
        }
        let smallest = styles.iter().map(|s| s.font_size).fold(f32::MAX, f32::min);
        if smallest < MIN_TEXT_PX - 0.01 {
            self.push(raw, Problem::SmallText(smallest));
        }
        let center = DV::new(rect.x + rect.w / 2.0, rect.y + rect.h / 2.0);
        let backs = match backdrop(self.base, &self.surfaces, center) {
            Backdrop::Colors(c) => c,
            Backdrop::Image => return self.push(raw, Problem::Unmeasured),
        };
        let mut worst: Option<(f32, f32, Color)> = None;
        for s in &styles {
            let large = s.font_size >= 24.0 || (s.font_size >= 18.66 && s.font_weight >= 700);
            let need = if large { 3.0 } else { 4.5 };
            // the top visible paint decides; an image or no fill cannot be measured
            let Some(top) = s.fills.iter().rev().find(|p| p.visible && p.opacity > 0.0) else { continue };
            for c in paint_colors(top, opacity).unwrap_or_default() {
                for b in &backs {
                    let ratio = contrast(over(c, *b), *b);
                    if ratio < need && worst.is_none_or(|(r, ..)| ratio < r) {
                        worst = Some((ratio, need, c));
                    }
                }
            }
        }
        if let Some((ratio, need, color)) = worst {
            // One plain colour can be corrected here; gradients, mixed styles and colours that
            // come from a variable or a main component are changed at their source.
            let simple = t.runs.is_empty()
                && matches!(n.kind, NodeKind::Text(_))
                && matches!(t.style.fills.as_slice(), [Paint { kind: PaintKind::Solid(_), .. }])
                && !raw.locked
                && !raw.variables.bindings.keys().any(|k| k.starts_with("fills"))
                && !crate::ops::is_protected_layer(self.doc, raw);
            let fix = if simple { passing_color(color, &backs, need) } else { None };
            self.push(raw, Problem::Contrast { ratio, need, fix });
        }
    }
}

/// The problems on `page`, in layer order; only inside `roots` when there are any.
pub fn audit(doc: &Document, page: NodeId, roots: &[NodeId]) -> Vec<Issue> {
    let Some(pn) = doc.get(page) else { return vec![] };
    let base = if let NodeKind::Page { background } = &pn.kind { over(*background, Color::WHITE) } else { Color::WHITE };
    let mut w = Walk { doc, base, surfaces: vec![], roots, out: vec![] };
    for c in &pn.children {
        w.visit(*c, 1.0, roots.is_empty());
    }
    w.out
}

// ---------------------------------------------------------------- the panel
#[derive(Default)]
pub struct A11yState {
    pub open: bool,
    pub issues: Vec<Issue>,
    /// Checks only these layers; empty is the whole page.
    pub roots: Vec<NodeId>,
    pub current: Option<NodeId>,
    scroll: f32,
    ran_at: f64,
    page: Option<NodeId>,
}

const W: f32 = 320.0;
const HEAD: f32 = 44.0;
const SCOPE: f32 = 32.0;
const ROW: f32 = 48.0;
const MAX_ROWS: f32 = 8.0;

impl App {
    /// Opens the checker on the selected containers, or on the whole page.
    pub fn toggle_a11y(&mut self) {
        self.a11y.open ^= true;
        self.a11y.scroll = 0.0;
        self.a11y.current = None;
        self.a11y.roots = self.top_selection();
        self.a11y_refresh(true);
    }

    fn a11y_refresh(&mut self, force: bool) {
        let stale_after = if self.doc.nodes.len() > 5000 { 1.5 } else { 0.4 };
        if !force && self.a11y.page == Some(self.page) && (self.now - self.a11y.ran_at).abs() < stale_after {
            return;
        }
        let page = self.page;
        self.a11y.roots.retain(|id| self.doc.page_of(*id) == Some(page));
        self.a11y.issues = audit(&self.doc, page, &self.a11y.roots);
        self.a11y.ran_at = self.now;
        self.a11y.page = Some(page);
    }

    /// Sets the text to the suggested colour (one undo step).
    pub fn a11y_fix(&mut self, id: NodeId, color: Color) {
        self.edit_nodes(&[id], |n| {
            if let NodeKind::Text(t) = &mut n.kind {
                t.style.fills = vec![Paint::solid(color)];
                n.style_refs.remove("fill");
            }
        });
        self.a11y_refresh(true);
    }
}

/// Draws the panel when it is open. Call once per frame.
pub fn show(app: &mut App, ctx: &Context) {
    if !app.a11y.open {
        return;
    }
    if app.is_board() || app.home.is_some() || app.proto.present.is_some() {
        return;
    }
    app.a11y_refresh(false);
    let issues = app.a11y.issues.clone();
    let area = app.canvas_rect;
    let rows = (issues.len() as f32).clamp(1.0, MAX_ROWS);
    let h = (HEAD + SCOPE + rows * ROW + 8.0).min(area.height() - 24.0).max(HEAD + SCOPE + ROW + 8.0);
    let rect = Rect::from_min_size(Pos2::new(area.right() - W - 12.0, area.top() + 12.0), Vec2::new(W, h));
    let (mut close, mut go, mut fix, mut whole_page) = (false, None, None, false);
    egui::Area::new(Id::new("a11y-panel")).order(Order::Foreground).fixed_pos(rect.min).interactable(true).show(ctx, |ui| {
        ui.allocate_rect(rect, Sense::click_and_drag());
        let p = ui.painter().clone();
        widgets::menu_panel(&p, rect, theme::MENU_RADIUS);
        widgets::record(ui, "a11y-panel", rect);
        let title = Pos2::new(rect.left() + 16.0, rect.top() + HEAD / 2.0);
        p.text(title, Align2::LEFT_CENTER, tr("Accessibility"), theme::font_body_strong(), theme::TEXT);
        let x = Rect::from_min_size(Pos2::new(rect.right() - 36.0, rect.top() + 10.0), Vec2::splat(24.0));
        close = widgets::icon_button(ui, x, "a11y-close", Icon::Close, false, "Close").clicked();
        widgets::hline(&p, rect.left(), rect.right(), rect.top() + HEAD, theme::BORDER);

        let line = rect.top() + HEAD + SCOPE / 2.0;
        let scope = if app.a11y.roots.is_empty() { "This page" } else { "Selection" };
        let count = match issues.len() {
            1 => "1 issue".to_string(),
            n => format!("{n} issues"),
        };
        p.text(Pos2::new(rect.left() + 16.0, line), Align2::LEFT_CENTER, format!("{} · {count}", tr(scope)), theme::font_body(), theme::TEXT_SECONDARY);
        if !app.a11y.roots.is_empty() {
            let b = Rect::from_center_size(Pos2::new(rect.right() - 16.0 - 52.0, line), Vec2::new(104.0, 24.0));
            whole_page = crate::panels::inspect::small_button(ui, b, "a11y-page", "Check whole page");
        }

        let list = Rect::from_min_max(Pos2::new(rect.left(), rect.top() + HEAD + SCOPE), Pos2::new(rect.right(), rect.bottom() - 8.0));
        if issues.is_empty() {
            p.text(list.center(), Align2::CENTER_CENTER, tr("No issues found"), theme::font_body(), theme::TEXT_TERTIARY);
            return;
        }
        let content = issues.len() as f32 * ROW;
        wheel_scroll(ui, list, &mut app.a11y.scroll, content);
        let scroll = app.a11y.scroll;
        clipped(ui, list, |ui| {
            let p = ui.painter().clone();
            let first = (scroll / ROW).floor().max(0.0) as usize;
            for (i, issue) in issues.iter().enumerate().skip(first) {
                let r = Rect::from_min_size(Pos2::new(list.left() + 8.0, list.top() + i as f32 * ROW - scroll), Vec2::new(W - 16.0, ROW));
                if r.top() > list.bottom() {
                    break;
                }
                widgets::record(ui, &format!("a11y-row:{i}"), r);
                let resp = ui.interact(r, ui.id().with(("a11y-row", i)), Sense::click());
                if app.a11y.current == Some(issue.node) {
                    p.rect_filled(r, theme::cr(theme::RADIUS_MEDIUM), theme::BG_SELECTED);
                } else if resp.hovered() {
                    p.rect_filled(r, theme::cr(theme::RADIUS_MEDIUM), theme::BG_TRANSPARENT_HOVER);
                }
                let icon_c = Pos2::new(r.left() + 16.0, r.center().y);
                let (icon, tint) = match issue.problem {
                    Problem::Contrast { .. } => (Icon::Warning, theme::DANGER),
                    Problem::Unmeasured => (Icon::Info, theme::ICON_SECONDARY),
                    _ => (Icon::Warning, theme::ICON_SECONDARY),
                };
                crate::icons::paint(&p, icon, icon_c, 14.0, tint);
                let fixable = if let Problem::Contrast { fix: Some(c), .. } = issue.problem { Some(c) } else { None };
                let text_w = r.width() - 40.0 - if fixable.is_some() { 72.0 } else { 0.0 };
                let tx = r.left() + 32.0;
                let name = elide(&p, &issue.name, &theme::font_body_strong(), text_w);
                p.text(Pos2::new(tx, r.top() + 16.0), Align2::LEFT_CENTER, name, theme::font_body_strong(), theme::TEXT);
                let what = elide(&p, &issue.describe(), &theme::font_body(), text_w);
                p.text(Pos2::new(tx, r.top() + 33.0), Align2::LEFT_CENTER, what, theme::font_body(), theme::TEXT_SECONDARY);
                let mut on_fix = false;
                if let Some(c) = fixable {
                    let b = Rect::from_center_size(Pos2::new(r.right() - 36.0, r.center().y), Vec2::new(56.0, 24.0));
                    on_fix = small_fix(ui, b, i, c);
                    if on_fix {
                        fix = Some((issue.node, c));
                    }
                }
                if resp.clicked() && !on_fix {
                    go = Some(issue.node);
                }
            }
        });
        scrollbar(ui, list, scroll, content);
    });
    if close {
        app.a11y.open = false;
    }
    if whole_page {
        app.a11y.roots.clear();
        app.a11y.scroll = 0.0;
        app.a11y_refresh(true);
    }
    if let Some((id, c)) = fix {
        app.a11y_fix(id, c);
    } else if let Some(id) = go {
        app.a11y.current = Some(id);
        app.selection = vec![id];
        app.reveal(id);
    }
    // keeps following edits while it is open
    ctx.request_repaint_after(std::time::Duration::from_millis(500));
}

/// The "Fix" button, with a swatch of the colour it would set.
fn small_fix(ui: &mut egui::Ui, r: Rect, i: usize, c: Color) -> bool {
    widgets::record(ui, &format!("a11y-fix:{i}"), r);
    let resp = ui.interact(r, ui.id().with(("a11y-fix", i)), Sense::click());
    let p = ui.painter();
    p.rect_filled(r, theme::cr(theme::RADIUS_MEDIUM), if resp.hovered() { theme::BG_TERTIARY } else { theme::BG_SECONDARY });
    let byte = |v: f32| (v * 255.0).round() as u8;
    let sw = Rect::from_center_size(Pos2::new(r.left() + 14.0, r.center().y), Vec2::splat(12.0));
    widgets::swatch(p, sw, Color32::from_rgb(byte(c.r), byte(c.g), byte(c.b)));
    p.text(Pos2::new(r.left() + 26.0, r.center().y), Align2::LEFT_CENTER, tr("Fix"), theme::font_body(), theme::TEXT);
    resp.on_hover_text(format!("Set the text to #{}", c.to_hex())).clicked()
}

#[cfg(test)]
mod tests {
    use super::*;
    use desigma_doc::{GradientStop, TextProps};

    fn text(d: &mut Document, parent: NodeId, at: (f32, f32), size: f32, color: Color) -> NodeId {
        let id = d.alloc_id();
        let mut t = TextProps { content: "Hello".into(), ..Default::default() };
        t.style.font_size = size;
        t.style.fills = vec![Paint::solid(color)];
        let mut n = Node::new(id, NodeKind::Text(t));
        n.name = "Label".into();
        n.transform = desigma_doc::Affine::translate(at.0, at.1);
        n.size = DV::new(60.0, 20.0);
        d.insert(parent, n).unwrap()
    }
    fn card(fill: Paint) -> (Document, NodeId, NodeId) {
        let mut d = Document::new("t");
        let page = d.add_page("p");
        let id = d.alloc_id();
        let mut f = Node::frame(id, DRect::new(0.0, 0.0, 200.0, 100.0));
        f.fills = vec![fill];
        let f = d.insert(page, f).unwrap();
        (d, page, f)
    }
    fn grey(v: u8) -> Color {
        Color::rgb(v, v, v)
    }

    #[test]
    fn ratios_match_the_wcag_reference_values() {
        assert!((contrast(Color::BLACK, Color::WHITE) - 21.0).abs() < 1e-3);
        assert!((contrast(grey(0x76), Color::WHITE) - 4.54).abs() < 0.01);
        assert!((contrast(grey(0x77), Color::WHITE) - 4.48).abs() < 0.01);
    }

    #[test]
    fn body_and_large_text_have_different_limits() {
        let (mut d, page, f) = card(Paint::solid(Color::WHITE));
        let body = text(&mut d, f, (10.0, 10.0), 16.0, grey(0x88)); // 3.5:1
        text(&mut d, f, (10.0, 40.0), 24.0, grey(0x88));
        let found = audit(&d, page, &[]);
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!(found[0].node, body);
        let Problem::Contrast { fix: Some(c), .. } = found[0].problem else { panic!("{found:?}") };
        assert!(contrast(c, Color::WHITE) >= 4.5);
    }

    #[test]
    fn the_backdrop_is_what_is_painted_under_the_text() {
        // white text: fails on the white card, passes on a black layer placed under it
        let (mut d, page, f) = card(Paint::solid(Color::WHITE));
        let id = d.alloc_id();
        let mut r = Node::rectangle(id, DRect::new(0.0, 0.0, 100.0, 40.0));
        r.fills = vec![Paint::solid(Color::BLACK)];
        d.insert(f, r).unwrap();
        text(&mut d, f, (10.0, 10.0), 16.0, Color::WHITE);
        let bare = text(&mut d, f, (10.0, 60.0), 16.0, Color::WHITE);
        let found = audit(&d, page, &[]);
        assert_eq!(found.iter().map(|i| i.node).collect::<Vec<_>>(), [bare]);
        // a half transparent black layer is only mid grey over white
        d.get_mut(id).unwrap().opacity = 0.5;
        assert_eq!(audit(&d, page, &[]).len(), 2);
        d.get_mut(id).unwrap().visible = false;
        assert_eq!(audit(&d, page, &[]).len(), 2);
    }

    #[test]
    fn gradients_use_the_worst_stop_and_images_are_left_to_the_eye() {
        let stops = vec![GradientStop { pos: 0.0, color: Color::BLACK }, GradientStop { pos: 1.0, color: Color::WHITE }];
        let handles = [DV::new(0.0, 0.0), DV::new(1.0, 0.0), DV::new(0.0, 1.0)];
        let mut fill = Paint::solid(Color::WHITE);
        fill.kind = PaintKind::LinearGradient { handles, stops };
        let (mut d, page, f) = card(fill.clone());
        text(&mut d, f, (10.0, 10.0), 16.0, Color::WHITE);
        let Problem::Contrast { ratio, fix: Some(c), .. } = audit(&d, page, &[])[0].problem else { panic!() };
        assert!(ratio < 1.01, "white on the white end");
        assert!(contrast(c, Color::BLACK) >= 4.5 && contrast(c, Color::WHITE) >= 4.5, "the fix holds along the whole gradient");
        fill.kind = PaintKind::Image { image_ref: "x".into(), scale_mode: Default::default() };
        d.get_mut(f).unwrap().fills = vec![fill];
        assert_eq!(audit(&d, page, &[])[0].problem, Problem::Unmeasured);
    }

    #[test]
    fn tiny_text_and_scope() {
        let (mut d, page, f) = card(Paint::solid(Color::WHITE));
        let small = text(&mut d, f, (10.0, 10.0), 9.0, Color::BLACK);
        let ok = text(&mut d, f, (10.0, 40.0), 14.0, Color::BLACK);
        assert_eq!(audit(&d, page, &[])[0].problem, Problem::SmallText(9.0));
        assert_eq!(audit(&d, page, &[small]).len(), 1);
        assert!(audit(&d, page, &[ok]).is_empty());
    }

    #[test]
    fn a_failing_ratio_never_reads_as_passing() {
        let i = Issue { node: NodeId(1), name: "x".into(), problem: Problem::Contrast { ratio: 4.499, need: 4.5, fix: None } };
        assert_eq!(i.describe(), "Contrast 4.49:1, needs 4.5:1");
    }
}
