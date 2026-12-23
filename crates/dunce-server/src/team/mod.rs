//! A team on one person's computer: people sign in with a name and password and work on the same
//! files live. The server owns the files; every editor, the owner's too, is a guest of it.
//!
//! One [`dunce_net::Host`] with a fixed identity takes every connection and asks this module about
//! each one ([`Credentials`]). A connection either shows the team (its files and people) or is in one
//! file, where it speaks the ordinary session protocol of [`dunce_collab::wire`].
//!
//! On disk, in the team's folder: `team.json` (accounts and the file list), `server-key` (identity),
//! `owner-token` (signs the owner in on this computer), `files/<id>.dunce`, `removed/`.

mod accounts;
mod proto;
mod room;

pub use accounts::MIN_PASSWORD;
pub use proto::*;

use accounts::Book;
use dunce_collab::wire::{encode, ToHost};
use dunce_collab::Role;
use dunce_doc::{Document, DocumentKind};
use dunce_net::{Host, HostEvent, HostOptions, JoinError, Network, Ticket};
use room::Room;
use std::{
    collections::HashMap,
    fs::File,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
    time::Duration,
};

/// People connected at once, over all files (each open file is a connection of its own).
const MAX_CONNECTIONS: usize = 200;

/// Addresses in one invitation.
const MAX_EMAILS: usize = 50;

/// Whether a team was set up in `dir`.
pub fn exists(dir: &Path) -> bool {
    dir.join("team.json").exists()
}

/// A running team server. Dropping it saves everything and disconnects everyone.
pub struct TeamServer {
    stop: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
    tickets: Arc<Mutex<Tickets>>,
    token: String,
}

struct Tickets {
    public: Ticket,
    local: Ticket,
}

impl TeamServer {
    /// Starts the team in `dir`, creating it as `team` owned by `owner` the first time. Blocks until
    /// it is reachable (some seconds), so call it off the UI thread.
    pub fn start(dir: &Path, team: &str, owner: &str, network: Network) -> Result<TeamServer, String> {
        std::fs::create_dir_all(dir.join("files")).map_err(|e| format!("cannot create {}: {e}", dir.display()))?;
        let lock = File::create(dir.join("lock")).map_err(|e| e.to_string())?;
        lock.try_lock().map_err(|_| "This team is already running in another Dunce Design window.".to_string())?;
        let key = crate::load_or_create_key(&dir.join("server-key"))?;
        let token = owner_token(&dir.join("owner-token"))?;
        let mut book = Book::load(&dir.join("team.json"))?.unwrap_or_default();
        if book.team.is_empty() {
            book.team = team.to_string();
        }
        book.set_owner(owner, &token);
        book.save(&dir.join("team.json"))?;

        let host = Host::start(HostOptions { require_approval: true, network, max_peers: MAX_CONNECTIONS, secret_key: Some(key), ..Default::default() })
            .map_err(|e| e.to_string())?;
        let read = |host: &Host| Some(Tickets { public: host.ticket()?.relay_only(), local: host.local_ticket()? });
        host.wait_ticket(Duration::from_secs(30)).ok_or("could not start networking")?;
        let tickets = Arc::new(Mutex::new(read(&host).ok_or("could not start networking")?));

        let stop = Arc::new(AtomicBool::new(false));
        let (flag, shared, dir) = (stop.clone(), tickets.clone(), dir.to_path_buf());
        let thread = std::thread::Builder::new()
            .name("dunce-team".into())
            .spawn(move || {
                let _lock = lock;
                let mut s = Server { dir, book, host, peers: HashMap::new(), pending: HashMap::new(), rooms: HashMap::new(), changed: false };
                while !flag.load(Ordering::Relaxed) {
                    s.step(Duration::from_millis(100));
                    // the relay can come up, or change, after the start
                    if let Some(t) = read(&s.host) {
                        *shared.lock().unwrap() = t;
                    }
                }
                s.finish();
            })
            .map_err(|e| e.to_string())?;
        Ok(TeamServer { stop, thread: Some(thread), tickets, token })
    }

