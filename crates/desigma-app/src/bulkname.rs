//! Bulk rename (Ctrl+R with several layers selected): a new name for every selected layer from
//! one pattern, with an optional find text and a live preview.
//!
//! In the pattern `$&` is the current name, `$n` counts up and `$N` counts down; repeating the
//! letter pads with zeros (`$nnn` gives 001). With a find text only its matches are replaced.

use crate::app::App;
use crate::edit::Tx;
use crate::widgets::{self, elide};
use crate::{i18n::tr, theme};
use desigma_doc::NodeId;
use egui::{Align2, Color32, Context, Id, Key, Modifiers, Order, Pos2, Rect, Sense, Vec2};

#[derive(Clone, Debug, Default)]
pub struct BulkRename {
    /// The layers in panel order (top first).
    pub ids: Vec<NodeId>,
    pub find: String,
    pub pattern: String,
    pub start: i64,
    fresh: bool,
}

/// Expands `pattern` for the layer called `name`, number `i` of `count`.
fn expand(pattern: &str, name: &str, i: usize, count: usize, start: i64) -> String {
    let mut out = String::new();
    let mut rest = pattern;
    while let Some(at) = rest.find('$') {
        out.push_str(&rest[..at]);
        let after = &rest[at + 1..];
        let letter = after.chars().next();
        rest = match letter {
            Some('&') => {
                out.push_str(name);
                &after[1..]
            }
            Some(l @ ('n' | 'N')) => {
                let width = after.chars().take_while(|c| *c == l).count();
                let v = start.saturating_add(if l == 'n' { i } else { count - 1 - i } as i64);
                let digits = format!("{:0width$}", v.unsigned_abs());
                if v < 0 {
                    out.push('-');
                }
                out.push_str(&digits);
                &after[width..]
            }
            _ => {
                out.push('$');
                after
            }
        };
    }
    out + rest
}

/// The new name of a layer. An empty pattern without a find text keeps the name; with one it
/// deletes the matches.
pub fn new_name(name: &str, find: &str, pattern: &str, i: usize, count: usize, start: i64) -> String {
    let made = if find.is_empty() {
        expand(pattern, name, i, count, start)
    } else if name.contains(find) {
        name.replace(find, &expand(pattern, find, i, count, start))
    } else {
        name.to_string()
    };
    let made = made.trim();
    if made.is_empty() {
        name.to_string()
    } else {
        made.to_string()
    }
}

impl App {
    /// Rename layer: in place for one layer, the bulk dialog for several.
    pub fn begin_bulk_rename(&mut self) {
        // panel order: the front-most layer is the first row
        let mut ids = Vec::new();
        self.doc.walk(self.page, |n, _| ids.push(n.id));
        ids.reverse();
        ids.retain(|id| self.selection.contains(id) && self.can_rename(*id) && desigma_doc::set_of_variant(&self.doc, *id).is_none());
        if ids.is_empty() {
            self.show_toast("None of the selected layers can be renamed", true);
            return;
        }
        self.ui.bulk_rename = Some(BulkRename { ids, pattern: "$&".into(), start: 1, fresh: true, ..Default::default() });
    }

    fn bulk_names(&self, b: &BulkRename) -> Vec<(NodeId, String, String)> {
        let live: Vec<_> = b.ids.iter().filter_map(|id| self.doc.get(*id)).collect();
        live.iter().enumerate().map(|(i, n)| (n.id, n.name.clone(), new_name(&n.name, &b.find, &b.pattern, i, live.len(), b.start))).collect()
    }

    /// Renames every layer in one undo step.
    pub fn apply_bulk_rename(&mut self, b: &BulkRename) {
        let mut tx = Tx::new();
        for (id, old, new) in self.bulk_names(b) {
            if old != new {
                if let Some(n) = tx.ed.node(&mut self.doc, id) {
                    n.name = new;
                }
            }
        }
        self.run_tx(tx);
    }
}

const W: f32 = 440.0;
const PAD: f32 = 20.0;
const LABEL_W: f32 = 104.0;
const PREVIEW_ROWS: usize = 5;

fn field(ui: &mut egui::Ui, r: Rect, key: &str, text: &mut String, hint: &str) -> egui::Response {
    let id = Id::new(("bulk-rename", key));
    widgets::field::field_bg(ui, r, id);
    widgets::record(ui, &format!("bulk:{key}"), r);
    let te = egui::TextEdit::singleline(text)
        .id(id)
        .font(theme::font_body())
        .text_color(theme::TEXT)
        .frame(egui::Frame::NONE.inner_margin(egui::Margin::symmetric(8, 0)))
        .vertical_align(egui::Align::Center)
        .hint_text(egui::RichText::new(tr(hint)).font(theme::font_body()).color(theme::TEXT_TERTIARY))
        .desired_width(r.width());
    ui.put(r, te)
}

