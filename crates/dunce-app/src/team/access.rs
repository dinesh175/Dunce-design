//! What someone may do with the open team file: the bar above the toolbar for whoever may not edit
//! it, and the owner's cards for people who ask to.

use super::App;
use crate::collab::link::Closed;
use crate::comments::ui::{button, button_width};
use crate::i18n::{tr, trf};
use crate::icons::{self, Icon};
use crate::{theme, widgets};
use dunce_collab::Role;
use dunce_server::team::ToTeam;
use egui::{Align2, Color32, Context, Id, Order, Pos2, Rect, Sense, Stroke, StrokeKind, Ui, Vec2};

const BAR_H: f32 = 40.0;
const BAR_GAP: f32 = 11.0;
const BAR_BG: Color32 = Color32::from_rgb(0x3D, 0x44, 0x60);
/// Requests shown at once.
const CARDS: usize = 4;

/// Draws the bar when the open file is a team file that cannot be edited. Returns whether it is one.
pub fn bar(app: &mut App, ui: &mut Ui, canvas: Rect) -> bool {
    let removed = app.collab.removed();
    let Some(g) = app.collab.guest.as_ref().filter(|g| g.team) else { return false };
    if !(removed || g.role == Role::Viewer && g.live()) {
        return false;
    }
    if g.banner_hidden {
        return true;
    }
    let toolbar = app.collab.toolbar.unwrap_or(Rect::from_center_size(canvas.center_bottom() - Vec2::new(0.0, 36.0), Vec2::new(520.0, 48.0)));
    let w = toolbar.width().max(460.0).min(canvas.width() - 16.0);
    let r = Rect::from_min_size(Pos2::new(toolbar.center().x - w / 2.0, toolbar.top() - BAR_GAP - BAR_H), Vec2::new(w, BAR_H));
    ui.interact(r, ui.id().with("access-block"), Sense::click_and_drag());
    let p = ui.painter().clone();
    widgets::elevation_shadow(&p, r, theme::RADIUS_LARGE);
    p.rect_filled(r, theme::cr(theme::RADIUS_LARGE), BAR_BG);
    p.rect_stroke(r.shrink(0.5), theme::cr(theme::RADIUS_LARGE), Stroke::new(1.0, theme::INNER_HIGHLIGHT), StrokeKind::Inside);
    widgets::record(ui, "access-bar", r);
    let cy = r.center().y;
    icons::paint(&p, if removed { Icon::Lock } else { Icon::Eye }, Pos2::new(r.left() + 20.0, cy), 16.0, theme::TEXT_BRAND);

    let close = Rect::from_center_size(Pos2::new(r.right() - 20.0, cy), Vec2::splat(24.0));
    let hide = widgets::icon_button(ui, close, "access-close", Icon::Close, false, tr("Close")).clicked();
    widgets::record(ui, "access-close", close);

    let me = app.team.me.as_ref().map(|m| m.id.clone());
    let file = app.team.current.clone().and_then(|id| app.team.files.iter().find(|f| f.id == id)).cloned();
    let asked = file.as_ref().is_some_and(|f| me.as_ref().is_some_and(|me| f.asks.contains(me)));
    let (text, action) = match (removed, asked) {
        (true, _) => ("You no longer have access to this file.", "Back to files"),
        (_, true) => ("You asked to edit. The owner has to allow it.", "Asked"),
        _ => ("You can only view this file.", "Ask to edit"),
    };
    let can = removed || !asked && file.is_some() && app.team.online();
    let bw = button_width(&p, action);
    let b = Rect::from_min_size(Pos2::new(close.left() - 8.0 - bw, cy - 12.0), Vec2::new(bw, 24.0));
    let clicked = button(ui, b, "access-action", action, true, can).clicked() && can;
    widgets::record(ui, "access-action", b);
    let shown = widgets::elide(&p, tr(text), &theme::font_body_strong(), b.left() - r.left() - 48.0);
    p.text(Pos2::new(r.left() + 40.0, cy), Align2::LEFT_CENTER, shown, theme::font_body_strong(), theme::TEXT_BRAND);

    if hide {
        if let Some(g) = app.collab.guest.as_mut() {
            g.banner_hidden = true;
        }
    }
    if clicked && removed {
        app.go_home();
    } else if let (true, Some(f)) = (clicked, file) {
        app.team.tell(&ToTeam::AskToEdit { file: f.id });
        app.show_toast("The owner was asked to let you edit", false);
    }
    true
}

/// Everyone waiting for the owner's answer, at the top right of the window.
pub fn requests(app: &mut App, ctx: &Context) {
    if !app.team.owner() || !app.team.online() {
        return;
    }
    let asks: Vec<(String, String, String)> = app
        .team
        .files
        .iter()
        .flat_map(|f| f.asks.iter().map(move |who| (f, who)))
        .filter_map(|(f, who)| {
            let m = app.team.people.iter().find(|m| &m.id == who)?;
            // someone with the whole team gets to edit all of it
            let text = if m.guest { trf("{} asks to edit {}", &[&m.name, &f.name]) } else { trf("{} asks to edit the team's files", &[&m.name]) };
            Some((f.id.clone(), m.id.clone(), text))
        })
        .collect();
    let screen = ctx.content_rect();
    let mut answer = None;
    for (i, (file, person, text)) in asks.into_iter().take(CARDS).enumerate() {
        let size = Vec2::new(400.0_f32.min(screen.width() - 32.0), 48.0);
        let r = Rect::from_min_size(Pos2::new(screen.right() - size.x - 16.0, screen.top() + 104.0 + i as f32 * 56.0), size);
        egui::Area::new(Id::new(("team-ask", &file, &person))).order(Order::Tooltip).fixed_pos(r.min).constrain(false).show(ctx, |ui| {
            ui.allocate_rect(r, Sense::click_and_drag());
            let p = ui.painter().clone();
            widgets::menu_panel(&p, r, theme::MENU_RADIUS);
            let cy = r.center().y;
            let (yes, no) = (button_width(&p, "Allow"), button_width(&p, "Refuse"));
            let a = Rect::from_min_size(Pos2::new(r.right() - 12.0 - yes, cy - 12.0), Vec2::new(yes, 24.0));
            let d = Rect::from_min_size(Pos2::new(a.left() - 6.0 - no, a.top()), Vec2::new(no, 24.0));
            for (rect, id, label, allow) in [(a, "team-allow", "Allow", true), (d, "team-refuse", "Refuse", false)] {
                if button(ui, rect, id, label, allow, true).clicked() {
                    answer = Some((file.clone(), person.clone(), allow));
                }
                widgets::record(ui, id, rect);
            }
            let shown = widgets::elide(&p, &text, &theme::font_body_strong(), d.left() - r.left() - 24.0);
            p.text(Pos2::new(r.left() + 16.0, cy), Align2::LEFT_CENTER, shown, theme::font_body_strong(), theme::TEXT);
        });
    }
    if let Some((file, person, allow)) = answer {
        app.team.tell(&ToTeam::AnswerAsk { file, person, allow });
    }
}

impl crate::collab::CollabState {
    /// The open team file was taken away from us.
    pub fn removed(&self) -> bool {
        self.guest.as_ref().is_some_and(|g| g.team && matches!(g.ended, Some(Closed::Kicked)))
    }
}
