//! Team: this computer as the server for everyone you invited, or signed in to someone else's.
//!
//! The server is [`dunce_server::team`], running inside the app of the person who owns the team.
//! Every editor, the owner's too, is signed in to it: one connection (the lobby) shows the files and
//! people, and each open file is a live session of its own, run by [`crate::collab`].
//!
//! On disk, in the library's `.team` folder: `server/` (the team, on the owner's computer), `off`
//! (the owner turned it off) and `login.json` (signed in to someone else's team).

mod access;
mod login;
mod share;
mod ui;

pub use access::{bar as access_bar, requests as edit_requests};
pub use share::dialog as share_dialog;
pub use ui::show;

use crate::app::App;
use crate::collab::link::{self, GuestEv, GuestLink, NetGuest, Redial};
use crate::collab::GuestState;
use crate::home::{Dialog, Home, Intent, Section};
use dunce_collab::wire::{encode, ToGuest, ToHost};
use dunce_doc::Document;
use dunce_net::{JoinError, Ticket};
use dunce_server::team::{self, Credentials, FileInfo, LinkView, Person, TeamLink, TeamServer, ToMember, ToTeam};
use egui::Context;
use login::Login;
use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver};
use std::time::{Duration, Instant};

pub const AVAILABLE: bool = true;

/// Waits between attempts to reach the team, in seconds; the last one repeats.
const RETRY: [f64; 4] = [1.0, 3.0, 10.0, 20.0];
/// How long edits of a file already left may take to reach the server.
const DRAIN: Duration = Duration::from_secs(15);
/// The same when the app is closing.
const DRAIN_AT_EXIT: Duration = Duration::from_secs(3);
/// A file is sent to the team in one message (`dunce_net::frame::MAX_FRAME`).
const MAX_FILE: usize = 60 * 1024 * 1024;

/// How this app reaches the team it is signed in to.
#[derive(Clone)]
struct Account {
    ticket: Ticket,
    token: String,
}

/// The connection that shows the team.
struct Lobby {
    link: NetGuest,
    /// Signing in with a name and password, rather than with the stored token.
    login: bool,
}

/// A file that was left while its last edits were on their way.
struct Drain {
    guest: GuestState,
    doc: Document,
    until: Instant,
}

#[derive(Default)]
struct Forms {
    team: String,
    link: String,
    name: String,
    password: String,
    error: Option<String>,
    invite_view_only: bool,
}

#[derive(Default)]
pub struct TeamState {
    /// `.team` of the library this app started with.
    dir: Option<PathBuf>,
    ctx: Option<Context>,
    server: Option<TeamServer>,
    starting: Option<Receiver<Result<TeamServer, String>>>,
    account: Option<Account>,
    lobby: Option<Lobby>,
    attempt: usize,
    retry_at: f64,
    /// Why the team cannot be reached right now.
    offline: Option<String>,
    team: String,
    me: Option<Person>,
    files: Vec<FileInfo>,
    people: Vec<Person>,
    forms: Forms,
    /// The invite link made last.
    invite: Option<String>,
    /// Open the file being created once it is there.
    open_created: bool,
    /// The file that was open when Share started the team, and its id in the library: goes in once
    /// the team is on.
    to_share: Option<(Document, Option<String>)>,
    /// The library file being added, and the hash of its content.
    copying: Option<(String, u64)>,
    /// The team file opened last.
    current: Option<String>,
    pub(crate) share: share::ShareState,
    goto: Option<share::Goto>,
    /// How to show the file being opened by a link.
    view: Option<LinkView>,
    draining: Vec<Drain>,
    /// Asked for on the Team screen.
    todo: Vec<ui::Do>,
}

impl TeamState {
    fn server_dir(&self) -> Option<PathBuf> {
        self.dir.as_ref().map(|d| d.join("server"))
    }

    fn off_flag(&self) -> Option<PathBuf> {
        self.dir.as_ref().map(|d| d.join("off"))
    }

