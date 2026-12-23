//! The Team section of the home screen: starting a team, logging in, files and people.

use super::{App, Dialog, Home, Intent};
use crate::collab::ui::{label, paragraph, switch, text_field};
use crate::comments::ui::{button, button_width, segmented};
use crate::home::time::{edited, wall_ms};
use crate::home::Act;
use crate::i18n::tr;
use crate::icons::{self, Icon};
use crate::{theme, widgets};
use dunce_server::team::{ToTeam, MIN_PASSWORD};
use egui::{Align2, Color32, Id, Key, Painter, Pos2, Rect, Sense, Stroke, StrokeKind, Ui, Vec2};

const ROW: f32 = 44.0;
const FORM_W: f32 = 340.0;
const GREEN: Color32 = Color32::from_rgb(0x3D, 0xD6, 0x8C);

/// What the person asked for. Run by [`super::pump`], once the home screen is done drawing.
#[derive(Clone, Debug, PartialEq)]
pub enum Do {
    Start,
    SignIn,
    NewFile,
    Open(String),
    Rename(String, String),
    RemoveFile(String, String),
    Invite(bool),
    /// The open file goes into the team.
    ShareOpen,
    SetViewOnly(String, bool),
    RemovePerson(String, String),
    /// The owner turns the team off, anyone else signs out.
    Leave,
}

pub fn run(app: &mut App, what: Do) {
    let danger = |app: &mut App, intent, title: String, body: &[&str], ok| {
        let mut d = Dialog::confirm(intent, &title, body, ok);
        d.danger = true;
        app.dialog = Some(d);
    };
    match what {
        Do::Start => {
            let team = app.team.forms.team.trim().to_string();
            let owner = app.author();
            app.team.start_server(if team.is_empty() { format!("{owner}'s team") } else { team }, owner);
        }
        Do::SignIn => app.team_sign_in(),
        Do::NewFile => app.new_team_file(),
        Do::Open(id) => app.open_team_file(&id),
        Do::Rename(id, name) => app.dialog = Some(Dialog::prompt(Intent::TeamRenameFile(id), "Rename file", &name, "Rename")),
        Do::RemoveFile(id, name) => danger(
            app,
            Intent::TeamRemoveFile(id),
            format!("Remove {name} from the team?"),
            &["Nobody will be able to open it any more. A copy stays in the team's folder on this computer."],
            "Remove",
        ),
        Do::ShareOpen => app.share_open_file(),
        Do::Invite(view_only) => app.team.tell(&ToTeam::Invite { view_only }),
        Do::SetViewOnly(person, view_only) => app.team.tell(&ToTeam::SetViewOnly { person, view_only }),
        Do::RemovePerson(id, name) => danger(
            app,
            Intent::TeamRemovePerson(id),
            format!("Remove {name} from the team?"),
            &["They are disconnected at once and can no longer log in. Files they worked on stay."],
            "Remove",
        ),
        Do::Leave if app.team.owner() => danger(
            app,
            Intent::TeamOff,
            "Turn the team off?".into(),
            &["Everyone is disconnected until you turn it on again. Files and accounts are kept."],
            "Turn off",
        ),
        Do::Leave => danger(
            app,
            Intent::TeamSignOut,
            "Log out of the team?".into(),
            &["You can log in again with the team's link, your name and your password."],
            "Log out",
        ),
    }
}

/// Draws the section in `rect`.
pub fn show(app: &mut App, h: &mut Home, ui: &mut Ui, rect: Rect, _acts: &mut Vec<Act>) {
    let before = app.team.todo.len();
    if app.team.account.is_some() {
        members(app, h, ui, rect);
    } else {
        forms(app, ui, rect);
    }
    if app.team.todo.len() > before {
        ui.ctx().request_repaint();
    }
}

fn title(p: &Painter, rect: Rect, text: &str, room: f32) -> Rect {
    let head = Rect::from_min_size(rect.min, Vec2::new(rect.width(), theme::HOME_HEADER_H));
    let font = theme::font_title();
    let shown = widgets::elide(p, text, &font, (head.width() - theme::HOME_PAD * 2.0 - room).max(80.0));
    p.text(Pos2::new(head.left() + theme::HOME_PAD, head.center().y), Align2::LEFT_CENTER, shown, font, theme::TEXT);
    head
}

