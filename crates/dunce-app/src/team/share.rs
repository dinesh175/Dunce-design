//! The Share dialog of the editor: Copy link, Invite and who has access, for the open file.
//!
//! Sharing a file that is not in the team yet puts it there first, starting the team if there is
//! none. What was asked for ([`Want`]) waits until the file is open there.

use super::{App, TeamState};
use crate::collab::presence::initial;
use crate::collab::ui::text_field;
use crate::comments::ui::{avatar_color, button, button_width};
use crate::i18n::{tr, trf};
use crate::icons::{self, Icon};
use crate::{theme, widgets};
use dunce_server::team::{Access, FileInfo, Grant, LinkView, Person, TeamLink, ToTeam};
use egui::{Align2, Color32, Context, FontId, Id, Key, Order, Painter, Pos2, Rect, Sense, Ui, Vec2};
use serde_json::{json, Value};
use std::path::Path;

const W: f32 = 480.0;
const PAD: f32 = 16.0;
const HEAD: f32 = 40.0;
const ROW: f32 = 36.0;
const GAP: f32 = 8.0;
const DOWNLOAD: &str = "https://github.com/dinesh175/Dunce-design/releases";

/// Waits for the file to be in the team.
#[derive(Clone, Debug, PartialEq)]
pub enum Want {
    Copy(LinkView),
    Invite(Vec<String>),
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Page {
    #[default]
    Main,
    Anyone,
    People,
}

pub struct ShareState {
    page: Page,
    emails: String,
    error: Option<String>,
    pub(super) want: Option<Want>,
    /// What anyone with the link may do, chosen before the file is shared.
    anyone: Option<Access>,
    /// Still to be set on the file that was just shared; `true` once the server was told.
    pub(super) apply: Option<bool>,
    /// The link copied last.
    #[cfg(test)]
    pub copied: Option<String>,
    /// The mail written last.
    #[cfg(test)]
    pub mail: Option<String>,
}

impl Default for ShareState {
    fn default() -> Self {
        ShareState {
            page: Page::Main,
            emails: String::new(),
            error: None,
            want: None,
            anyone: Some(Access::Edit),
            apply: None,
            #[cfg(test)]
            copied: None,
            #[cfg(test)]
            mail: None,
        }
    }
}

/// Opening a file by its link.
pub struct Goto {
    pub link: TeamLink,
    /// The link's code was handed in for the account already signed in.
    pub redeemed: bool,
}

/// What a click in the dialog does, once it is drawn.
enum Do {
    Want(Want),
    Page(Page),
    Tell(ToTeam),
    Anyone(Option<Access>),
    CopyInvite(String),
    Close,
}

fn access_text(a: Option<Access>) -> &'static str {
    match a {
        Some(Access::Edit) => "can edit",
        Some(Access::View) => "can view",
        None => "no access",
    }
}

/// Splits what was typed into addresses.
fn emails(text: &str) -> Result<Vec<String>, String> {
    let mut out: Vec<String> = vec![];
    for e in text.split([',', ';', ' ', '\n', '\t']).filter(|e| !e.is_empty()) {
        let ok = e.split_once('@').is_some_and(|(a, b)| !a.is_empty() && b.contains('.') && !b.starts_with('.') && !b.ends_with('.') && !b.contains('@'));
        if !ok || e.chars().any(|c| c.is_control() || "<>\"'()?&/\\".contains(c)) {
            return Err(trf("{} is not an email address", &[e]));
        }
        if !out.iter().any(|o| o.eq_ignore_ascii_case(e)) {
            out.push(e.to_string());
        }
    }
    Ok(out)
}

fn encode(text: &str) -> String {
    text.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-._~@".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect()
}

impl TeamState {
    /// The team file open in the editor.
    fn file(&self, app_in_file: bool) -> Option<&FileInfo> {
        let id = self.current.as_ref().filter(|_| app_in_file)?;
        self.files.iter().find(|f| &f.id == id)
    }