    /// Connected and signed in.
    fn online(&self) -> bool {
        self.me.is_some() && self.offline.is_none() && self.lobby.is_some()
    }

    fn owner(&self) -> bool {
        self.server.is_some()
    }

    /// Files can be added to the team now.
    pub fn can_add(&self) -> bool {
        self.online() && self.me.as_ref().is_some_and(|m| !m.view_only && !m.guest)
    }

    /// The invite link on screen.
    #[cfg(test)]
    pub fn invite_link(&self) -> Option<&str> {
        self.invite.as_deref()
    }

    #[cfg(test)]
    pub fn server_ticket(&self) -> Option<String> {
        self.server.as_ref().map(|s| s.ticket().encode())
    }

    #[cfg(test)]
    pub fn asks(&self) -> usize {
        self.files.iter().map(|f| f.asks.len()).sum()
    }

    #[cfg(test)]
    pub fn server_files(&self) -> usize {
        self.files.len()
    }

    #[cfg(test)]
    pub fn error(&self) -> Option<&str> {
        self.forms.error.as_deref()
    }

    fn wake(&self) -> Box<dyn Fn() + Send + Sync> {
        let ctx = self.ctx.clone();
        Box::new(move || {
            if let Some(c) = &ctx {
                c.request_repaint();
            }
        })
    }

    fn tell(&self, msg: &ToTeam) {
        if let Some(l) = &self.lobby {
            l.link.send(encode(msg));
        }
    }

    /// Starts the server off the UI thread; [`pump`] picks it up.
    fn start_server(&mut self, team: String, owner: String) {
        let Some(dir) = self.server_dir() else { return };
        if self.server.is_some() || self.starting.is_some() {
            return;
        }
        if let Some(f) = self.off_flag() {
            let _ = std::fs::remove_file(f);
        }
        let (tx, rx) = channel();
        let wake = self.wake();
        std::thread::spawn(move || {
            let _ = tx.send(TeamServer::start(&dir, &team, &owner, link::network()));
            wake();
        });
        self.starting = Some(rx);
        self.forms.error = None;
    }

    fn dial(&self, ticket: &Ticket, c: &Credentials) -> Result<NetGuest, String> {
        let text = serde_json::to_string(c).map_err(|e| e.to_string())?;
        NetGuest::with_credentials(ticket, "", text, self.wake(), None)
    }

    /// Drops everything known about the team; files and accounts on disk stay.
    fn disconnect(&mut self) {
        if let Some(l) = self.lobby.take() {
            l.link.leave();
        }
        self.account = None;
        self.me = None;
        self.files.clear();
        self.people.clear();
        self.team.clear();
        self.invite = None;
        self.offline = None;
        self.goto = None;
        self.open_created = false;
        self.attempt = 0;
        self.retry_at = 0.0;
    }

    fn lost(&mut self, now: f64, why: String) {
        self.lobby = None;
        self.offline = Some(why);
        self.retry_at = now + RETRY[self.attempt.min(RETRY.len() - 1)];
        self.attempt += 1;
    }
}

/// Whether `text` is a link to a team.
pub fn is_link(text: &str) -> bool {
    let text = text.trim();
    text.get(..team::TEAM_SCHEME.len()).is_some_and(|p| p.eq_ignore_ascii_case(team::TEAM_SCHEME))
}