// ---------------------------------------------------------------- not in a team

fn forms(app: &mut App, ui: &mut Ui, rect: Rect) {
    let p = ui.painter().clone();
    let head = title(&p, rect, tr("Team"), 0.0);
    widgets::hline(&p, rect.left(), rect.right(), head.bottom(), theme::BORDER);
    let starting = app.team.starting.is_some();
    let signing = app.team.lobby.is_some();
    let busy = starting || signing;
    let had = app.team.server_dir().is_some_and(|d| dunce_server::team::exists(&d));
    let x0 = rect.left() + theme::HOME_PAD;
    let two = rect.width() > (FORM_W + theme::HOME_PAD) * 2.0 + 24.0;
    let top = head.bottom() + 24.0;
    if app.team.forms.name.is_empty() && !ui.memory(|m| m.has_focus(Id::new("team-name"))) {
        app.team.forms.name = app.author();
    }

    // ---- be the server
    let mut y = top;
    p.text(Pos2::new(x0, y + 10.0), Align2::LEFT_CENTER, tr("Start a team on this computer"), theme::font_large_strong(), theme::TEXT);
    y += 32.0;
    let text = "This computer becomes the server. Invite people with a link: they choose a password once, and after that your team's files are simply there for them. It works while Dunce Design is open here.";
    paragraph(&p, x0, &mut y, FORM_W, tr(text));
    if !had {
        label(&p, x0, y, tr("Team name"));
        let r = Rect::from_min_size(Pos2::new(x0, y + 20.0), Vec2::new(FORM_W, 32.0));
        text_field(ui, r, Id::new("team-new"), &mut app.team.forms.team, tr("For example Studio"), false);
        widgets::record(ui, "team-new", r);
        y += 64.0;
    }
    let text = match (starting, had) {
        (true, _) => "Starting\u{2026}",
        (_, true) => "Turn the team on",
        _ => "Start the team",
    };
    if form_button(ui, &p, Pos2::new(x0, y), "team-start", tr(text), !busy) {
        app.team.todo.push(Do::Start);
    }
    y += 32.0;

    // ---- log in to someone else's
    let (x1, mut y) = if two { (x0 + FORM_W + theme::HOME_PAD + 24.0, top) } else { (x0, y + 32.0) };
    p.text(Pos2::new(x1, y + 10.0), Align2::LEFT_CENTER, tr("Log in to a team"), theme::font_large_strong(), theme::TEXT);
    y += 32.0;
    paragraph(&p, x1, &mut y, FORM_W, tr("Paste the link you were sent. The first time, choose the name and password you will use from now on."));
    let f = &mut app.team.forms;
    let hint = crate::i18n::trf("At least {} characters", &[&MIN_PASSWORD.to_string()]);
    for (id, name, text, hint, secret) in [
        ("team-link", "Team link", &mut f.link, "dunce://team/\u{2026}", false),
        ("team-name", "Your name", &mut f.name, tr("Shown next to your cursor"), false),
        ("team-password", "Password", &mut f.password, hint.as_str(), true),
    ] {
        label(&p, x1, y, tr(name));
        let r = Rect::from_min_size(Pos2::new(x1, y + 20.0), Vec2::new(FORM_W, 32.0));
        text_field(ui, r, Id::new(id), text, hint, secret);
        widgets::record(ui, id, r);
        y += 64.0;
    }
    let ready = !busy && !f.link.trim().is_empty() && !f.name.trim().is_empty() && !f.password.is_empty();
    let enter = ui.input(|i| i.key_pressed(Key::Enter)) && !f.password.is_empty() && app.dialog.is_none();
    if form_button(ui, &p, Pos2::new(x1, y), "team-login", tr(if signing { "Connecting\u{2026}" } else { "Log in" }), ready) || (enter && ready) {
        app.team.todo.push(Do::SignIn);
    }
    y += 44.0;
    if let Some(e) = &app.team.forms.error {
        let g = p.layout(e.clone(), theme::font_body(), theme::DANGER, FORM_W);
        p.galley(Pos2::new(x1, y), g, theme::DANGER);
    }
}

