//! Two whole apps on this computer: one is the team's server, the other logs in with the invite link.

use super::*;
use crate::home::Section;
use std::path::PathBuf;
use std::time::{Duration, Instant};

struct Tmp(PathBuf);

impl Tmp {
    fn new(name: &str) -> Tmp {
        let p = std::env::temp_dir().join(format!("dunce_team_ui_{name}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&p);
        Tmp(p)
    }
    fn app(&self) -> Sim {
        std::env::set_var("DUNCE_COLLAB_NETWORK", "loopback");
        Sim::with(Options { home: true, library: Some(self.0.clone()), ..Default::default() })
    }
}

impl Drop for Tmp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn click(s: &mut Sim, name: &str) {
    s.frame(vec![]);
    let r = s.rect_of(name);
    s.click(r.center());
}

fn fill(s: &mut Sim, name: &str, text: &str) {
    click(s, name);
    s.cmd_key(Key::A);
    s.type_text(text);
}

/// Runs both windows until `ok`.
fn until(a: &mut Sim, b: &mut Sim, what: &str, ok: impl Fn(&Sim, &Sim) -> bool) {
    let end = Instant::now() + Duration::from_secs(30);
    while !ok(a, b) {
        assert!(Instant::now() < end, "timed out: {what} ({:?} / {:?})", a.app().team.error(), b.app().team.error());
        a.frame(vec![]);
        b.frame(vec![]);
        std::thread::sleep(Duration::from_millis(5));
    }
    // what was just received is drawn, and forgotten rectangles are not clicked
    a.frame(vec![]);
    b.frame(vec![]);
}

fn draw(s: &mut Sim, at: f32) {
    s.key(Key::R);
    let (a, b) = (s.screen(at, 100.0), s.screen(at + 80.0, 160.0));
    s.mods = Modifiers::COMMAND;
    s.drag(a, b);
    s.mods = Modifiers::NONE;
}

#[test]
fn an_invited_person_logs_in_once_and_works_in_the_same_file() {
    let (da, db) = (Tmp::new("owner"), Tmp::new("member"));
    let (mut a, mut b) = (da.app(), db.app());

    // the owner turns the team on and invites someone
    click(&mut a, "home-team");
    assert_eq!(a.app().home.as_ref().unwrap().section, Section::Team);
    fill(&mut a, "team-new", "Studio");
    click(&mut a, "team-start");
    until(&mut a, &mut b, "the team starts", |a, _| a.app().team.can_add());
    click(&mut a, "team-invite");
    until(&mut a, &mut b, "an invite link", |a, _| a.app().team.invite_link().is_some());
    let link = a.app().team.invite_link().unwrap().to_string();

    // the other person opens it (from a browser or a chat) and chooses a password
    b.shell.app.open_join(Some(link));
    b.frame(vec![]);
    fill(&mut b, "team-name", "Ana");
    fill(&mut b, "team-password", "short");
    click(&mut b, "team-login");
    until(&mut a, &mut b, "a short password is refused", |_, b| b.app().team.error().is_some());
    fill(&mut b, "team-password", "correct horse");
    click(&mut b, "team-login");
    until(&mut a, &mut b, "Ana is in", |_, b| b.app().team.can_add());

    // a new file opens for whoever made it, and shows up for the other
    click(&mut a, "team-new-file");
    until(&mut a, &mut b, "the file is open", |a, _| a.app().collab.team_file());
    until(&mut a, &mut b, "Ana sees the file", |_, b| b.try_rect_of("team-file-Untitled").is_some());
    click(&mut b, "team-file-Untitled");
    until(&mut a, &mut b, "Ana is in the file", |_, b| b.app().collab.team_file());

    // both draw, both see it
    let before = a.count();
    draw(&mut a, 100.0);
    draw(&mut b, 300.0);
    until(&mut a, &mut b, "both drawings on both sides", |a, b| a.count() == before + 2 && b.count() == before + 2);
    until(&mut a, &mut b, "they see each other", |a, b| !a.app().collab.remotes.is_empty() && !b.app().collab.remotes.is_empty());
    assert!(!b.app().has_unsaved_work(), "the team has it");

    // Ana draws and leaves in the same moment: no question asked, nothing lost
    draw(&mut b, 500.0);
    b.shell.app.go_home();
    assert!(b.app().home.is_some() && b.app().dialog.is_none());
    until(&mut a, &mut b, "the last drawing arrives", |a, _| a.count() == before + 3);

    // closing both apps and opening them again: no login, and the work is there
    a.shell.app.team_shutdown();
    b.shell.app.team_shutdown();
    drop((a, b));
    let mut a = da.app();
    let end = Instant::now() + Duration::from_secs(30);
    while !a.app().team.can_add() {
        assert!(Instant::now() < end, "the team is on again by itself");
        a.frame(vec![]);
        std::thread::sleep(Duration::from_millis(5));
    }
    // over the internet a link finds the server by its key; loopback has only the port, which is new
    let login = db.0.join(".team/login.json");
    let mut stored: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&login).unwrap()).unwrap();
    stored["ticket"] = a.app().team.server_ticket().unwrap().into();
    std::fs::write(&login, stored.to_string()).unwrap();
    let mut b = db.app();
    click(&mut b, "home-team");
    until(&mut a, &mut b, "both are back", |a, b| a.app().team.can_add() && b.app().team.can_add());
    until(&mut a, &mut b, "the file is listed", |_, b| b.try_rect_of("team-file-Untitled").is_some());
    click(&mut b, "team-file-Untitled");
    until(&mut a, &mut b, "the file opens", |_, b| b.app().collab.team_file());
    assert_eq!(b.count(), before + 3);