    /// Where other people reach the team.
    pub fn ticket(&self) -> Ticket {
        self.tickets.lock().unwrap().public.clone()
    }

    /// Where this computer reaches it, also without a network.
    pub fn local_ticket(&self) -> Ticket {
        self.tickets.lock().unwrap().local.clone()
    }

    /// Signs the owner in.
    pub fn owner_token(&self) -> &str {
        &self.token
    }
}

impl Drop for TeamServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

fn owner_token(path: &Path) -> Result<String, String> {
    // the same format as a key: 64 hex digits, readable only by this user
    Ok(crate::load_or_create_key(path)?.iter().map(|b| format!("{b:02x}")).collect())
}

/// One connection.
struct Peer {
    member: String,
    /// The file it is in; `None` shows the team.
    file: Option<String>,
}

struct Admission {
    peer: Peer,
    /// A new sign-in token to hand over.
    token: Option<String>,
}

struct Server {
    dir: PathBuf,
    book: Book,
    host: Host,
    /// By transport number.
    peers: HashMap<u32, Peer>,
    /// Let in, not connected yet, by request.
    pending: HashMap<u64, Admission>,
    rooms: HashMap<String, Room>,
    /// The team view of everyone is out of date.
    changed: bool,
}

impl Server {
    fn step(&mut self, wait: Duration) {
        let mut next = self.host.recv_timeout(wait);
        while let Some(ev) = next {
            self.handle(ev);
            next = self.host.try_recv();
        }
        let ids: Vec<String> = self.rooms.keys().cloned().collect();
        for id in ids {
            let Some(room) = self.rooms.get_mut(&id) else { continue };
            let empty = room.is_empty();
            if room.save_due(empty) {
                match room.save() {
                    Ok(()) => self.touch(&id),
                    Err(e) => eprintln!("dunce: team file not saved: {e}"),
                }
            }
            if self.rooms.get(&id).is_some_and(Room::done) {
                self.rooms.remove(&id);
            }
        }
        if std::mem::take(&mut self.changed) {
            self.publish();
        }
    }

    fn finish(mut self) {
        for (id, mut room) in std::mem::take(&mut self.rooms) {
            if !room.saved() {
                if let Err(e) = room.save() {
                    eprintln!("dunce: team file not saved: {e}");
                }
                self.touch(&id);
            }
        }
    }

    fn save_book(&mut self) {
        if let Err(e) = self.book.save(&self.dir.join("team.json")) {
            eprintln!("dunce: {e}");
        }
        self.changed = true;
    }

    fn touch(&mut self, id: &str) {
        if let Some(f) = self.book.files.iter_mut().find(|f| f.id == id) {
            f.modified = dunce_library::now_ms();
        }
        self.save_book();
    }

    fn path(&self, id: &str) -> PathBuf {
        self.dir.join("files").join(format!("{id}.dunce"))
    }

    /// Checks who is connecting. The answer goes back as text the person can act on.
    fn check(&mut self, credentials: Option<&str>) -> Result<Admission, String> {
        let c: Credentials =
            credentials.and_then(|c| serde_json::from_str(c).ok()).ok_or("This is a team. Open the team invite link in the latest Dunce Design.")?;
        match c {
            Credentials::Login { invite, name, password } => {
                let (member, token) = self.book.login(invite.as_deref(), &name, &password)?;
                self.save_book();
                Ok(Admission { peer: Peer { member, file: None }, token: Some(token) })
            }
            Credentials::Token { token, file } => {
                let member = self.book.by_token(&token).map(|m| m.id.clone()).ok_or("You are signed out of this team. Log in again.")?;
                if let Some(id) = &file {
                    let f = self.book.files.iter().find(|f| &f.id == id).ok_or("This file was removed from the team.")?;
                    self.book.access(&member, id).ok_or("You no longer have access to this file.")?;
                    if !self.rooms.contains_key(id) {
                        let room = Room::open(self.path(id), &f.name)?;
                        self.rooms.insert(id.clone(), room);
                    }
                }
                Ok(Admission { peer: Peer { member, file }, token: None })
            }
        }
    }