    fn file_link(&self, f: &FileInfo, code: &str, view: LinkView) -> Option<String> {
        let ticket = self.server.as_ref().map(|s| s.ticket()).or_else(|| self.account.as_ref().map(|a| a.ticket.clone()))?;
        Some(TeamLink { ticket, code: Some(code.to_string()).filter(|c| !c.is_empty()), file: Some(f.id.clone()), view }.to_string())
    }
}

/// `.team/shared.json`: which team file a library file was copied to, and what it held then.
const SHARED: &str = "shared.json";

fn read_shared(dir: &Path) -> serde_json::Map<String, Value> {
    std::fs::read_to_string(dir.join(SHARED)).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
}

pub fn remember(dir: &Path, library_file: &str, hash: u64, team_file: &str) {
    let mut all = read_shared(dir);
    all.insert(library_file.into(), json!({ "file": team_file, "hash": hash.to_string() }));
    // forgetting this only means a second copy the next time
    let _ = std::fs::write(dir.join(SHARED), Value::Object(all).to_string());
}

pub fn shared_before(dir: &Path, library_file: &str, hash: u64) -> Option<String> {
    let e = read_shared(dir).remove(library_file)?;
    (e["hash"].as_str() == Some(&hash.to_string())).then(|| e["file"].as_str().map(str::to_string))?
}

/// Carries on with what was asked for in the dialog, and with opening a file by its link.
pub fn pump(app: &mut App, ctx: &Context) {
    open_link(app);
    if app.team.share.want.is_none() {
        return;
    }
    let inside = app.collab.team_file();
    if !inside {
        let t = &app.team;
        let coming = t.starting.is_some() || t.to_share.is_some() || t.open_created || app.collab.joining.as_ref().is_some_and(|j| j.team);
        if !coming {
            // it did not work out; the reason is in the dialog or in a message
            app.team.share.want = None;
            app.team.share.apply = None;
        }
        return;
    }
    let owner = app.team.owner();
    let Some(f) = app.team.file(inside).cloned() else { return };
    let anyone = app.team.share.anyone;
    if let Some(told) = app.team.share.apply {
        if owner && f.anyone != anyone {
            if !told {
                app.team.tell(&ToTeam::SetAnyone { file: f.id, access: anyone });
                app.team.share.apply = Some(true);
            }
            return;
        }
        app.team.share.apply = None;
    }
    match app.team.share.want.take() {
        Some(Want::Copy(view)) => {
            let Some(link) = app.team.file_link(&f, &f.code, view) else { return };
            copy(app, ctx, link);
            let note = if f.anyone.is_some() { "Link copied" } else { "Link copied. It only works for people who already have access" };
            app.show_toast(tr(note), false);
        }
        Some(Want::Invite(emails)) => app.team.tell(&ToTeam::InviteToFile { file: f.id, emails, access: Access::Edit }),
        None => {}
    }
}

fn copy(app: &mut App, ctx: &Context, link: String) {
    #[cfg(test)]
    {
        app.team.share.copied = Some(link.clone());
    }
    #[cfg(not(test))]
    let _ = &app;
    ctx.copy_text(link);
}

