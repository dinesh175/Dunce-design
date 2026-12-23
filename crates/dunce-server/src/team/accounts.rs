//! Who belongs to the team: accounts, invites and the list of files, kept in `team.json`.

use super::proto::Person;
use argon2::{
    password_hash::{rand_core::OsRng, PasswordHash, SaltString},
    Argon2, PasswordHasher as _, PasswordVerifier as _,
};
use dunce_collab::wire::digest;
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    path::Path,
    time::{Duration, Instant},
};

pub const MIN_PASSWORD: usize = 8;
/// Computers one person can be signed in on; the oldest is signed out beyond this.
const MAX_TOKENS: usize = 10;
const MAX_FAILS: u32 = 5;
const LOCKOUT: Duration = Duration::from_secs(60);

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Member {
    pub id: String,
    pub name: String,
    pub owner: bool,
    pub view_only: bool,
    /// Argon2 hash. The owner signs in by the key on their own computer and has none.
    password: Option<String>,
    /// SHA-256 of the tokens of the computers signed in.
    tokens: Vec<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Invite {
    code: String,
    view_only: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct FileMeta {
    pub id: String,
    pub name: String,
    pub kind: String,
    pub modified: u64,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Book {
    pub team: String,
    pub members: Vec<Member>,
    invites: Vec<Invite>,
    pub files: Vec<FileMeta>,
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
        Person { id: m.id.clone(), name: m.name.clone(), owner: m.owner, view_only: m.view_only, online }
    }

    /// The owner's account signs in with `token`, which stays on their computer.
    pub fn set_owner(&mut self, name: &str, token: &str) {
        let name = Some(clean(name)).filter(|n| !n.is_empty()).unwrap_or_else(|| "Owner".into());
        let tokens = vec![digest(token.as_bytes())];
        match self.members.iter_mut().find(|m| m.owner) {
            Some(m) => m.tokens = tokens,
            None => self.members.push(Member { id: secret()[..16].into(), name, owner: true, view_only: false, password: None, tokens }),
        }
    }

    pub fn invite(&mut self, view_only: bool) -> String {
        let code = secret()[..32].to_string();
        self.invites.push(Invite { code: code.clone(), view_only });
        code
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
        let invited = invite.and_then(|c| self.invites.iter().position(|i| i.code == c));
        let token = secret();
        let stored = digest(token.as_bytes());
        if let Some(m) = self.by_name(&name) {
            if m.password.as_deref().is_some_and(|h| matches(password, h)) {
                m.tokens.push(stored);
                let extra = m.tokens.len().saturating_sub(MAX_TOKENS);
                m.tokens.drain(..extra);
                let id = m.id.clone();
                self.fails.remove(&key);
                return Ok((id, token));
            }
            if invited.is_some() {
                return Err("Someone on this team already uses that name. Choose another one.".into());
            }
            self.fail(key);
            return Err(WRONG.into());
        }
        let Some(i) = invited else {
            if invite.is_some() {
                return Err("This invite was already used. If it was you, log in with the name and password you chose. Otherwise ask for a new invite.".into());
            }
            self.fail(key);
            return Err(WRONG.into());
        };
        if password.chars().count() < MIN_PASSWORD {
            return Err(format!("Choose a password of at least {MIN_PASSWORD} characters."));
        }
        let password = Some(hash(password)?);
        let view_only = self.invites.remove(i).view_only;
        let id = secret()[..16].to_string();
        self.members.push(Member { id: id.clone(), name, owner: false, view_only, password, tokens: vec![stored] });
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
}