    fn role(&self, member: &str, file: &str) -> Role {
        match self.book.access(member, file) {
            Some(Access::Edit) => Role::Editor,
            _ => Role::Viewer,
        }
    }

    /// Who may do what changed: saves it, and applies it to everyone who is in a file.
    fn rights_changed(&mut self) {
        self.book.drop_old_asks();
        self.save_book();
        let out: Vec<u32> = self.peers.iter().filter(|(_, p)| !self.allowed(p)).map(|(n, _)| *n).collect();
        self.kick(|n, _| out.contains(&n));
        for (net, p) in &self.peers {
            let Some(f) = &p.file else { continue };
            let role = self.role(&p.member, f);
            if let Some(room) = self.rooms.get_mut(f) {
                room.set_role(&self.host, *net, role);
            }
        }
    }

    fn allowed(&self, p: &Peer) -> bool {
        match &p.file {
            Some(f) => self.book.access(&p.member, f).is_some(),
            None => self.book.member(&p.member).is_some(),
        }
    }

    fn handle(&mut self, ev: HostEvent) {
        match ev {
            HostEvent::Ready(_) | HostEvent::JoinRefused { .. } => {}
            HostEvent::Failed(e) => eprintln!("dunce: team networking failed: {e}"),
            HostEvent::JoinRequest { request, credentials, .. } => match self.check(credentials.as_deref()) {
                Ok(a) => {
                    self.pending.insert(request, a);
                    self.host.answer(request, Ok(()));
                }
                Err(why) => self.host.answer(request, Err(JoinError::Refused(why))),
            },
            HostEvent::PeerJoined { peer, request, .. } => {
                // removed between the check and now
                let admitted = request.and_then(|r| self.pending.remove(&r)).filter(|a| self.allowed(&a.peer));
                let Some(a) = admitted else {
                    self.host.kick(peer);
                    return;
                };
                self.joined(peer, a);
            }
            HostEvent::PeerLeft { peer } => {
                if let Some(p) = self.peers.remove(&peer) {
                    if let Some(room) = p.file.as_ref().and_then(|f| self.rooms.get_mut(f)) {
                        room.leave(&self.host, peer);
                    }
                    self.changed = true;
                }
            }
            HostEvent::Message { peer, bytes } => {
                let Some(p) = self.peers.get(&peer) else { return };
                match p.file.clone() {
                    Some(f) => {
                        if let (Some(room), Ok(msg)) = (self.rooms.get_mut(&f), serde_json::from_slice::<ToHost>(&bytes)) {
                            room.message(&self.host, peer, msg);
                        }
                    }
                    None => {
                        let member = p.member.clone();
                        if let Ok(msg) = serde_json::from_slice(&bytes) {
                            if let Err(e) = self.command(peer, &member, msg) {
                                self.tell(peer, &ToMember::Error(e));
                            }
                        }
                    }
                }
            }
            HostEvent::Presence { peer, bytes } => {
                let Some(p) = self.peers.get(&peer) else { return };
                let name = self.book.member(&p.member).map(|m| m.name.clone()).unwrap_or_default();
                if let Some(room) = p.file.as_ref().and_then(|f| self.rooms.get_mut(f)) {
                    room.presence(&self.host, peer, &name, &bytes);
                }
            }
        }
    }