fn form_button(ui: &mut Ui, p: &Painter, at: Pos2, id: &str, text: &str, enabled: bool) -> bool {
    let r = Rect::from_min_size(at, Vec2::new(button_width(p, text) + 16.0, 32.0));
    let clicked = button(ui, r, id, text, true, enabled).clicked();
    widgets::record(ui, id, r);
    clicked && enabled
}

// ---------------------------------------------------------------- in a team

/// A button ending at `right`, which moves to its left edge.
fn head_button(ui: &mut Ui, right: &mut f32, cy: f32, id: &str, text: &str, primary: bool, enabled: bool) -> bool {
    let p = ui.painter().clone();
    let w = button_width(&p, text) + 8.0;
    let r = Rect::from_min_size(Pos2::new(*right - w, cy - 16.0), Vec2::new(w, 32.0));
    let clicked = button(ui, r, id, text, primary, enabled).clicked();
    if !primary {
        p.rect_stroke(r, theme::cr(theme::RADIUS_MEDIUM), Stroke::new(1.0, theme::BORDER), StrokeKind::Inside);
    }
    widgets::record(ui, id, r);
    *right = r.left() - 8.0;
    clicked && enabled
}

fn members(app: &mut App, h: &mut Home, ui: &mut Ui, rect: Rect) {
    let p = ui.painter().clone();
    let (owner, online, can_edit) = (app.team.owner(), app.team.online(), app.team.can_add());
    let mut todo = vec![];
    let name = if app.team.team.is_empty() { tr("Team").to_string() } else { app.team.team.clone() };
    let head = title(&p, rect, &name, 400.0);
    let mut right = rect.right() - theme::HOME_PAD;
    if can_edit && head_button(ui, &mut right, head.center().y, "team-new-file", tr("New team file"), true, true) {
        todo.push(Do::NewFile);
    }
    if owner && head_button(ui, &mut right, head.center().y, "team-invite", tr("Invite people"), !can_edit, online) {
        todo.push(Do::Invite(app.team.forms.invite_view_only));
    }
    if head_button(ui, &mut right, head.center().y, "team-leave", tr(if owner { "Turn off" } else { "Log out" }), false, true) {
        todo.push(Do::Leave);
    }

    // ---- how it is going
    let y = head.bottom() + 10.0;
    let status = match (&app.team.offline, online) {
        (Some(why), _) => why.as_str(),
        (None, false) => "Connecting\u{2026}",
        _ if app.collab.joining.as_ref().is_some_and(|j| j.team) => "Opening the file\u{2026}",
        _ if owner => "This computer is the server. Keep Dunce Design open and the computer awake while people work.",
        _ => "Connected",
    };
    let x0 = rect.left() + theme::HOME_PAD;
    p.circle_filled(Pos2::new(x0 + 4.0, y), 4.0, if online { GREEN } else { theme::ICON_TERTIARY });
    let shown = widgets::elide(&p, &crate::i18n::tr_text(status), &theme::font_body(), rect.width() - theme::HOME_PAD * 2.0 - 16.0);
    p.text(Pos2::new(x0 + 16.0, y), Align2::LEFT_CENTER, shown, theme::font_body(), theme::TEXT_SECONDARY);
    let top = y + 20.0;
    widgets::hline(&p, rect.left(), rect.right(), top, theme::BORDER);

    // ---- invite, files, people
    let content = Rect::from_min_max(Pos2::new(rect.left(), top + 1.0), rect.max);
    let invite_h = if app.team.invite.is_some() { 148.0 } else { 0.0 };
    let files = app.team.files.clone();
    let people = app.team.people.clone();
    let content_h = 24.0 + invite_h + 36.0 + files.len().max(1) as f32 * ROW + 24.0 + 36.0 + people.len() as f32 * ROW + 24.0;
    crate::panels::wheel_scroll(ui, content, &mut h.scroll, content_h);
    let scroll = h.scroll;
    let w = content.width() - theme::HOME_PAD * 2.0;
    crate::panels::clipped(ui, content, |ui| {
        let p = ui.painter().clone();
        let mut y = content.top() + 24.0 - scroll;
        if app.team.invite.is_some() {
            invite(app, ui, &p, Rect::from_min_size(Pos2::new(x0, y), Vec2::new(w, invite_h - 20.0)), &mut todo);
            y += invite_h;
        }
        heading(&p, x0, &mut y, tr("Files"));
        if files.is_empty() {
            let text = if online { "No files yet. Make a new team file, or right-click one of your files and choose Share with team." } else { "" };
            p.text(Pos2::new(x0, y + ROW / 2.0), Align2::LEFT_CENTER, tr(text), theme::font_body(), theme::TEXT_TERTIARY);
            y += ROW;
        }
        for f in &files {
            let r = Rect::from_min_size(Pos2::new(x0, y), Vec2::new(w, ROW));
            y += ROW;
            let resp = ui.interact(r, Id::new(("team-file", &f.id)), Sense::click());
            let over = ui.rect_contains_pointer(r);
            if over {
                p.rect_filled(r.expand2(Vec2::new(8.0, 0.0)), theme::cr(theme::RADIUS_MEDIUM), theme::BG_HOVER);
            }
            icons::paint(&p, if f.kind == "Board" { Icon::Sticky } else { Icon::File }, Pos2::new(r.left() + 10.0, r.center().y), 16.0, theme::ICON_SECONDARY);
            p.text(
                Pos2::new(r.left() + 32.0, r.center().y),
                Align2::LEFT_CENTER,
                widgets::elide(&p, &f.name, &theme::font_body_strong(), w * 0.4),
                theme::font_body_strong(),
                theme::TEXT,
            );
            widgets::record(ui, &format!("team-file-{}", f.name), r);
            let mut bx = r.right();
            let mut on_button = false;
            for (icon, tip, act, allowed) in [
                (Icon::Trash, "Remove from the team", Do::RemoveFile(f.id.clone(), f.name.clone()), owner && online),
                (Icon::Pencil, "Rename", Do::Rename(f.id.clone(), f.name.clone()), can_edit),
            ] {
                if allowed {
                    let b = Rect::from_center_size(Pos2::new(bx - 14.0, r.center().y), Vec2::splat(28.0));
                    bx -= 32.0;
                    let resp = widgets::icon_button(ui, b, ("team-file-button", tip, &f.id), icon, false, tr(tip));
                    on_button |= resp.hovered();
                    widgets::record(ui, &format!("team-{icon:?}-{}", f.name).to_lowercase(), b);
                    if resp.clicked() {
                        todo.push(act);
                    }
                }
            }
            let info = if f.here.is_empty() { edited(wall_ms(), f.modified) } else { format!("{} {}", tr("Open now:"), f.here.join(", ")) };
            let col = if f.here.is_empty() { theme::TEXT_SECONDARY } else { GREEN };
            let ix = r.left() + 48.0 + w * 0.4;
            p.text(Pos2::new(ix, r.center().y), Align2::LEFT_CENTER, widgets::elide(&p, &info, &theme::font_body(), bx - ix - 8.0), theme::font_body(), col);
            if resp.clicked() && !on_button && online {
                todo.push(Do::Open(f.id.clone()));
            }
        }
        y += 24.0;
        heading(&p, x0, &mut y, tr("People"));
        let me = app.team.me.as_ref().map(|m| m.id.clone());
        for m in &people {
            let r = Rect::from_min_size(Pos2::new(x0, y), Vec2::new(w, ROW));
            y += ROW;
            p.circle_filled(Pos2::new(r.left() + 10.0, r.center().y), 4.0, if m.online { GREEN } else { theme::BG_TERTIARY });
            let mut text = m.name.clone();
            if me.as_ref() == Some(&m.id) {
                text = format!("{text} ({})", tr("you"));
            }
            p.text(
                Pos2::new(r.left() + 32.0, r.center().y),
                Align2::LEFT_CENTER,
                widgets::elide(&p, &text, &theme::font_body_strong(), w * 0.4),
                theme::font_body_strong(),
                theme::TEXT,
            );
            let ix = r.left() + 48.0 + w * 0.4;
            let manage = owner && online && !m.owner;
            let what = if m.owner {
                "Owner"
            } else if manage {
                "Can edit"
            } else if m.view_only {
                "View only"
            } else {
                "Can edit"
            };
            let tw = widgets::text_width(&p, tr(what), &theme::font_body());
            p.text(Pos2::new(ix, r.center().y), Align2::LEFT_CENTER, tr(what), theme::font_body(), theme::TEXT_SECONDARY);
            if manage {
                let s = Rect::from_min_size(Pos2::new(ix + tw + 10.0, r.center().y - 8.0), Vec2::new(32.0, 16.0));
                if switch(ui, s, &format!("team-edit-{}", m.id), !m.view_only) {
                    todo.push(Do::SetViewOnly(m.id.clone(), !m.view_only));
                }
                widgets::record(ui, &format!("team-edit-{}", m.name), s);
                let mut right = r.right();
                if head_button(ui, &mut right, r.center().y, &format!("team-remove-{}", m.name), tr("Remove"), false, true) {
                    todo.push(Do::RemovePerson(m.id.clone(), m.name.clone()));
                }
            }
        }
    });
    crate::panels::scrollbar(ui, content, scroll, content_h);
    app.team.todo.append(&mut todo);
}