/// The server let `emails` in: writes the mail with the link, for the person to send.
pub fn invited(app: &mut App, file: &str, emails: &[String], code: &str) {
    let Some(f) = app.team.files.iter().find(|f| f.id == file).cloned() else { return };
    let Some(link) = app.team.file_link(&f, code, LinkView::Editor) else { return };
    let me = app.team.me.as_ref().map(|m| m.name.clone()).unwrap_or_default();
    let subject = trf("{} invited you to {}", &[&me, &f.name]);
    let steps = [
        trf("{} invited you to work on {} in Dunce Design.", &[&me, &f.name]),
        String::new(),
        format!("{} {DOWNLOAD}", tr("1. Install Dunce Design:")),
        format!("{} {link}", tr("2. Open this link:")),
        String::new(),
        tr("If the link does not open, copy it, open Dunce Design, choose Team and paste it under Log in to a team.").to_string(),
    ];
    let url =
        format!("mailto:{}?subject={}&body={}", emails.iter().map(|e| encode(e)).collect::<Vec<_>>().join(","), encode(&subject), encode(&steps.join("\r\n")));
    app.team.share.emails.clear();
    #[cfg(test)]
    let opened = {
        app.team.share.mail = Some(url);
        true
    };
    #[cfg(not(test))]
    let opened = crate::sysopen::that(url).is_ok();
    if opened {
        app.show_toast("The invitation is ready in your mail app. Press Send there", false);
    } else {
        if let Some(ctx) = &app.team.ctx {
            ctx.copy_text(link);
        }
        app.show_toast("Your mail app did not open. The invite link was copied, so you can send it yourself", true);
    }
}

fn open_link(app: &mut App) {
    if app.collab.team_file() && app.collab.joining.is_none() {
        match app.team.view.take() {
            Some(LinkView::Dev) if !app.is_board() && !app.is_deck() => app.ui.dev_mode = true,
            Some(LinkView::Prototype) => app.start_present(),
            _ => {}
        }
    }
    // the list of files comes together with the people
    if app.team.goto.is_none() || !app.team.online() || app.team.people.is_empty() {
        return;
    }
    let Some(mut g) = app.team.goto.take() else { return };
    let Some(file) = g.link.file.clone() else { return };
    if app.team.files.iter().any(|f| f.id == file) {
        app.open_team_file(&file);
        app.team.view = Some(g.link.view);
    } else if g.redeemed {
        app.team.goto = Some(g);
    } else if let Some(code) = g.link.code.clone() {
        app.team.tell(&ToTeam::Redeem { code });
        g.redeemed = true;
        app.team.goto = Some(g);
    } else {
        app.show_toast("You do not have access to this file. Ask for an invite", true);
    }
}

// ---------------------------------------------------------------- the dialog

/// Draws the dialog while Share is open.
pub fn dialog(app: &mut App, ctx: &Context) {
    let inside = app.collab.team_file();
    let file = app.team.file(inside).cloned();
    let owner = app.team.owner() || app.team.account.is_none();
    let online = app.team.online();
    if app.team.share.page != Page::Main && (app.team.share.page == Page::People && file.is_none() || !owner) {
        app.team.share.page = Page::Main;
    }
    let screen = ctx.content_rect();
    let hid = Id::new("share-heights");
    let (h1, h2) = ctx.data(|d| d.get_temp::<(f32, f32)>(hid)).unwrap_or((260.0, 88.0));
    let w = W.min(screen.width() - 32.0);
    let total = h1 + if h2 > 0.0 { GAP + h2 } else { 0.0 };
    let top = (screen.top() + (screen.height() - total) * 0.3).max(screen.top() + 16.0).round();
    let first = Rect::from_min_size(Pos2::new((screen.center().x - w / 2.0).round(), top), Vec2::new(w, h1));
    let second = Rect::from_min_size(Pos2::new(first.left(), first.bottom() + GAP), Vec2::new(w, h2));
    let mut todo = vec![];
    let mut used = (h1, h2);
    egui::Area::new(Id::new("share-dialog")).order(Order::Foreground).fixed_pos(screen.min).interactable(true).show(ctx, |ui| {
        let scrim = ui.allocate_rect(screen, Sense::click_and_drag());
        let p = ui.painter().clone();
        p.rect_filled(screen, 0.0, Color32::from_black_alpha(110));
        if scrim.clicked() && scrim.interact_pointer_pos().is_some_and(|at| !(first.contains(at) || h2 > 0.0 && second.contains(at))) {
            todo.push(Do::Close);
        }
        widgets::menu_panel(&p, first, theme::MENU_RADIUS);
        let mut d = Draw { ui, p, x: first.left(), w, y: first.top() };
        match app.team.share.page {
            Page::Main => main_page(app, &mut d, file.as_ref(), owner, online, &mut todo),
            Page::Anyone => anyone_page(app, &mut d, file.as_ref(), &mut todo),
            Page::People => people_page(app, &mut d, file.as_ref(), &mut todo),
        }
        used.0 = d.y - first.top();
        widgets::record(d.ui, "share-dialog", first);
        used.1 = 0.0;
        if app.team.share.page == Page::Main {
            if h2 > 0.0 {
                widgets::menu_panel(&d.p, second, theme::MENU_RADIUS);
            }
            d.y = second.top() + 8.0;
            let ready = can_copy(app, file.as_ref());
            let board = app.is_board();
            if !board && !app.is_deck() && d.row("share-dev", Icon::Dev, tr("Copy Dev Mode link"), None, ready, false) {
                todo.push(Do::Want(Want::Copy(LinkView::Dev)));
            }
            if !board && d.row("share-proto", Icon::Play, tr("Copy prototype link"), None, ready, false) {
                todo.push(Do::Want(Want::Copy(LinkView::Prototype)));
            }
            used.1 = if board { 0.0 } else { d.y + 8.0 - second.top() };
        }
    });
    if used != (h1, h2) {
        ctx.data_mut(|d| d.insert_temp(hid, used));
        ctx.request_repaint();
    }
    if app.dialog.is_none() && ctx.input(|i| i.key_pressed(Key::Escape)) {
        todo.push(if app.team.share.page == Page::Main { Do::Close } else { Do::Page(Page::Main) });
    }
    for what in todo {
        run(app, ctx, what, file.as_ref());
        ctx.request_repaint();
    }
}