    fn joined(&mut self, net: u32, a: Admission) {
        match &a.peer.file {
            Some(f) => {
                let role = self.role(&a.peer.member, f);
                match self.rooms.get_mut(f) {
                    Some(room) => room.join(&self.host, net, role),
                    // closed in between: the guest dials again
                    None => return self.host.kick(net),
                }
            }
            None => {
                let you = self.book.member(&a.peer.member).map(|m| self.book.person(m, true));
                if let Some(you) = you {
                    self.tell(net, &ToMember::Welcome { team: self.book.team.clone(), you, token: a.token });
                }
            }
        }
        self.peers.insert(net, a.peer);
        self.changed = true;
    }

    fn tell(&self, net: u32, msg: &ToMember) {
        let _ = self.host.send(net, encode(msg));
    }

    /// Sends everyone looking at the team the files and people they may see.
    fn publish(&self) {
        let name = |id: &str| self.book.member(id).map(|m| m.name.clone());
        let files = self.book.files.iter().map(|f| {
            let mut here: Vec<String> = self.peers.values().filter(|p| p.file.as_deref() == Some(&f.id)).filter_map(|p| name(&p.member)).collect();
            here.sort();
            here.dedup();
            FileInfo {
                id: f.id.clone(),
                name: f.name.clone(),
                kind: f.kind.clone(),
                modified: f.modified,
                here,
                access: Access::View,
                anyone: f.anyone,
                code: f.code.clone(),
                shared: self.book.shared(&f.id),
                invited: self.book.invited(&f.id),
                asks: self.book.asks(&f.id),
            }
        });
        let mut files: Vec<FileInfo> = files.collect();
        files.sort_by_key(|f| std::cmp::Reverse(f.modified));
        let people: Vec<Person> = self.book.members.iter().map(|m| self.book.person(m, self.peers.values().any(|p| p.member == m.id))).collect();
        for (net, p) in self.peers.iter().filter(|(_, p)| p.file.is_none()) {
            let owner = self.book.member(&p.member).is_some_and(|m| m.owner);
            let mine = files.iter().filter_map(|f| {
                let access = self.book.access(&p.member, &f.id)?;
                let mut f = f.clone();
                f.access = access;
                if !owner {
                    f.invited.clear();
                    f.asks.retain(|a| a == &p.member);
                }
                Some(f)
            });
            let mine: Vec<FileInfo> = mine.collect();
            let guest = self.book.is_guest(&p.member);
            // someone with a few files sees the team and whoever else has those files
            let seen = |x: &&Person| !guest || !x.guest || x.id == p.member || mine.iter().any(|f| f.shared.iter().any(|s| s.person == x.id));
            let people = people.iter().filter(seen).cloned().collect();
            self.tell(*net, &ToMember::State { files: mine, people });
        }
    }