    // the owner removes Ana: out at once, and the stored login is gone
    click(&mut a, "home-team");
    until(&mut a, &mut b, "Ana is listed", |a, _| a.try_rect_of("team-remove-Ana").is_some());
    click(&mut a, "team-remove-Ana");
    assert!(a.app().dialog.is_some(), "asks first");
    a.key(Key::Enter);
    until(&mut a, &mut b, "Ana is out", |_, b| !b.app().collab.team_file() && !b.app().team.can_add());
    until(&mut a, &mut b, "the login is gone", |_, _| !db.0.join(".team/login.json").exists());
}

#[test]
fn a_library_file_can_be_shared_and_the_team_turned_off() {
    let (da, db) = (Tmp::new("share"), Tmp::new("other"));
    let (mut a, mut b) = (da.app(), db.app());
    click(&mut a, "home-team");
    click(&mut a, "team-start");
    until(&mut a, &mut b, "the team starts", |a, _| a.app().team.can_add());
    let file = a.app().home.as_ref().unwrap().snap.files.first().expect("the sample file").clone();
    crate::home::apply(&mut a.shell.app, crate::home::Act::ShareToTeam(file.id));
    let row = format!("team-file-{}", file.name);
    until(&mut a, &mut b, "the file is in the team", |a, _| a.try_rect_of(&row).is_some());
    click(&mut a, &row);
    until(&mut a, &mut b, "it opens", |a, _| a.app().collab.team_file());
    assert_eq!(a.app().doc.name, file.name);
    a.shell.app.go_home();
    click(&mut a, "home-team");
    click(&mut a, "team-leave");
    a.key(Key::Enter);
    until(&mut a, &mut b, "off", |a, _| !a.app().team.can_add());
    assert!(da.0.join(".team/off").exists());
    // stays off after a restart
    drop(a);
    let mut a = da.app();
    click(&mut a, "home-team");
    a.frame(vec![]);
    a.rect_of("team-start");
    assert!(!a.app().team.can_add());
}