fn run(app: &mut App, ctx: &Context, what: Do, file: Option<&FileInfo>) {
    match what {
        Do::Close => {
            app.collab.share.open = false;
            let s = &mut app.team.share;
            s.page = Page::Main;
            s.error = None;
        }
        Do::Page(p) => app.team.share.page = p,
        Do::Tell(m) => app.team.tell(&m),
        Do::Anyone(a) => {
            app.team.share.anyone = a;
            app.team.share.page = Page::Main;
            if let Some(f) = file {
                app.team.tell(&ToTeam::SetAnyone { file: f.id.clone(), access: a });
            }
        }
        Do::CopyInvite(code) => {
            if let Some(link) = file.and_then(|f| app.team.file_link(f, &code, LinkView::Editor)) {
                copy(app, ctx, link);
                app.show_toast("Link copied", false);
            }
        }
        Do::Want(want) => {
            app.team.share.error = None;
            app.team.share.want = Some(want);
            if file.is_none() && !app.collab.team_file() {
                app.team.share.apply = Some(false);
                app.share_open_file();
            }
        }
    }
}

/// The link can be made: the file is in the team or can go there.
fn can_copy(app: &App, file: Option<&FileInfo>) -> bool {
    app.team.share.want.is_none() && if file.is_some() { app.team.online() } else { app.team.account.is_none() || app.team.can_add() }
}

/// A pen moving down one of the panels.
struct Draw<'a> {
    ui: &'a mut Ui,
    p: Painter,
    x: f32,
    w: f32,
    y: f32,
}