    fn command(&mut self, net: u32, member: &str, msg: ToTeam) -> Result<(), String> {
        let me = self.book.member(member).ok_or("You are no longer on this team.")?;
        let (owner, editor) = (me.owner, !me.view_only && !self.book.is_guest(member));
        let need = |ok: bool, why: &str| if ok { Ok(()) } else { Err(why.to_string()) };
        const OWNER: &str = "Only the owner of the team can do that.";
        const EDITOR: &str = "You can view this team's files but not change them.";
        const GONE: &str = "That file is no longer there.";
        match msg {
            ToTeam::Create { name, doc } => {
                need(editor, EDITOR)?;
                let doc = Document::from_json(&doc).map_err(|e| format!("Cannot read that file: {e}"))?;
                let kind = match doc.kind {
                    DocumentKind::Design => "Design",
                    DocumentKind::Board => "Board",
                    DocumentKind::Deck => "Deck",
                };
                let id = accounts::secret()[..16].to_string();
                let json = doc.to_json().map_err(|e| e.to_string())?;
                crate::save_atomic(&self.path(&id), json.as_bytes())?;
                self.book.files.push(accounts::FileMeta {
                    id: id.clone(),
                    name: file_name(&name),
                    kind: kind.into(),
                    modified: dunce_library::now_ms(),
                    anyone: None,
                    code: String::new(),
                });
                self.save_book();
                self.tell(net, &ToMember::Created { id });
            }
            ToTeam::RenameFile { id, name } => {
                need(self.book.access(member, &id) == Some(Access::Edit), EDITOR)?;
                let f = self.book.files.iter_mut().find(|f| f.id == id).ok_or(GONE)?;
                f.name = file_name(&name);
                self.save_book();
            }
            ToTeam::RemoveFile { id } => {
                need(owner, OWNER)?;
                self.kick(|_, p| p.file.as_deref() == Some(&id));
                if let Some(mut room) = self.rooms.remove(&id) {
                    room.save()?;
                }
                let removed = self.dir.join("removed");
                std::fs::create_dir_all(&removed).map_err(|e| e.to_string())?;
                std::fs::rename(self.path(&id), removed.join(format!("{id}.dunce"))).map_err(|e| format!("cannot remove the file: {e}"))?;
                self.book.remove_file(&id);
                self.rights_changed();
            }
            ToTeam::Invite { view_only } => {
                need(owner, OWNER)?;
                let code = self.book.invite(view_only);
                self.save_book();
                self.tell(net, &ToMember::Invite { code });
            }
            ToTeam::SetViewOnly { person, view_only } => {
                need(owner, OWNER)?;
                if self.book.set_view_only(&person, view_only) {
                    self.rights_changed();
                }
            }
            ToTeam::RemovePerson { person } => {
                need(owner, OWNER)?;
                if self.book.remove(&person) {
                    self.rights_changed();
                }
            }
            ToTeam::SetAnyone { file, access } => {
                need(owner, OWNER)?;
                need(self.book.set_anyone(&file, access), GONE)?;
                self.rights_changed();
            }
            ToTeam::InviteToFile { file, emails, access } => {
                need(owner, OWNER)?;
                need(self.book.files.iter().any(|f| f.id == file), GONE)?;
                need((1..=MAX_EMAILS).contains(&emails.len()), "Invite between 1 and 50 people at a time.")?;
                let code = self.book.invite_to_file(&file, emails.clone(), access);
                self.save_book();
                self.tell(net, &ToMember::InvitedToFile { file, emails, code });
            }
            ToTeam::CancelInvite { code } => {
                need(owner, OWNER)?;
                self.book.cancel_invite(&code);
                self.save_book();
            }
            ToTeam::SetFileAccess { file, person, access } => {
                need(owner, OWNER)?;
                self.book.set_file_access(&person, &file, access);
                self.rights_changed();
            }
            ToTeam::AskToEdit { file } => {
                if self.book.ask(member, &file) {
                    self.save_book();
                }
            }
            ToTeam::AnswerAsk { file, person, allow } => {
                need(owner, OWNER)?;
                if self.book.answer(&person, &file, allow) {
                    self.rights_changed();
                    if !allow {
                        let nets = self.peers.iter().filter(|(_, p)| p.member == person && p.file.is_none());
                        nets.for_each(|(net, _)| self.tell(*net, &ToMember::Refused { file: file.clone() }));
                    }
                }
            }
            ToTeam::Redeem { code } => {
                need(self.book.redeem(member, &code), "This link was turned off. Ask for a new one.")?;
                self.rights_changed();
            }
        }
        Ok(())
    }

    fn kick(&mut self, which: impl Fn(u32, &Peer) -> bool) {
        let nets: Vec<u32> = self.peers.iter().filter(|(n, p)| which(**n, p)).map(|(n, _)| *n).collect();
        for net in nets {
            self.host.kick(net);
            if let Some(room) = self.peers.remove(&net).and_then(|p| p.file).and_then(|f| self.rooms.get_mut(&f)) {
                room.leave(&self.host, net);
            }
        }
        self.changed = true;
    }
}

fn file_name(name: &str) -> String {
    let n: String = name.chars().filter(|c| !c.is_control()).take(120).collect();
    Some(n.trim().to_string()).filter(|n| !n.is_empty()).unwrap_or_else(|| "Untitled".into())
}