/// One frame of team work.
pub fn pump(app: &mut App, ctx: &Context) {
    if app.team.ctx.is_none() {
        app.team.ctx = Some(ctx.clone());
    }
    let now = app.now;
    attach(app);
    if let Some(done) = app.team.starting.as_ref().and_then(|rx| rx.try_recv().ok()) {
        app.team.starting = None;
        match done {
            Ok(s) => {
                let goto = app.team.goto.take();
                app.team.disconnect();
                app.team.goto = goto;
                app.team.account = Some(Account { ticket: s.local_ticket(), token: s.owner_token().to_string() });
                app.team.server = Some(s);
            }
            Err(e) => {
                app.team.to_share = None;
                app.team.forms.error = Some(e);
            }
        }
    }
    drain(&mut app.team.draining);
    if !app.team.draining.is_empty() {
        ctx.request_repaint_after(Duration::from_millis(200));
    }
    lobby_io(app, now);
    for what in std::mem::take(&mut app.team.todo) {
        ui::run(app, what);
    }
    share::pump(app, ctx);
    let t = &mut app.team;
    if t.lobby.is_none() {
        if let Some(a) = t.account.clone() {
            if now >= t.retry_at {
                // the server's address on this computer can change with the network
                let ticket = t.server.as_ref().map_or(a.ticket, |s| s.local_ticket());
                match t.dial(&ticket, &Credentials::Token { token: a.token, file: None }) {
                    Ok(link) => t.lobby = Some(Lobby { link, login: false }),
                    Err(e) => t.lost(now, e),
                }
            }
            ctx.request_repaint_after(Duration::from_secs_f64((t.retry_at - now).clamp(0.05, 5.0)));
        }
    }
}

/// `--panel team` / `team-invite` (screenshots): the Team screen, once the team of the library is on.
pub fn preset(app: &mut App, panel: &str) {
    if let Some(h) = app.home.as_mut() {
        h.section = Section::Team;
    }
    let ctx = Context::default();
    let end = Instant::now() + Duration::from_secs(20);
    pump(app, &ctx);
    app.team.ctx = None;
    let settled = |t: &TeamState| t.starting.is_none() && (t.account.is_none() || !t.people.is_empty());
    while !settled(&app.team) && Instant::now() < end {
        std::thread::sleep(Duration::from_millis(20));
        pump(app, &ctx);
        app.team.ctx = None;
    }
    if panel == "team-invite" {
        app.team.tell(&ToTeam::Invite { view_only: false });
        while app.team.invite.is_none() && app.team.owner() && Instant::now() < end {
            std::thread::sleep(Duration::from_millis(20));
            pump(app, &ctx);
        }
        app.team.ctx = None;
    }
}

/// The first time a library is open: carry on with the team this computer had.
fn attach(app: &mut App) {
    if app.team.dir.is_some() {
        return;
    }
    let Some(lib) = &app.lib else { return };
    let dir = lib.root().join(".team");
    app.team.dir = Some(dir.clone());
    if let Some(l) = Login::load(&dir) {
        app.team.team = l.team;
        app.team.account = Some(Account { ticket: l.ticket, token: l.token });
    } else if team::exists(&dir.join("server")) && !dir.join("off").exists() {
        let owner = app.author();
        app.team.start_server(String::new(), owner);
    }
}

fn lobby_io(app: &mut App, now: f64) {
    let Some(l) = &app.team.lobby else { return };
    let login = l.login;
    for ev in l.link.drain() {
        match ev {
            GuestEv::Joined | GuestEv::Presence(_) => {}
            GuestEv::Failed(e) if login => {
                app.team.lobby = None;
                app.team.forms.error = Some(match e {
                    JoinError::Refused(why) => why,
                    JoinError::Connect(_) | JoinError::Timeout => "Cannot reach the team. Its owner's computer must be on, with Dunce Design open.".into(),
                    e => link::join_error_text(&e),
                });
                return;
            }
            GuestEv::Failed(JoinError::Refused(why)) => {
                // removed from the team, or the sign-in no longer counts
                app.team.disconnect();
                if app.team.server.is_none() {
                    app.team.forget_login();
                }
                app.team.forms.error = Some(why.clone());
                app.show_toast(why, true);
                return;
            }
            GuestEv::Failed(e @ JoinError::VersionMismatch { .. }) => {
                app.team.lost(now, link::join_error_text(&e));
                return;
            }
            GuestEv::Failed(_) | GuestEv::Closed(_) => {
                app.team.lost(now, "The owner's computer is off, asleep or offline. Trying again\u{2026}".into());
                return;
            }
            GuestEv::Msg(b) => {
                if let Ok(m) = serde_json::from_slice::<ToMember>(&b) {
                    member_msg(app, m);
                }
            }
        }
    }
}