impl Draw<'_> {
    fn text(&self, x: f32, y: f32, s: &str, font: FontId, col: Color32) {
        self.p.text(Pos2::new(x, y), Align2::LEFT_CENTER, s, font, col);
    }

    fn note(&mut self, s: &str, col: Color32) {
        let g = self.p.layout(s.to_string(), theme::font_small(), col, self.w - PAD * 2.0);
        let h = g.size().y;
        self.p.galley(Pos2::new(self.x + PAD, self.y), g, col);
        self.y += h + 10.0;
    }

    /// Title, close button and a line. Returns the middle of the header.
    fn head(&mut self, title: &str, back: bool, todo: &mut Vec<Do>) -> f32 {
        let cy = self.y + HEAD / 2.0;
        let mut x = self.x + PAD;
        if back {
            let r = Rect::from_center_size(Pos2::new(x + 6.0, cy), Vec2::splat(24.0));
            if widgets::icon_button(self.ui, r, "share-back", Icon::ChevronLeft, false, tr("Back")).clicked() {
                todo.push(Do::Page(Page::Main));
            }
            widgets::record(self.ui, "share-back", r);
            x += 26.0;
        }
        self.text(x, cy, title, theme::font_body_strong(), theme::TEXT);
        let r = Rect::from_center_size(Pos2::new(self.x + self.w - PAD - 4.0, cy), Vec2::splat(24.0));
        if widgets::icon_button(self.ui, r, "share-close", Icon::Close, false, tr("Close")).clicked() {
            todo.push(Do::Close);
        }
        widgets::record(self.ui, "share-close", r);
        self.y += HEAD;
        widgets::hline(&self.p, self.x, self.x + self.w, self.y, theme::BORDER);
        cy
    }

    /// One line with an icon, and what is on the right of it. Returns whether it was clicked.
    fn row(&mut self, id: &str, icon: Icon, text: &str, right: Option<&str>, enabled: bool, chevron: bool) -> bool {
        let r = Rect::from_min_size(Pos2::new(self.x, self.y), Vec2::new(self.w, ROW));
        self.y += ROW;
        let clickable = enabled && (chevron || right.is_none());
        let resp = self.ui.interact(r, Id::new(id), if clickable { Sense::click() } else { Sense::hover() });
        if clickable && resp.hovered() {
            self.p.rect_filled(r.shrink2(Vec2::new(6.0, 2.0)), theme::cr(theme::RADIUS_MEDIUM), theme::BG_MENU_HOVER);
        }
        let (col, icon_col) = if enabled { (theme::TEXT, theme::ICON) } else { (theme::TEXT_SECONDARY, theme::ICON_SECONDARY) };
        icons::paint(&self.p, icon, Pos2::new(r.left() + PAD + 8.0, r.center().y), 16.0, icon_col);
        self.right(r, right, chevron);
        let shown = widgets::elide(&self.p, text, &theme::font_body(), self.w * 0.65);
        self.text(r.left() + PAD + 28.0, r.center().y, &shown, theme::font_body(), col);
        widgets::record(self.ui, id, r);
        clickable && resp.clicked()
    }

    fn right(&self, r: Rect, text: Option<&str>, chevron: bool) {
        let mut x = r.right() - PAD;
        if chevron {
            icons::paint(&self.p, Icon::ChevronRight, Pos2::new(x - 7.0, r.center().y), 12.0, theme::ICON);
            x -= 22.0;
        }
        if let Some(t) = text {
            self.p.text(Pos2::new(x, r.center().y), Align2::RIGHT_CENTER, t, theme::font_body(), theme::TEXT);
        }
    }

    fn face(&self, c: Pos2, name: &str) {
        self.p.circle_filled(c, 9.5, theme::BG_MENU);
        self.p.circle_filled(c, 8.0, avatar_color(name));
        self.p.text(c, Align2::CENTER_CENTER, initial(name), theme::font_small_strong(), Color32::WHITE);
    }
}