fn heading(p: &Painter, x: f32, y: &mut f32, text: &str) {
    p.text(Pos2::new(x, *y + 12.0), Align2::LEFT_CENTER, text, theme::font_body_strong(), theme::TEXT_SECONDARY);
    *y += 36.0;
}

/// The Share popover of the editor.
pub fn share_body(app: &mut App, ui: &mut Ui, p: &Painter, x0: f32, w: f32, y: &mut f32) {
    let wide = |y: &mut f32| {
        let r = Rect::from_min_size(Pos2::new(x0, *y), Vec2::new(w, 32.0));
        *y += 40.0;
        r
    };
    let none = app.team.account.is_none();
    if !app.collab.team_file() {
        let busy = app.team.starting.is_some() || app.team.to_share.is_some() || app.team.open_created;
        let (text, can) = if none {
            ("Work on this file together. Your computer becomes the server of your team, and people you invite log in once and see the team's files. It works while Dunce Design is open here.", true)
        } else if app.team.can_add() {
            ("Put this file in your team. Everyone there sees it in their list and can work in it with you.", true)
        } else if app.team.online() {
            ("You can view this team's files but not add any. Ask the owner to let you edit.", false)
        } else {
            ("The team cannot be reached right now.", false)
        };
        paragraph(p, x0, y, w, tr(text));
        let label = match (busy, none) {
            (true, _) => "Sharing\u{2026}",
            (_, true) => "Start a team and share",
            _ => "Share with team",
        };
        let r = wide(y);
        if button(ui, r, "share-team", tr(label), true, can && !busy).clicked() && can && !busy {
            app.team.todo.push(Do::ShareOpen);
            ui.ctx().request_repaint();
        }
        widgets::record(ui, "share-team", r);
        if let Some(e) = &app.team.forms.error {
            let g = p.layout(e.clone(), theme::font_small(), theme::DANGER, w);
            let h = g.size().y;
            p.galley(Pos2::new(x0, *y), g, theme::DANGER);
            *y += h + 8.0;
        }
        return;
    }
    paragraph(p, x0, y, w, &crate::i18n::trf("Everyone in {} can open this file.", &[&app.team.team]));
    let names: Vec<&str> = app.team.people.iter().map(|m| m.name.as_str()).collect();
    paragraph(p, x0, y, w, &names.join(", "));
    if !app.team.owner() {
        paragraph(p, x0, y, w, tr("The owner of the team invites people."));
        return;
    }
    label(p, x0, *y, tr("Invite someone who can"));
    *y += 20.0;
    let seg = Rect::from_min_size(Pos2::new(x0, *y), Vec2::new(w, 28.0));
    let was = app.team.forms.invite_view_only;
    let mut again = false;
    if let Some(i) = segmented(ui, seg, "share-access", &[tr("Edit"), tr("View only")], usize::from(was)) {
        again = (i == 1) != was && app.team.invite.is_some();
        app.team.forms.invite_view_only = i == 1;
    }
    widgets::record(ui, "share-access", seg);
    *y += 36.0;
    if let Some(link) = app.team.invite.clone() {
        let r = wide(y);
        if button(ui, r, "share-copy", tr("Copy invite link"), true, true).clicked() {
            ui.ctx().copy_text(link);
            app.show_toast("Link copied", false);
        }
        widgets::record(ui, "share-copy", r);
        paragraph(p, x0, y, w, tr("This link is for one person. Make a new one for the next."));
    }
    let r = wide(y);
    let (text, primary) = if app.team.invite.is_some() { ("New link for another person", false) } else { ("Create invite link", true) };
    let online = app.team.online();
    if (button(ui, r, "share-invite", tr(text), primary, online).clicked() || again) && online {
        app.team.todo.push(Do::Invite(app.team.forms.invite_view_only));
        ui.ctx().request_repaint();
    }
    widgets::record(ui, "share-invite", r);
}