fn member_msg(app: &mut App, msg: ToMember) {
    match msg {
        ToMember::Welcome { team, you, token } => {
            let t = &mut app.team;
            t.offline = None;
            t.attempt = 0;
            t.team = team;
            t.me = Some(you);
            if let Some(l) = &mut t.lobby {
                l.login = false;
            }
            if let Some(token) = token {
                if let Some(link) = TeamLink::parse(&t.forms.link) {
                    let ticket = link.ticket.clone();
                    // the login took the code
                    t.goto = link.file.is_some().then_some(share::Goto { link, redeemed: true });
                    let l = Login { ticket: ticket.clone(), token: token.clone(), team: t.team.clone() };
                    t.account = Some(Account { ticket, token });
                    let saved = t.dir.as_ref().map(|d| l.save(d));
                    t.forms = Forms::default();
                    if let Some(Err(e)) = saved {
                        app.show_toast(format!("You will have to log in again next time: {e}"), true);
                    }
                }
            }
        }
        ToMember::State { files, people } => {
            let t = &mut app.team;
            if let Some(me) = &mut t.me {
                if let Some(p) = people.iter().find(|p| p.id == me.id) {
                    *me = p.clone();
                }
            }
            t.files = files;
            t.people = people;
            if t.can_add() {
                if let Some((doc, id)) = t.to_share.take() {
                    app.share_doc(&doc, id);
                }
            }
        }
        ToMember::Created { id } => {
            if let (Some((file, doc)), Some(dir)) = (app.team.copying.take(), &app.team.dir) {
                share::remember(dir, &file, doc, &id);
            }
            if std::mem::take(&mut app.team.open_created) {
                app.open_team_file(&id);
                if app.collab.share.open {
                    app.show_toast("This file is now in the team. The original stays in your files", false);
                }
            } else {
                app.show_toast("Added to the team", false);
            }
        }
        ToMember::Invite { code } => {
            if let Some(s) = &app.team.server {
                app.team.invite = Some(TeamLink { ticket: s.ticket(), code: Some(code), file: None, view: LinkView::Editor }.to_string());
            }
        }
        ToMember::InvitedToFile { file, emails, code } => share::invited(app, &file, &emails, &code),
        ToMember::Refused { file } => {
            if let Some(f) = app.team.files.iter().find(|f| f.id == file) {
                let text = format!("The owner did not let you edit {}", f.name);
                app.show_toast(text, true);
            }
        }
        ToMember::Error(e) => {
            app.team.open_created = false;
            app.team.copying = None;
            app.team.goto = None;
            app.show_toast(e, true);
        }
    }
}

/// Lets files that were left finish sending.
fn drain(list: &mut Vec<Drain>) {
    list.retain_mut(|d| {
        let mut open = true;
        for ev in d.guest.link.drain() {
            match ev {
                GuestEv::Msg(b) => {
                    if let Ok(ToGuest::Sync(m)) = serde_json::from_slice::<ToGuest>(&b) {
                        for out in d.guest.sess.receive(&mut d.doc, m).out {
                            d.guest.link.send(encode(&ToHost::Sync(out)));
                        }
                    }
                }
                GuestEv::Closed(_) => open = false,
                _ => {}
            }
        }
        let keep = open && d.guest.sess.has_pending() && Instant::now() < d.until;
        if !keep {
            d.guest.link.leave();
        }
        keep
    });
}