fn main_page(app: &mut App, d: &mut Draw, file: Option<&FileInfo>, owner: bool, online: bool, todo: &mut Vec<Do>) {
    let cy = d.head(tr("Share this file"), false, todo);
    let busy = app.team.share.want.is_some();
    let ready = can_copy(app, file);

    // ---- Copy link, in the header
    let text = tr(if busy { "Preparing\u{2026}" } else { "Copy link" });
    let tw = widgets::text_width(&d.p, text, &theme::font_body_strong());
    let right = d.x + d.w - PAD - 28.0;
    let r = Rect::from_min_max(Pos2::new(right - tw - 32.0, cy - 12.0), Pos2::new(right, cy + 12.0));
    let resp = d.ui.interact(r, Id::new("share-copy"), if ready { Sense::click() } else { Sense::hover() });
    if ready && resp.hovered() {
        d.p.rect_filled(r, theme::cr(theme::RADIUS_MEDIUM), theme::BG_MENU_HOVER);
    }
    let col = if ready { theme::TEXT_BRAND } else { theme::TEXT_DISABLED };
    icons::paint(&d.p, Icon::Link, Pos2::new(r.left() + 13.0, cy), 14.0, col);
    d.text(r.left() + 25.0, cy, text, theme::font_body_strong(), col);
    widgets::record(d.ui, "share-copy", r);
    if resp.clicked() && ready {
        todo.push(Do::Want(Want::Copy(LinkView::Editor)));
    }

    // ---- Invite
    d.y += PAD;
    if owner {
        let bw = button_width(&d.p, "Invite");
        let field = Rect::from_min_size(Pos2::new(d.x + PAD, d.y), Vec2::new(d.w - PAD * 2.0 - bw - 8.0, 32.0));
        let resp = text_field(d.ui, field, Id::new("share-emails"), &mut app.team.share.emails, tr("Add comma separated emails to invite"), false);
        widgets::record(d.ui, "share-emails", field);
        let b = Rect::from_min_size(Pos2::new(field.right() + 8.0, d.y), Vec2::new(bw, 32.0));
        let can = ready && !app.team.share.emails.trim().is_empty();
        let enter = resp.lost_focus() && d.ui.input(|i| i.key_pressed(Key::Enter));
        if (button(d.ui, b, "share-invite", "Invite", true, can).clicked() || enter) && can {
            match emails(&app.team.share.emails) {
                Ok(list) if !list.is_empty() => todo.push(Do::Want(Want::Invite(list))),
                Ok(_) => {}
                Err(e) => app.team.share.error = Some(e),
            }
        }
        widgets::record(d.ui, "share-invite", b);
        d.y += 32.0 + 12.0;
    }
    let trouble = app.team.share.error.clone().or_else(|| app.team.forms.error.clone().filter(|_| app.team.account.is_none()));
    if let Some(e) = trouble {
        d.note(&e, theme::DANGER);
    } else if app.team.account.is_some() && !online {
        d.note(tr(app.team.offline.as_deref().unwrap_or("Connecting\u{2026}")), theme::TEXT_SECONDARY);
    } else if file.is_none() && app.team.account.is_some() && !app.team.can_add() {
        d.note(&trf("You are logged in to {} and cannot add files there. Log out under Team to share your own files.", &[&app.team.team]), theme::DANGER);
    }

    // ---- who has access
    d.text(d.x + PAD, d.y + 8.0, tr("Who has access"), theme::font_body_strong(), theme::TEXT_SECONDARY);
    d.y += 22.0;
    let anyone = file.map_or(app.team.share.anyone, |f| f.anyone);
    if d.row("share-anyone", Icon::Globe, tr("Anyone with the link"), Some(tr(access_text(anyone))), owner && !busy, owner && !busy) {
        todo.push(Do::Page(Page::Anyone));
    }
    if file.is_some() || app.team.account.is_some() {
        d.row("share-everyone", Icon::Folder, &trf("Everyone in {}", &[&app.team.team]), Some(""), false, false);
    }
    let author = app.author();
    let me = app.team.me.as_ref();
    let my_name = me.map_or(author, |m| m.name.clone());
    let others: Vec<&Person> = app.team.people.iter().filter(|m| file.is_some() && me.is_none_or(|me| me.id != m.id)).filter(|m| has(file, m)).collect();
    let waiting = file.map_or(0, |f| f.invited.iter().map(|i| i.emails.len()).sum::<usize>());
    let text = match others.len() + waiting {
        // nobody has given a name yet
        0 if my_name == "You" => my_name.clone(),
        0 => format!("{my_name} ({})", tr("you")),
        1 => trf("{} and 1 other", &[&my_name]),
        n => trf("{} and {} others", &[&my_name, &n.to_string()]),
    };
    let r = Rect::from_min_size(Pos2::new(d.x, d.y), Vec2::new(d.w, ROW));
    d.y += ROW;
    let open = owner && file.is_some();
    let resp = d.ui.interact(r, Id::new("share-people"), if open { Sense::click() } else { Sense::hover() });
    if open && resp.hovered() {
        d.p.rect_filled(r.shrink2(Vec2::new(6.0, 2.0)), theme::cr(theme::RADIUS_MEDIUM), theme::BG_MENU_HOVER);
    }
    let c = Pos2::new(r.left() + PAD + 8.0, r.center().y);
    match others.first() {
        Some(o) => {
            d.face(c + Vec2::new(-4.0, -4.0), &my_name);
            d.face(c + Vec2::new(5.0, 4.0), &o.name);
        }
        None => d.face(c, &my_name),
    }
    d.text(r.left() + PAD + 28.0, r.center().y, &widgets::elide(&d.p, &text, &theme::font_body(), d.w * 0.6), theme::font_body(), theme::TEXT);
    d.right(r, Some(tr("can access")), open);
    widgets::record(d.ui, "share-people", r);
    if open && resp.clicked() {
        todo.push(Do::Page(Page::People));
    }
    d.y += 6.0;
    if owner {
        d.note(tr("People can open the file while Dunce Design is open on this computer."), theme::TEXT_TERTIARY);
    } else {
        d.note(tr("The owner of the team invites people."), theme::TEXT_TERTIARY);
    }
}