#[test]
fn copy_link_shares_the_open_file_and_the_link_opens_only_that_file() {
    let (da, db) = (Tmp::new("open"), Tmp::new("visitor"));
    let (mut a, mut b) = (da.app(), db.app());
    let file = a.app().home.as_ref().unwrap().snap.files.first().expect("the sample file").clone();
    a.shell.app.open_library_file(&file.id);
    let layers = a.count();
    // one click: the team starts, the file goes in, and the link is copied
    click(&mut a, "collab-share");
    click(&mut a, "share-copy");
    until(&mut a, &mut b, "the link is copied", |a, _| a.app().team.share.copied.is_some());
    let link = a.app().team.share.copied.clone().unwrap();
    assert!(a.app().collab.team_file());
    assert_eq!((a.count(), a.app().doc.name.as_str()), (layers, file.name.as_str()));
    // the file it was made from is untouched
    assert!(a.app().lib.as_ref().unwrap().file(&file.id).is_ok());

    // whoever opens it chooses a password and lands in the file
    b.shell.app.open_join(Some(link.clone()));
    b.frame(vec![]);
    fill(&mut b, "team-name", "Gus");
    fill(&mut b, "team-password", "correct horse");
    click(&mut b, "team-login");
    until(&mut a, &mut b, "Gus is in the file", |_, b| b.app().collab.team_file());
    draw(&mut b, 300.0);
    until(&mut a, &mut b, "the drawing arrives", |a, _| a.count() == layers + 1);
    assert!(!b.app().team.can_add(), "the rest of the team is not theirs");

    // the owner lets people with the link only view, then gives Gus more, then takes the file away
    click(&mut a, "share-anyone");
    click(&mut a, "share-anyone-view");
    until(&mut a, &mut b, "viewing only", |_, b| b.app().read_only());
    // the bar above the toolbar; tools that change the file do nothing
    let (bar, tools) = (b.rect_of("access-bar"), b.app().collab.toolbar.unwrap());
    assert!(bar.bottom() < tools.top());
    let n = b.count();
    draw(&mut b, 200.0);
    assert_eq!((b.count(), b.app().tool), (n, crate::canvas::tools::Tool::Move));
    // asked and refused, then asked and allowed
    for (answer, allowed) in [("team-refuse", false), ("team-allow", true)] {
        click(&mut b, "access-action");
        until(&mut a, &mut b, "the owner is asked", |a, _| a.app().team.asks() == 1);
        click(&mut a, answer);
        until(&mut a, &mut b, "answered", |a, b| b.app().read_only() != allowed && a.app().team.asks() == 0 && b.app().team.asks() == 0);
    }
    click(&mut a, "share-people");
    let pick = |a: &mut Sim, row: f32| {
        click(a, "share-access-Gus");
        a.frame(vec![]);
        let r = a.rect_of("share-access-Gus");
        a.click(egui::Pos2::new(r.center().x, r.bottom() + 2.0 + 8.0 + 12.0 + row * 24.0));
    };
    pick(&mut a, 0.0);
    until(&mut a, &mut b, "editing again", |_, b| !b.app().read_only());

    // the same link again, from the home screen: no login, and this time as a prototype
    b.shell.app.open_join(Some(format!("{link}/proto")));
    until(&mut a, &mut b, "the prototype plays", |_, b| b.app().proto.present.is_some());
    b.shell.app.proto.present = None;

    pick(&mut a, 2.0);
    until(&mut a, &mut b, "Gus is out", |_, b| !b.app().collab.team_file());
    // the file stays on screen, locked, and leaving it asks nothing
    let n = b.count();
    draw(&mut b, 200.0);
    assert!(b.app().read_only() && b.count() == n && !b.app().has_unsaved_work());
    click(&mut b, "access-action");
    assert!(b.app().home.is_some() && b.app().dialog.is_none());

    // sharing the original again leads back to the file everybody has
    let shared = a.app().team.server_files();
    click(&mut a, "share-back");
    click(&mut a, "share-close");
    assert!(!a.app().collab.share.open);
    a.shell.app.open_library_file(&file.id);
    click(&mut a, "collab-share");
    a.shell.app.team.share.copied = None;
    click(&mut a, "share-copy");
    until(&mut a, &mut b, "the link again", |a, _| a.app().team.share.copied.is_some());
    assert_eq!((a.app().team.server_files(), a.app().team.share.copied.as_ref()), (shared, Some(&link)));
    // no sessions on the home screen
    a.shell.app.go_home();
    a.frame(vec![]);
    assert!(a.try_rect_of("home-join").is_none());
}

#[test]
fn invite_writes_a_mail_with_a_link_that_works_when_the_open_one_is_off() {
    let (da, db) = (Tmp::new("mail"), Tmp::new("invited"));
    let (mut a, mut b) = (da.app(), db.app());
    let file = a.app().home.as_ref().unwrap().snap.files.first().expect("the sample file").clone();
    a.shell.app.open_library_file(&file.id);
    click(&mut a, "collab-share");
    click(&mut a, "share-anyone");
    click(&mut a, "share-anyone-off");
    fill(&mut a, "share-emails", "ana");
    click(&mut a, "share-invite");
    a.frame(vec![]);
    assert!(!a.app().collab.team_file() && a.app().team.share.mail.is_none(), "not an address");
    fill(&mut a, "share-emails", "ana@example.com");
    click(&mut a, "share-invite");
    until(&mut a, &mut b, "the mail", |a, _| a.app().team.share.mail.is_some());
    let mail = a.app().team.share.mail.clone().unwrap();
    assert!(mail.starts_with("mailto:ana@example.com?subject="), "{mail}");
    let at = mail.find("dunce%3A%2F%2Fteam").expect("the link");
    let link = mail[at..].split("%0D").next().unwrap().replace("%3A", ":").replace("%2F", "/");
    b.shell.app.open_join(Some(link));
    b.frame(vec![]);
    fill(&mut b, "team-name", "Ana");
    fill(&mut b, "team-password", "correct horse");
    click(&mut b, "team-login");
    until(&mut a, &mut b, "Ana is in the file", |_, b| b.app().collab.team_file() && !b.app().read_only());
}