/// Runs the confirmed team dialogs.
pub fn finish_dialog(app: &mut App, d: &Dialog) -> bool {
    match &d.intent {
        Intent::TeamRemovePerson(person) => app.team.tell(&ToTeam::RemovePerson { person: person.clone() }),
        Intent::TeamRemoveFile(id) => app.team.tell(&ToTeam::RemoveFile { id: id.clone() }),
        Intent::TeamRenameFile(id) => {
            let name = d.input.clone().unwrap_or_default().trim().to_string();
            app.team.tell(&ToTeam::RenameFile { id: id.clone(), name });
        }
        Intent::TeamOff => app.team_off(),
        Intent::TeamSignOut => {
            app.team.disconnect();
            app.team.forget_login();
        }
        _ => return false,
    }
    true
}

impl App {
    /// A `dunce://team/` link was opened: show the login form on it.
    pub fn open_team_link(&mut self, link: &str) {
        if self.home.is_none() {
            let again = link.to_string();
            if !self.leave_ok(move |app| app.open_team_link(&again)) {
                return;
            }
            self.go_home();
        }
        self.collab.join = None;
        if let Some(h) = self.home.as_mut() {
            h.section = Section::Team;
            h.search.clear();
        }
        if self.team.account.is_some() || self.team.starting.is_some() {
            let link = TeamLink::parse(link);
            // a link opened while the team is still starting waits for it
            let same = |l: &TeamLink| self.team.account.as_ref().is_none_or(|a| l.ticket.endpoint_id() == a.ticket.endpoint_id());
            match link.filter(same) {
                Some(link) if link.file.is_some() => self.team.goto = Some(share::Goto { link, redeemed: false }),
                Some(TeamLink { code: Some(code), .. }) => self.team.tell(&ToTeam::Redeem { code }),
                Some(_) => {}
                None => self.show_toast("You are already in a team. Leave it first to join another", true),
            }
            return;
        }
        self.team.forms.link = link.trim().to_string();
        self.team.forms.name = self.author();
        self.team.forms.error = None;
    }

    fn team_sign_in(&mut self) {
        let f = &self.team.forms;
        let Some(TeamLink { ticket, code: invite, .. }) = TeamLink::parse(&f.link) else {
            self.team.forms.error = Some(format!("That is not a team link. It starts with {}", team::TEAM_SCHEME));
            return;
        };
        let c = Credentials::Login { invite, name: f.name.trim().to_string(), password: f.password.clone() };
        match self.team.dial(&ticket, &c) {
            Ok(link) => {
                self.team.lobby = Some(Lobby { link, login: true });
                self.team.forms.error = None;
            }
            Err(e) => self.team.forms.error = Some(e),
        }
    }

    /// Stops the server. The team stays on disk.
    fn team_off(&mut self) {
        if let Some(f) = self.team.off_flag() {
            if let Err(e) = std::fs::write(f, "") {
                self.show_toast(format!("Cannot turn the team off: {e}"), true);
                return;
            }
        }
        self.team.disconnect();
        if let Some(s) = self.team.server.take() {
            // saves and says goodbye to everyone
            std::thread::spawn(move || drop(s));
        }
    }

    /// Opens a file of the team: a live session with whoever else is in it.
    pub fn open_team_file(&mut self, id: &str) {
        let again = id.to_string();
        if !self.leave_ok(move |app| app.open_team_file(&again)) {
            return;
        }
        let Some(a) = self.team.account.clone() else { return };
        let ticket = self.team.server.as_ref().map_or(a.ticket, |s| s.local_ticket());
        let Ok(creds) = serde_json::to_string(&Credentials::Token { token: a.token, file: Some(id.to_string()) }) else { return };
        if !self.save_before_tab_change() {
            return;
        }
        self.capture_tab_view();
        let ctx = self.team.ctx.clone();
        let redial: Redial = Box::new(move |resume| {
            let ctx = ctx.clone();
            let wake = Box::new(move || {
                if let Some(c) = &ctx {
                    c.request_repaint();
                }
            });
            NetGuest::with_credentials(&ticket, "", creds.clone(), wake, resume.map(str::to_string)).map(|g| Box::new(g) as Box<dyn GuestLink>)
        });
        match redial(None) {
            Ok(link) => {
                self.join_with_redial(link, Some(redial));
                if let Some(j) = &mut self.collab.joining {
                    j.team = true;
                }
                self.team.current = Some(id.to_string());
            }
            Err(e) => self.show_toast(format!("Cannot open the file: {e}"), true),
        }
    }