/// Whether `m` can open the file.
fn has(file: Option<&FileInfo>, m: &Person) -> bool {
    !m.guest || file.is_some_and(|f| f.shared.iter().any(|s| s.person == m.id && (s.grant != Grant::Link || f.anyone.is_some())))
}

fn anyone_page(app: &App, d: &mut Draw, file: Option<&FileInfo>, todo: &mut Vec<Do>) {
    d.head(tr("Anyone with the link"), true, todo);
    d.y += 8.0;
    let now = file.map_or(app.team.share.anyone, |f| f.anyone);
    for (id, access, text) in
        [("share-anyone-edit", Some(Access::Edit), "can edit"), ("share-anyone-view", Some(Access::View), "can view"), ("share-anyone-off", None, "no access")]
    {
        let y = d.y + ROW / 2.0;
        let icon = match access {
            Some(Access::Edit) => Icon::Pencil,
            Some(Access::View) => Icon::Eye,
            None => Icon::Lock,
        };
        if d.row(id, icon, tr(text), None, true, false) {
            todo.push(Do::Anyone(access));
        }
        if now == access {
            icons::paint(&d.p, Icon::Check, Pos2::new(d.x + d.w - PAD - 8.0, y), 14.0, theme::ICON);
        }
    }
    d.y += 6.0;
    d.note(tr("With no access, links you already sent stop working and only people you invite can open the file."), theme::TEXT_TERTIARY);
}