/// The link to send to one person.
fn invite(app: &mut App, ui: &mut Ui, p: &Painter, r: Rect, todo: &mut Vec<Do>) {
    let Some(link) = app.team.invite.clone() else { return };
    p.rect_filled(r, theme::cr(theme::RADIUS_LARGE), theme::BG_SECONDARY);
    let (x, w) = (r.left() + 16.0, r.width() - 32.0);
    let mut y = r.top() + 14.0;
    paragraph(
        p,
        x,
        &mut y,
        w - 32.0,
        tr("Send this link to one person. They open it in Dunce Design, choose a password, and are in. Make a new link for the next person."),
    );
    let close = Rect::from_center_size(Pos2::new(r.right() - 20.0, r.top() + 20.0), Vec2::splat(24.0));
    let closed = widgets::icon_button(ui, close, "team-invite-close", Icon::Close, false, tr("Close")).clicked();
    y = r.top() + 44.0;
    let cw = button_width(p, tr("Copy link")) + 8.0;
    let field = Rect::from_min_size(Pos2::new(x, y), Vec2::new(w - cw - 8.0, 32.0));
    p.rect_filled(field, theme::cr(theme::RADIUS_MEDIUM), theme::BG);
    let shown = widgets::elide(p, &link, &theme::font_body(), field.width() - 20.0);
    p.text(field.left_center() + Vec2::new(10.0, 0.0), Align2::LEFT_CENTER, shown, theme::font_body(), theme::TEXT);
    widgets::record(ui, "team-invite-link", field);
    let copy = Rect::from_min_size(Pos2::new(field.right() + 8.0, y), Vec2::new(cw, 32.0));
    if button(ui, copy, "team-invite-copy", tr("Copy link"), true, true).clicked() {
        ui.ctx().copy_text(link);
        app.show_toast("Link copied", false);
    }
    widgets::record(ui, "team-invite-copy", copy);
    y += 32.0 + 10.0;
    p.text(Pos2::new(x, y + 14.0), Align2::LEFT_CENTER, tr("This person can"), theme::font_body(), theme::TEXT_SECONDARY);
    let sx = x + widgets::text_width(p, tr("This person can"), &theme::font_body()) + 12.0;
    let seg = Rect::from_min_size(Pos2::new(sx, y), Vec2::new(180.0, 28.0));
    let was = app.team.forms.invite_view_only;
    if let Some(i) = segmented(ui, seg, "team-invite-access", &[tr("Edit"), tr("View only")], usize::from(was)) {
        if (i == 1) != was {
            app.team.forms.invite_view_only = i == 1;
            todo.push(Do::Invite(i == 1));
        }
    }
    widgets::record(ui, "team-invite-access", seg);
    if closed {
        app.team.invite = None;
    }
}