    fn create_team_file(&mut self, name: &str, doc: &Document, open: bool) {
        match doc.to_json() {
            Ok(doc) if doc.len() > MAX_FILE => self.show_toast("This file is too large to add to a team (over 60 MB)", true),
            Ok(doc) => {
                self.team.open_created = open;
                self.team.tell(&ToTeam::Create { name: name.to_string(), doc });
            }
            Err(e) => self.show_toast(format!("Cannot read the file: {e}"), true),
        }
    }

    /// Share: puts a copy of the open file into the team and carries on in that one. Starts the team
    /// first when there is none.
    fn share_open_file(&mut self) {
        crate::decks::ui::flush_notes(self);
        let (doc, id) = (self.doc.clone(), self.lib_file.as_ref().map(|f| f.id.clone()));
        if self.team.can_add() {
            self.share_doc(&doc, id);
        } else if self.team.account.is_none() {
            self.team.to_share = Some((doc, id));
            ui::run(self, ui::Do::Start);
        }
    }

    /// A library file that was shared before and is still the same opens the copy in the team,
    /// where everybody else is.
    fn share_doc(&mut self, doc: &Document, id: Option<String>) {
        let hash = crate::home::session::doc_hash(doc);
        if let Some(id) = id {
            let before = self.team.dir.as_ref().and_then(|d| share::shared_before(d, &id, hash));
            if let Some(file) = before.filter(|b| self.team.files.iter().any(|f| &f.id == b)) {
                // its link stays as it was set there
                self.team.share.apply = None;
                self.open_team_file(&file);
                return;
            }
            self.team.copying = Some((id, hash));
        }
        self.create_team_file(&doc.name, doc, true);
    }

    fn new_team_file(&mut self) {
        let mut doc = Document::new("Untitled");
        doc.add_page("Page 1");
        self.create_team_file("Untitled", &doc, true);
    }

    /// Puts a copy of a library file into the team.
    pub fn share_to_team(&mut self, id: &str) {
        let Some(lib) = self.lib.clone() else { return };
        match lib.file(id).and_then(|e| lib.load_file(id).map(|d| (e, d))) {
            Ok((e, mut doc)) => {
                doc.name = e.name.clone();
                self.create_team_file(&e.name, &doc, false);
            }
            Err(e) => self.show_toast(format!("Cannot open the file: {e}"), true),
        }
    }

    /// Leaves a team file, giving its last edits time to arrive.
    pub fn drain_team_file(&mut self, mut g: GuestState) {
        if g.live() && self.history.viewing.is_none() {
            if let Some(m) = g.sess.local_changes(&self.doc) {
                g.link.send(encode(&ToHost::Sync(m)));
            }
        }
        // the team has it: nothing here is unsaved
        if g.live() {
            self.file_hash = Some(crate::home::session::doc_hash(&self.doc));
        }
        if g.live() && g.sess.has_pending() {
            self.team.draining.push(Drain { doc: self.doc.clone(), guest: g, until: Instant::now() + DRAIN });
        } else {
            g.link.leave();
        }
    }

    /// The app is closing: send what is left, then stop the server.
    pub fn team_shutdown(&mut self) {
        if let Some(g) = self.collab.guest.take_if(|g| g.team) {
            self.drain_team_file(g);
        }
        let end = Instant::now() + DRAIN_AT_EXIT;
        while !self.team.draining.is_empty() && Instant::now() < end {
            drain(&mut self.team.draining);
            std::thread::sleep(Duration::from_millis(10));
        }
        self.team.lobby = None;
        self.team.server = None;
    }
}
