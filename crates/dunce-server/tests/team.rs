//! A team on `Network::Loopback`: invites, sign-in, two people in one file, viewers, removal, restart.

use dunce_collab::wire::{ToGuest, ToHost};
use dunce_collab::{ClientMsg, GuestSession, Role};
use dunce_doc::{Document, Node, NodeId, Rect};
use dunce_net::{Guest, GuestEvent, GuestOptions, JoinError, Network, Ticket};
use dunce_server::team::{Access, Credentials, FileInfo, LinkView, Person, TeamLink, TeamServer, ToMember, ToTeam};
use std::{
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

const T: Duration = Duration::from_secs(20);

fn dir(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("dunce-team-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    d
}

fn start(d: &Path) -> TeamServer {
    TeamServer::start(d, "Studio", "Dana", Network::Loopback).unwrap()
}

fn dial(t: &Ticket, c: &Credentials) -> Result<Guest, JoinError> {
    dial_on(Network::Loopback, t, c)
}

fn dial_on(network: Network, t: &Ticket, c: &Credentials) -> Result<Guest, JoinError> {
    let opts = GuestOptions { network, credentials: Some(serde_json::to_string(c).unwrap()), ..Default::default() };
    Guest::join_blocking(t, "x", None, opts, T).map(|(g, _)| g)
}

fn token(t: &str, file: Option<&str>) -> Credentials {
    Credentials::Token { token: t.into(), file: file.map(str::to_string) }
}

fn login(invite: Option<&str>, name: &str, password: &str) -> Credentials {
    Credentials::Login { invite: invite.map(str::to_string), name: name.into(), password: password.into() }
}

fn why(r: Result<Guest, JoinError>) -> String {
    r.err().expect("refused").to_string()
}

fn wait<R>(g: &Guest, mut f: impl FnMut(ToMember) -> Option<R>) -> R {
    let end = Instant::now() + T;
    while Instant::now() < end {
        if let Some(GuestEvent::Message(b)) = g.recv_timeout(Duration::from_millis(200)) {
            if let Some(r) = f(serde_json::from_slice(&b).unwrap()) {
                return r;
            }
        }
    }
    panic!("timed out");
}

fn state(g: &Guest, ok: impl Fn(&[FileInfo], &[Person]) -> bool) -> (Vec<FileInfo>, Vec<Person>) {
    wait(g, |m| match m {
        ToMember::State { files, people } if ok(&files, &people) => Some((files, people)),
        _ => None,
    })
}

fn tell(g: &Guest, m: &ToTeam) {
    g.send(serde_json::to_vec(m).unwrap()).unwrap();
}

/// What a link holds after it was sent as text.
fn parse(l: &TeamLink) -> (Ticket, Option<String>) {
    let back = TeamLink::parse(&l.to_string()).unwrap();
    assert_eq!((&back.code, &back.file, back.view), (&l.code, &l.file, l.view));
    (back.ticket, back.code)
}

/// An editor without a screen.
struct Editor {
    link: Guest,
    sess: GuestSession,
    doc: Document,
    role: Role,
}

impl Editor {
    fn open(t: &Ticket, tok: &str, file: &str) -> Editor {
        let link = dial(t, &token(tok, Some(file))).unwrap();
        let end = Instant::now() + T;
        let mut role = Role::Editor;
        while Instant::now() < end {
            let Some(GuestEvent::Message(b)) = link.recv_timeout(Duration::from_millis(200)) else { continue };
            match serde_json::from_slice(&b).unwrap() {
                ToGuest::Role(r) => role = r,
                ToGuest::Sync(s) => {
                    let (sess, doc, _) = GuestSession::join(s).unwrap();
                    return Editor { link, sess, doc, role };
                }
                _ => {}
            }
        }
        panic!("no snapshot");
    }

    fn send(&mut self) {
        if let Some(m) = self.sess.local_changes(&self.doc) {
            self.push(m);
        }
    }

    fn push(&self, m: ClientMsg) {
        self.link.send(serde_json::to_vec(&ToHost::Sync(m)).unwrap()).unwrap();
    }

    fn until(&mut self, what: &str, ok: impl Fn(&Editor) -> bool) {
        let end = Instant::now() + T;
        while !ok(self) {
            assert!(Instant::now() < end, "timed out: {what}");
            if let Some(GuestEvent::Message(b)) = self.link.recv_timeout(Duration::from_millis(100)) {
                match serde_json::from_slice(&b).unwrap() {
                    ToGuest::Role(r) => self.role = r,
                    ToGuest::Sync(s) => {
                        for m in self.sess.receive(&mut self.doc, s).out {
                            self.push(m);
                        }
                    }
                    _ => {}
                }
            }
        }
    }

    fn add(&mut self) -> NodeId {
        let id = self.doc.alloc_id();
        let page = self.doc.pages[0];
        self.doc.insert(page, Node::rectangle(id, Rect::new(0.0, 0.0, 10.0, 10.0))).unwrap();
        self.send();
        id
    }
}

fn new_doc() -> String {
    let mut d = Document::new("Shared");
    d.add_page("Page 1");
    d.to_json().unwrap()
}

#[test]
fn people_sign_in_and_edit_together_and_everything_survives_a_restart() {
    let d = dir("together");
    let server = start(&d);
    let owner = dial(&server.local_ticket(), &token(server.owner_token(), None)).unwrap();
    wait(&owner, |m| matches!(m, ToMember::Welcome { you, .. } if you.owner && you.name == "Dana").then_some(()));
    tell(&owner, &ToTeam::Create { name: " Home page ".into(), doc: new_doc() });
    let file = wait(&owner, |m| if let ToMember::Created { id } = m { Some(id) } else { None });
    tell(&owner, &ToTeam::Invite { view_only: false });
    let code = wait(&owner, |m| if let ToMember::Invite { code } = m { Some(code) } else { None });

    // Ana opens the invite link and chooses a password
    let (t, invite) = parse(&TeamLink { ticket: server.ticket(), code: Some(code.clone()), file: None, view: LinkView::Editor });
    assert_eq!(invite.as_deref(), Some(code.as_str()));
    let ana = dial(&t, &login(invite.as_deref(), "Ana", "correct horse")).unwrap();
    let tok = wait(&ana, |m| match m {
        ToMember::Welcome { team, you, token } => {
            assert_eq!((team.as_str(), you.name.as_str(), you.owner), ("Studio", "Ana", false));
            token
        }
        _ => None,
    });
    let (files, people) = state(&ana, |f, p| f.len() == 1 && p.len() == 2);
    assert_eq!((files[0].name.as_str(), files[0].kind.as_str()), ("Home page", "Design"));
    assert!(people.iter().all(|p| p.online));

    // both in one file: each sees what the other draws
    let mut a = Editor::open(&t, &tok, &file);
    let mut o = Editor::open(&server.local_ticket(), server.owner_token(), &file);
    let by_ana = a.add();
    let by_owner = o.add();
    a.until("Ana sees the owner's layer", |e| e.doc.get(by_owner).is_some());
    o.until("the owner sees Ana's layer", |e| e.doc.get(by_ana).is_some());
    state(&owner, |f, _| f[0].here == ["Ana", "Dana"]);

    // the server saves by itself when it stops; accounts and files are still there after
    drop((a, o, ana, owner));
    drop(server);
    let server = start(&d);
    let t = server.ticket();
    let a = Editor::open(&t, &tok, &file);
    assert!(a.doc.get(by_ana).is_some() && a.doc.get(by_owner).is_some());
    assert!(dial(&t, &login(None, "ana", "correct horse")).is_ok(), "another computer signs in by password");
    drop(a);
    drop(server);
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn strangers_viewers_and_removed_people_are_kept_out() {
    let d = dir("rights");
    let server = start(&d);
    let t = server.ticket();
    assert!(why(dial(&t, &login(None, "Eve", "anything at all"))).contains("do not match"));
    assert!(why(dial(&t, &login(Some("0000"), "Eve", "anything at all"))).contains("already used"));
    assert!(why(dial(&t, &token("nonsense", None))).contains("signed out"));
    let plain = Guest::join_blocking(&t, "Eve", None, GuestOptions { network: Network::Loopback, ..Default::default() }, T);
    assert!(plain.err().unwrap().to_string().contains("team"));
    assert!(TeamServer::start(&d, "x", "y", Network::Loopback).is_err(), "one server per folder");

    let owner = dial(&server.local_ticket(), &token(server.owner_token(), None)).unwrap();
    tell(&owner, &ToTeam::Create { name: "Plan".into(), doc: new_doc() });
    let file = wait(&owner, |m| if let ToMember::Created { id } = m { Some(id) } else { None });
    tell(&owner, &ToTeam::Invite { view_only: true });
    let code = wait(&owner, |m| if let ToMember::Invite { code } = m { Some(code) } else { None });
    let vic = dial(&t, &login(Some(&code), "Vic", "correct horse")).unwrap();
    let (tok, id) = wait(&vic, |m| if let ToMember::Welcome { token, you, .. } = m { Some((token.unwrap(), you.id)) } else { None });

    // a viewer cannot manage the team or change files
    for m in [ToTeam::Invite { view_only: false }, ToTeam::RemoveFile { id: file.clone() }, ToTeam::Create { name: "n".into(), doc: new_doc() }] {
        tell(&vic, &m);
        wait(&vic, |m| matches!(m, ToMember::Error(_)).then_some(()));
    }
    let mut v = Editor::open(&t, &tok, &file);
    assert_eq!(v.role, Role::Viewer);
    let layer = v.add();
    let mut o = Editor::open(&server.local_ticket(), server.owner_token(), &file);
    assert!(o.doc.get(layer).is_none());
    // until the owner lets them
    tell(&owner, &ToTeam::SetViewOnly { person: id.clone(), view_only: false });
    v.until("editing is on", |e| e.role == Role::Editor);
    v.until("the refused layer is gone", |e| e.doc.get(layer).is_none());
    let layer = v.add();
    o.until("the layer arrives", |e| e.doc.get(layer).is_some());

    // removed: cut off at once and not let back in
    tell(&owner, &ToTeam::RemovePerson { person: id });
    let end = Instant::now() + T;
    while !matches!(v.link.recv_timeout(Duration::from_millis(100)), Some(GuestEvent::Disconnected(_))) {
        assert!(Instant::now() < end, "still connected");
    }
    assert!(why(dial(&t, &token(&tok, Some(&file)))).contains("signed out"));
    assert!(why(dial(&t, &login(Some(&code), "Vic", "correct horse"))).contains("already used"));
    drop((owner, vic, v, o));
    drop(server);
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn a_file_link_lets_anyone_into_that_file_only() {
    let d = dir("anyone");
    let server = start(&d);
    let owner = dial(&server.local_ticket(), &token(server.owner_token(), None)).unwrap();
    let create = |name: &str| {
        tell(&owner, &ToTeam::Create { name: name.into(), doc: new_doc() });
        wait(&owner, |m| if let ToMember::Created { id } = m { Some(id) } else { None })
    };
    let (file, secret) = (create("Plan"), create("Salaries"));
    tell(&owner, &ToTeam::SetAnyone { file: file.clone(), access: Some(Access::Edit) });
    let code = state(&owner, |f, _| f.iter().any(|f| f.anyone.is_some())).0.iter().find(|f| f.id == file).unwrap().code.clone();
    for view in [LinkView::Editor, LinkView::Dev, LinkView::Prototype] {
        parse(&TeamLink { ticket: server.ticket(), code: None, file: Some(file.clone()), view });
    }
    let (t, code) = parse(&TeamLink { ticket: server.ticket(), code: Some(code), file: Some(file.clone()), view: LinkView::Dev });

    let gus = dial(&t, &login(code.as_deref(), "Gus", "correct horse")).unwrap();
    let (tok, id) = wait(&gus, |m| if let ToMember::Welcome { token, you, .. } = m { Some((token.unwrap(), you.id)) } else { None });
    let (files, _) = state(&gus, |f, _| !f.is_empty());
    assert_eq!(files.iter().map(|f| f.id.as_str()).collect::<Vec<_>>(), [file.as_str()], "the other file is not even listed");
    assert!(why(dial(&t, &token(&tok, Some(&secret)))).contains("no longer have access"));
    for m in [
        ToTeam::Create { name: "n".into(), doc: new_doc() },
        ToTeam::RenameFile { id: secret.clone(), name: "n".into() },
        ToTeam::SetAnyone { file: secret.clone(), access: Some(Access::Edit) },
        ToTeam::InviteToFile { file: secret.clone(), emails: vec!["g@example.com".into()], access: Access::Edit },
        ToTeam::SetFileAccess { file: file.clone(), person: id.clone(), access: Some(Access::Edit) },
    ] {
        tell(&gus, &m);
        wait(&gus, |m| matches!(m, ToMember::Error(_)).then_some(()));
    }

    // the link's setting applies at once to whoever came by it
    let mut g = Editor::open(&t, &tok, &file);
    assert_eq!(g.role, Role::Editor);
    tell(&owner, &ToTeam::SetAnyone { file: file.clone(), access: Some(Access::View) });
    g.until("viewing only", |e| e.role == Role::Viewer);
    // Gus asks to edit: only the owner answers
    tell(&gus, &ToTeam::AskToEdit { file: file.clone() });
    state(&owner, |f, _| f.iter().any(|f| f.asks == [id.clone()]));
    tell(&gus, &ToTeam::AnswerAsk { file: file.clone(), person: id.clone(), allow: true });
    wait(&gus, |m| matches!(m, ToMember::Error(_)).then_some(()));
    tell(&owner, &ToTeam::AnswerAsk { file: file.clone(), person: id.clone(), allow: false });
    wait(&gus, |m| matches!(m, ToMember::Refused { .. }).then_some(()));
    tell(&owner, &ToTeam::SetAnyone { file: file.clone(), access: None });
    let end = Instant::now() + T;
    while !matches!(g.link.recv_timeout(Duration::from_millis(100)), Some(GuestEvent::Disconnected(_))) {
        assert!(Instant::now() < end, "still in the file");
    }
    assert!(why(dial(&t, &token(&tok, Some(&file)))).contains("no longer have access"));
    assert!(why(dial(&t, &login(code.as_deref(), "Eve", "correct horse"))).contains("turned off"));

    // an invitation sent to them works without the link
    tell(&owner, &ToTeam::InviteToFile { file: file.clone(), emails: vec!["gus@example.com".into()], access: Access::Edit });
    let mail = wait(&owner, |m| if let ToMember::InvitedToFile { code, .. } = m { Some(code) } else { None });
    tell(&gus, &ToTeam::Redeem { code: mail });
    state(&gus, |f, _| f.len() == 1 && f[0].access == Access::Edit && f[0].invited.is_empty());
    assert_eq!(Editor::open(&t, &tok, &file).role, Role::Editor);
    drop((owner, gus, g));
    drop(server);
    let _ = std::fs::remove_dir_all(d);
}

/// Needs the internet (the relays and address lookup of iroh): run with `--ignored`.
#[test]
#[ignore]
fn an_invite_link_works_over_the_internet_and_after_a_restart() {
    let d = dir("internet");
    let on = || TeamServer::start(&d, "Studio", "Dana", Network::Internet).unwrap();
    let server = on();
    let owner = dial_on(Network::Internet, &server.local_ticket(), &token(server.owner_token(), None)).unwrap();
    tell(&owner, &ToTeam::Invite { view_only: false });
    let code = wait(&owner, |m| if let ToMember::Invite { code } = m { Some(code) } else { None });
    let (t, invite) = parse(&TeamLink { ticket: server.ticket(), code: Some(code.clone()), file: None, view: LinkView::Editor });
    assert!(t.addr.addrs.iter().all(|a| a.is_relay()) && !t.addr.addrs.is_empty(), "the link holds no address of this computer");
    let ana = dial_on(Network::Internet, &t, &login(invite.as_deref(), "Ana", "correct horse")).unwrap();
    let tok = wait(&ana, |m| if let ToMember::Welcome { token, .. } = m { token } else { None });
    drop((ana, owner));
    drop(server);
    let _server = on();
    let ana = dial_on(Network::Internet, &t, &token(&tok, None)).unwrap();
    wait(&ana, |m| matches!(m, ToMember::Welcome { .. }).then_some(()));
    let _ = std::fs::remove_dir_all(d);
}
