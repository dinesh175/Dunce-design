//! Who belongs to the team: accounts, invites and the list of files, kept in `team.json`.

use super::proto::{Access, Grant, Invited, Person, Shared};
use argon2::{
    password_hash::{rand_core::OsRng, PasswordHash, SaltString},
    Argon2, PasswordHasher as _, PasswordVerifier as _,
};
use dunce_collab::wire::digest;
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, HashMap},
    path::Path,
    time::{Duration, Instant},
};

pub const MIN_PASSWORD: usize = 8;
/// Computers one person can be signed in on; the oldest is signed out beyond this.
const MAX_TOKENS: usize = 10;
/// Accounts in one team: a file's link makes one for everybody who opens it.
const MAX_MEMBERS: usize = 1000;
const MAX_FAILS: u32 = 5;
const LOCKOUT: Duration = Duration::from_secs(60);

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Member {
    pub id: String,
    pub name: String,
    pub owner: bool,
    pub view_only: bool,
    /// Only these files, by id. `None` is the whole team.
    #[serde(default)]
    only: Option<BTreeMap<String, Grant>>,
    /// Argon2 hash. The owner signs in by the key on their own computer and has none.
    password: Option<String>,
    /// SHA-256 of the tokens of the computers signed in.
    tokens: Vec<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Invite {
    code: String,
    view_only: bool,
    /// To this file only, for the people at `emails`.
    #[serde(default)]
    file: Option<String>,
    #[serde(default)]
    emails: Vec<String>,
    /// Accounts it can still let in.
    #[serde(default = "one")]
    left: usize,
}

fn one() -> usize {
    1
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct FileMeta {
    pub id: String,
    pub name: String,
    pub kind: String,
    pub modified: u64,
    /// What anyone with `code` may do.
    #[serde(default)]
    pub anyone: Option<Access>,
    #[serde(default)]
    pub code: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Book {
    pub team: String,
    pub members: Vec<Member>,
    invites: Vec<Invite>,
    pub files: Vec<FileMeta>,
    /// Who asked to edit what: file and member.
    #[serde(default)]
    asks: Vec<(String, String)>,
    /// Wrong passwords in a row, by name.
    #[serde(skip)]
    fails: HashMap<String, (u32, Instant)>,
}

/// 256 random bits as hex.
pub fn secret() -> String {
    dunce_net::generate_secret_key().iter().map(|b| format!("{b:02x}")).collect()
}

fn hash(password: &str) -> Result<String, String> {
    let salt = SaltString::generate(&mut OsRng);
    Argon2::default().hash_password(password.as_bytes(), &salt).map(|h| h.to_string()).map_err(|e| e.to_string())
}

fn matches(password: &str, hash: &str) -> bool {
    PasswordHash::new(hash).is_ok_and(|h| Argon2::default().verify_password(password.as_bytes(), &h).is_ok())
}

fn clean(name: &str) -> String {
    name.chars().filter(|c| !c.is_control()).take(48).collect::<String>().trim().to_string()
}

impl Book {
    pub fn load(path: &Path) -> Result<Option<Book>, String> {
        match std::fs::read(path) {
            Ok(b) => serde_json::from_slice(&b).map(Some).map_err(|e| format!("{} is damaged: {e}", path.display())),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(format!("cannot read {}: {e}", path.display())),
        }
    }

    pub fn save(&self, path: &Path) -> Result<(), String> {
        let json = serde_json::to_vec_pretty(self).map_err(|e| e.to_string())?;
        crate::save_atomic(path, &json)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600));
        }
        Ok(())
    }

    pub fn member(&self, id: &str) -> Option<&Member> {
        self.members.iter().find(|m| m.id == id)
    }

    fn by_name(&mut self, name: &str) -> Option<&mut Member> {
        let name = name.to_lowercase();
        self.members.iter_mut().find(|m| m.name.to_lowercase() == name)
    }

    pub fn person(&self, m: &Member, online: bool) -> Person {
        Person { id: m.id.clone(), name: m.name.clone(), owner: m.owner, view_only: m.view_only, online, guest: m.only.is_some() }
    }

    /// The owner's account signs in with `token`, which stays on their computer.
    pub fn set_owner(&mut self, name: &str, token: &str) {
        let name = Some(clean(name)).filter(|n| !n.is_empty()).unwrap_or_else(|| "Owner".into());
        let tokens = vec![digest(token.as_bytes())];
        match self.members.iter_mut().find(|m| m.owner) {
            Some(m) => m.tokens = tokens,
            None => self.members.push(Member { id: secret()[..16].into(), name, owner: true, view_only: false, only: None, password: None, tokens }),
        }
    }

    pub fn invite(&mut self, view_only: bool) -> String {
        let code = secret()[..32].to_string();
        self.invites.push(Invite { code: code.clone(), view_only, file: None, emails: vec![], left: 1 });
        code
    }

    pub fn invite_to_file(&mut self, file: &str, emails: Vec<String>, access: Access) -> String {
        let code = secret()[..32].to_string();
        let left = emails.len();
        self.invites.push(Invite { code: code.clone(), view_only: access == Access::View, file: Some(file.into()), emails, left });
        code
    }

    pub fn cancel_invite(&mut self, code: &str) {
        self.invites.retain(|i| i.code != code);
    }

    pub fn invited(&self, file: &str) -> Vec<Invited> {
        let of = self.invites.iter().filter(|i| i.file.as_deref() == Some(file));
        of.map(|i| Invited { code: i.code.clone(), emails: i.emails.clone(), access: if i.view_only { Access::View } else { Access::Edit } }).collect()
    }

    /// Turning the link off throws its code away, so that links sent earlier stay dead.
    pub fn set_anyone(&mut self, file: &str, access: Option<Access>) -> bool {
        let Some(f) = self.files.iter_mut().find(|f| f.id == file) else { return false };
        f.anyone = access;
        match access {
            None => f.code.clear(),
            Some(_) if f.code.is_empty() => f.code = secret()[..32].to_string(),
            Some(_) => {}
        }
        true
    }

    /// What `member` may do with `file`; `None` keeps them out.
    pub fn access(&self, member: &str, file: &str) -> Option<Access> {
        let f = self.files.iter().find(|f| f.id == file)?;
        let m = self.member(member)?;
        match &m.only {
            None => Some(if m.view_only { Access::View } else { Access::Edit }),
            Some(files) => match files.get(file)? {
                Grant::Link => f.anyone,
                Grant::Own(a) => Some(*a),
            },
        }
    }

    /// Notes that `member` wants to edit. Only for someone who may view the file.
    pub fn ask(&mut self, member: &str, file: &str) -> bool {
        let ask = (file.to_string(), member.to_string());
        let new = self.access(member, file) == Some(Access::View) && !self.asks.contains(&ask);
        if new {
            self.asks.push(ask);
        }
        new
    }

    /// Takes the request away; `allow` lets the person edit: the file, or everything when they have
    /// the whole team.
    pub fn answer(&mut self, member: &str, file: &str, allow: bool) -> bool {
        let n = self.asks.len();
        self.asks.retain(|(f, m)| f != file || m != member);
        let asked = self.asks.len() < n;
        if asked && allow {
            if self.is_guest(member) {
                self.set_file_access(member, file, Some(Access::Edit));
            } else {
                self.set_view_only(member, false);
            }
        }
        asked
    }

    pub fn asks(&self, file: &str) -> Vec<String> {
        self.asks.iter().filter(|(f, _)| f == file).map(|(_, m)| m.clone()).collect()
    }

    /// Drops requests of people who got what they wanted, or lost the file.
    pub fn drop_old_asks(&mut self) {
        let asks = std::mem::take(&mut self.asks);
        self.asks = asks.into_iter().filter(|(f, m)| self.access(m, f) == Some(Access::View)).collect();
    }

    pub fn is_guest(&self, member: &str) -> bool {
        self.member(member).is_none_or(|m| m.only.is_some())
    }

    /// The people who have `file` without having the whole team.
    pub fn shared(&self, file: &str) -> Vec<Shared> {
        let grant = |m: &Member| m.only.as_ref().and_then(|o| o.get(file).copied());
        self.members.iter().filter_map(|m| grant(m).map(|grant| Shared { person: m.id.clone(), grant })).collect()
    }

    /// Changes what a person who has only some files may do with one. Someone left with no file is
    /// removed.
    pub fn set_file_access(&mut self, id: &str, file: &str, access: Option<Access>) {
        let Some(files) = self.members.iter_mut().find(|m| m.id == id).and_then(|m| m.only.as_mut()) else { return };
        match access {
            Some(a) if files.contains_key(file) => _ = files.insert(file.into(), Grant::Own(a)),
            Some(_) => {}
            None => _ = files.remove(file),
        }
        self.members.retain(|m| m.only.as_ref().is_none_or(|o| !o.is_empty()));
    }

    /// Forgets a removed file: its link, its invites and who had it.
    pub fn remove_file(&mut self, file: &str) {
        self.files.retain(|f| f.id != file);
        self.invites.retain(|i| i.file.as_deref() != Some(file));
        for files in self.members.iter_mut().filter_map(|m| m.only.as_mut()) {
            files.remove(file);
        }
        self.members.retain(|m| m.only.as_ref().is_none_or(|o| !o.is_empty()));
    }

    /// Whether `code` is an invite or a file's link.
    fn good(&self, code: &str) -> bool {
        self.invites.iter().any(|i| i.code == code) || self.linked(code).is_some()
    }

    fn linked(&self, code: &str) -> Option<String> {
        self.files.iter().find(|f| f.anyone.is_some() && !f.code.is_empty() && f.code == code).map(|f| f.id.clone())
    }

    /// Gives `member` what `code` stands for. Spends an invite only when it brings something new.
    pub fn redeem(&mut self, member: &str, code: &str) -> bool {
        let linked = self.linked(code);
        let invite = self.invites.iter().position(|i| i.code == code);
        let Some(m) = self.members.iter_mut().find(|m| m.id == member) else { return false };
        let Some(only) = &mut m.only else { return linked.is_some() || invite.is_some() };
        if let Some(file) = linked {
            only.entry(file).or_insert(Grant::Link);
            return true;
        }
        let Some(i) = invite else { return false };
        let access = if self.invites[i].view_only { Access::View } else { Access::Edit };
        match &self.invites[i].file {
            Some(file) if only.get(file) == Some(&Grant::Own(access)) => return true,
            Some(file) => _ = only.insert(file.clone(), Grant::Own(access)),
            None => {
                m.only = None;
                m.view_only = access == Access::View;
            }
        }
        self.invites[i].left = self.invites[i].left.saturating_sub(1);
        if self.invites[i].left == 0 {
            self.invites.remove(i);
        }
        true
    }

    /// Who holds this token.
    pub fn by_token(&self, token: &str) -> Option<&Member> {
        let d = digest(token.as_bytes());
        self.members.iter().find(|m| m.tokens.contains(&d))
    }

    /// Signs in by password, creating the account when `invite` is good and the name is new.
    /// Returns the member's id and the token for their computer.
    pub fn login(&mut self, invite: Option<&str>, name: &str, password: &str) -> Result<(String, String), String> {
        const WRONG: &str = "That name and password do not match.";
        let name = clean(name);
        if name.is_empty() {
            return Err("Enter your name.".into());
        }
        let key = name.to_lowercase();
        if let Some((n, at)) = self.fails.get(&key) {
            if *n >= MAX_FAILS && at.elapsed() < LOCKOUT {
                return Err("Too many wrong passwords. Try again in a minute.".into());
            }
        }
        let invited = invite.filter(|c| self.good(c));
        let token = secret();
        let stored = digest(token.as_bytes());
        if let Some(m) = self.by_name(&name) {
            if m.password.as_deref().is_some_and(|h| matches(password, h)) {
                m.tokens.push(stored);
                let extra = m.tokens.len().saturating_sub(MAX_TOKENS);
                m.tokens.drain(..extra);
                let id = m.id.clone();
                self.fails.remove(&key);
                if let Some(code) = invited {
                    self.redeem(&id, code);
                }
                return Ok((id, token));
            }
            if invited.is_some() {
                return Err("Someone on this team already uses that name. Choose another one.".into());
            }
            self.fail(key);
            return Err(WRONG.into());
        }
        let Some(code) = invited else {
            if invite.is_some() {
                return Err(
                    "This link was already used or turned off. If you used it, log in with the name and password you chose. Otherwise ask for a new link."
                        .into(),
                );
            }
            self.fail(key);
            return Err(WRONG.into());
        };
        if password.chars().count() < MIN_PASSWORD {
            return Err(format!("Choose a password of at least {MIN_PASSWORD} characters."));
        }
        if self.members.len() >= MAX_MEMBERS {
            return Err("This team is full.".into());
        }
        let password = Some(hash(password)?);
        let id = secret()[..16].to_string();
        self.members.push(Member { id: id.clone(), name, owner: false, view_only: false, only: Some(BTreeMap::new()), password, tokens: vec![stored] });
        self.redeem(&id, code);
        Ok((id, token))
    }

    fn fail(&mut self, key: String) {
        self.fails.retain(|_, (_, at)| at.elapsed() < LOCKOUT);
        let n = self.fails.get(&key).map_or(0, |(n, _)| *n);
        self.fails.insert(key, (n + 1, Instant::now()));
    }

    pub fn set_view_only(&mut self, id: &str, view_only: bool) -> bool {
        self.members.iter_mut().find(|m| m.id == id && !m.owner).map(|m| m.view_only = view_only).is_some()
    }

    pub fn remove(&mut self, id: &str) -> bool {
        let n = self.members.len();
        self.members.retain(|m| m.id != id || m.owner);
        self.members.len() < n
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_invite_makes_one_account_which_then_signs_in_by_password() {
        let mut b = Book::default();
        b.set_owner("Dana", "owner-token");
        assert!(b.by_token("owner-token").unwrap().owner);
        let code = b.invite(true);
        assert!(b.login(Some(&code), "Ana", "short").unwrap_err().contains("at least"));
        assert!(b.login(Some(&code), "dana", "long enough").unwrap_err().contains("already uses"));
        let (id, token) = b.login(Some(&code), "Ana", "long enough").unwrap();
        assert!(b.member(&id).unwrap().view_only);
        assert_eq!(b.by_token(&token).unwrap().id, id);
        // the invite is spent, but its link still finds the account
        assert!(b.login(Some(&code), "Eve", "long enough").unwrap_err().contains("already used"));
        assert_eq!(b.login(Some(&code), "ana", "long enough").unwrap().0, id);
        assert_eq!(b.login(None, "Ana", "long enough").unwrap().0, id);
        let json = serde_json::to_string(&b).unwrap();
        assert!(!json.contains("long enough") && !json.contains(&token) && !json.contains("owner-token"));
        assert!(b.remove(&id) && b.by_token(&token).is_none());
        let owner = b.members[0].id.clone();
        assert!(!b.remove(&owner), "the owner stays");
    }

    #[test]
    fn guessing_locks_the_name_and_the_owner_has_no_password() {
        let mut b = Book::default();
        b.set_owner("Dana", "t");
        assert!(b.login(None, "Dana", "").is_err());
        let code = b.invite(false);
        b.login(Some(&code), "Ana", "long enough").unwrap();
        for _ in 0..5 {
            assert!(b.login(None, "Ana", "wrong guess").unwrap_err().contains("do not match"));
        }
        assert!(b.login(None, "Ana", "long enough").unwrap_err().contains("Too many"));
    }

    #[test]
    fn a_link_gives_one_file_and_an_invite_by_email_outlives_it() {
        let mut b = Book::default();
        b.set_owner("Dana", "t");
        for id in ["f1", "f2"] {
            b.files.push(FileMeta { id: id.into(), name: id.into(), kind: "Design".into(), modified: 0, anyone: None, code: String::new() });
        }
        assert!(b.login(Some(""), "Eve", "long enough").is_err(), "no code is not a link");
        assert!(b.set_anyone("f1", Some(Access::View)));
        let code = b.files[0].code.clone();
        // a link works for any number of people, and only for its file
        let (ana, _) = b.login(Some(&code), "Ana", "long enough").unwrap();
        let (bob, _) = b.login(Some(&code), "Bob", "long enough").unwrap();
        assert_eq!((b.access(&ana, "f1"), b.access(&ana, "f2")), (Some(Access::View), None));
        // an invite is used up by as many people as it was sent to
        let mail = b.invite_to_file("f1", vec!["bob@example.com".into()], Access::Edit);
        assert!(b.redeem(&bob, &mail) && !b.redeem(&ana, &mail) && b.invited("f1").is_empty());
        // the link follows its setting, the invite does not
        b.set_anyone("f1", Some(Access::Edit));
        assert_eq!(b.access(&ana, "f1"), Some(Access::Edit));
        b.set_anyone("f1", None);
        assert_eq!((b.access(&ana, "f1"), b.access(&bob, "f1")), (None, Some(Access::Edit)));
        b.set_anyone("f1", Some(Access::View));
        assert!(!b.redeem(&bob, &code) && b.login(Some(&code), "Eve", "long enough").is_err(), "the old link stays dead");
        // an invite to the team opens everything
        let team = b.invite(false);
        assert!(b.redeem(&bob, &team));
        assert_eq!((b.access(&bob, "f2"), b.is_guest(&bob)), (Some(Access::Edit), false));
        // asking to edit, refused and then allowed
        b.set_file_access(&ana, "f1", Some(Access::View));
        assert!(b.ask(&ana, "f1") && !b.ask(&ana, "f1") && !b.ask(&ana, "f2") && !b.ask(&bob, "f1"));
        assert!(b.answer(&ana, "f1", false) && !b.answer(&ana, "f1", true), "nothing left to allow");
        assert_eq!(b.access(&ana, "f1"), Some(Access::View));
        b.ask(&ana, "f1");
        assert!(b.answer(&ana, "f1", true));
        assert_eq!(b.access(&ana, "f1"), Some(Access::Edit));
        b.set_file_access(&ana, "f1", None);
        assert!(b.member(&ana).is_none() && b.member(&bob).is_some());
    }
}