pub fn show(app: &mut App, ctx: &Context) {
    let Some(mut b) = app.ui.bulk_rename.take() else { return };
    let (esc, enter) = ctx.input_mut(|i| (i.consume_key(Modifiers::NONE, Key::Escape), i.consume_key(Modifiers::NONE, Key::Enter)));
    let screen = ctx.content_rect();
    let shown = b.ids.len().min(PREVIEW_ROWS);
    let more = b.ids.len() - shown;
    let h = 56.0 + 3.0 * 36.0 + 36.0 + shown as f32 * 24.0 + if more > 0 { 24.0 } else { 0.0 } + 24.0 + 32.0 + PAD;
    let rect = Rect::from_center_size(screen.center(), Vec2::new(W.min(screen.width() - 32.0), h));
    let (mut close, mut apply) = (esc, enter);
    egui::Area::new(Id::new("bulk-rename")).order(Order::Foreground).fixed_pos(screen.min).interactable(true).show(ctx, |ui| {
        let scrim = ui.allocate_rect(screen, Sense::click_and_drag());
        let p = ui.painter().clone();
        p.rect_filled(screen, 0.0, Color32::from_black_alpha(100));
        if scrim.clicked() && !rect.contains(scrim.interact_pointer_pos().unwrap_or(Pos2::ZERO)) {
            close = true;
        }
        widgets::menu_panel(&p, rect, theme::MENU_RADIUS);
        let x = rect.left() + PAD;
        let title = format!("Rename {} layers", b.ids.len());
        p.text(Pos2::new(x, rect.top() + 28.0), Align2::LEFT_CENTER, title, theme::font_large_strong(), theme::TEXT);
        let mut y = rect.top() + 56.0;
        let mut start = b.start.to_string();
        for (key, label, text, hint) in [
            ("find", "Find", &mut b.find, "Leave empty to replace the whole name"),
            ("pattern", "Rename to", &mut b.pattern, "New name"),
            ("start", "Start at", &mut start, "1"),
        ] {
            p.text(Pos2::new(x, y + 14.0), Align2::LEFT_CENTER, tr(label), theme::font_body(), theme::TEXT_SECONDARY);
            let r = Rect::from_min_max(Pos2::new(x + LABEL_W, y), Pos2::new(rect.right() - PAD, y + 28.0));
            let resp = field(ui, r, key, text, hint);
            if key == "pattern" && b.fresh {
                resp.request_focus();
            }
            y += 36.0;
        }
        b.fresh = false;
        b.start = if start.is_empty() { 0 } else { start.parse().unwrap_or(b.start) };
        p.text(
            Pos2::new(x, y + 10.0),
            Align2::LEFT_CENTER,
            tr("$& current name, $n number up, $N number down, $nn pads with zeros"),
            theme::font_small(),
            theme::TEXT_TERTIARY,
        );
        y += 36.0;
        let half = (rect.width() - 2.0 * PAD - 24.0) / 2.0;
        for (_, old, new) in app.bulk_names(&b).iter().take(shown) {
            let old_s = elide(&p, old, &theme::font_body(), half);
            p.text(Pos2::new(x, y + 8.0), Align2::LEFT_CENTER, old_s, theme::font_body(), theme::TEXT_SECONDARY);
            p.text(Pos2::new(x + half + 12.0, y + 8.0), Align2::CENTER_CENTER, "\u{2192}", theme::font_body(), theme::TEXT_TERTIARY);
            let new_s = elide(&p, new, &theme::font_body(), half);
            p.text(
                Pos2::new(x + half + 24.0, y + 8.0),
                Align2::LEFT_CENTER,
                new_s,
                theme::font_body(),
                if old == new { theme::TEXT_SECONDARY } else { theme::TEXT },
            );
            y += 24.0;
        }
        if more > 0 {
            p.text(Pos2::new(x, y + 8.0), Align2::LEFT_CENTER, format!("and {more} more"), theme::font_body(), theme::TEXT_TERTIARY);
        }
        let ok = Rect::from_min_size(Pos2::new(rect.right() - PAD - 88.0, rect.bottom() - PAD - 32.0), Vec2::new(88.0, 32.0));
        let cancel = ok.translate(Vec2::new(-96.0, 0.0));
        close |= crate::panels::inspect::small_button(ui, cancel, "bulk-cancel", "Cancel");
        let r = ui.interact(ok, Id::new("bulk-ok"), Sense::click());
        widgets::record(ui, "bulk:ok", ok);
        p.rect_filled(ok, theme::cr(theme::RADIUS_MEDIUM), if r.hovered() { theme::BG_BRAND_HOVER } else { theme::BG_BRAND });
        p.text(ok.center(), Align2::CENTER_CENTER, tr("Rename"), theme::font_body_strong(), theme::TEXT);
        apply |= r.clicked();
    });
    if apply {
        app.apply_bulk_rename(&b);
    } else if !close {
        app.ui.bulk_rename = Some(b);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn patterns_number_and_keep_names() {
        assert_eq!(new_name("Card", "", "$& $n", 0, 3, 1), "Card 1");
        assert_eq!(new_name("Card", "", "Item $nn", 8, 12, 1), "Item 09");
        assert_eq!(new_name("Card", "", "Item $N", 0, 3, 1), "Item 3");
        assert_eq!(new_name("Card", "", "$5 $", 0, 1, 1), "$5 $");
        assert_eq!(new_name("日本", "", "$&-$n", 1, 2, 0), "日本-1");
    }

    #[test]
    fn find_replaces_only_the_matches() {
        assert_eq!(new_name("icon/home", "icon", "glyph", 0, 1, 1), "glyph/home");
        assert_eq!(new_name("photo", "icon", "glyph", 0, 1, 1), "photo");
        assert_eq!(new_name("a b a", "a", "$&$n", 4, 9, 1), "a5 b a5");
    }

    #[test]
    fn a_name_never_becomes_empty() {
        assert_eq!(new_name("Card", "", "  ", 0, 1, 1), "Card");
        assert_eq!(new_name("Card", "Card", "", 0, 1, 1), "Card");
        assert_eq!(new_name("Card x", " x", "", 0, 1, 1), "Card");
    }
}