fn people_page(app: &App, d: &mut Draw, file: Option<&FileInfo>, todo: &mut Vec<Do>) {
    let Some(f) = file else { return };
    d.head(tr("People with access"), true, todo);
    d.y += 8.0;
    let room = ((d.ui.ctx().content_rect().height() - 160.0) / ROW).max(3.0) as usize;
    let me = app.team.me.as_ref().map(|m| m.id.as_str());
    let people: Vec<&Person> = app.team.people.iter().filter(|m| has(file, m)).collect();
    let options = |last: &str| [tr("can edit").to_string(), tr("can view").to_string(), tr(last).to_string()];
    let hidden = (people.len() + f.invited.len()).saturating_sub(room);
    for m in people.iter().take(room) {
        let r = Rect::from_min_size(Pos2::new(d.x, d.y), Vec2::new(d.w, ROW));
        d.y += ROW;
        d.face(Pos2::new(r.left() + PAD + 8.0, r.center().y), &m.name);
        let text = if me == Some(m.id.as_str()) { format!("{} ({})", m.name, tr("you")) } else { m.name.clone() };
        d.text(r.left() + PAD + 28.0, r.center().y, &widgets::elide(&d.p, &text, &theme::font_body(), d.w * 0.5), theme::font_body(), theme::TEXT);
        if m.owner {
            d.right(r, Some(tr("owner")), false);
            continue;
        }
        let grant = f.shared.iter().find(|s| s.person == m.id).map(|s| s.grant);
        let access = match grant {
            Some(Grant::Own(a)) => Some(a),
            Some(Grant::Link) => f.anyone,
            None => Some(if m.view_only { Access::View } else { Access::Edit }),
        };
        if !m.guest {
            // the whole team's rights are changed on the Team screen
            d.right(r, Some(&trf("team, {}", &[tr(access_text(access))])), false);
            continue;
        }
        let b = Rect::from_min_size(Pos2::new(r.right() - PAD - 110.0, r.center().y - 12.0), Vec2::new(110.0, 24.0));
        let picked = widgets::menu::dropdown(d.ui, b, ("share-access", &m.id), tr(access_text(access)), &options("remove"));
        widgets::record(d.ui, &format!("share-access-{}", m.name), b);
        if let Some(i) = picked {
            let access = [Some(Access::Edit), Some(Access::View), None][i.min(2)];
            todo.push(Do::Tell(ToTeam::SetFileAccess { file: f.id.clone(), person: m.id.clone(), access }));
        }
    }
    for inv in f.invited.iter().take(room.saturating_sub(people.len())) {
        let r = Rect::from_min_size(Pos2::new(d.x, d.y), Vec2::new(d.w, ROW));
        d.y += ROW;
        icons::paint(&d.p, Icon::Clock, Pos2::new(r.left() + PAD + 8.0, r.center().y), 16.0, theme::ICON_SECONDARY);
        let text = inv.emails.join(", ");
        d.text(r.left() + PAD + 28.0, r.center().y, &widgets::elide(&d.p, &text, &theme::font_body(), d.w * 0.6), theme::font_body(), theme::TEXT_SECONDARY);
        let b = Rect::from_min_size(Pos2::new(r.right() - PAD - 110.0, r.center().y - 12.0), Vec2::new(110.0, 24.0));
        let menu = [tr("Copy link").to_string(), tr("Cancel invite").to_string()];
        match widgets::menu::dropdown(d.ui, b, ("share-invited", &inv.code), tr("invited"), &menu) {
            Some(0) => todo.push(Do::CopyInvite(inv.code.clone())),
            Some(_) => todo.push(Do::Tell(ToTeam::CancelInvite { code: inv.code.clone() })),
            None => {}
        }
        widgets::record(d.ui, "share-invited", b);
    }
    if hidden > 0 {
        d.note(&trf("{} more. See everyone under Team on the home screen.", &[&hidden.to_string()]), theme::TEXT_TERTIARY);
    }
    d.y += 8.0;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_are_split_and_checked() {
        assert_eq!(emails(" ana@x.com, Bob@y.org;ana@x.com ").unwrap(), ["ana@x.com", "Bob@y.org"]);
        assert!(emails("").unwrap().is_empty());
        for bad in ["ana", "ana@", "@x.com", "a@b", "a@x.com?bcc=z", "a@@x.com"] {
            assert!(emails(bad).is_err(), "{bad}");
        }
        assert_eq!(encode("a b&c=\u{e9}"), "a%20b%26c%3D%C3%A9");
    }
}
