//! The stored sign-in to someone else's team.

use super::TeamState;
use dunce_net::Ticket;
use serde_json::{json, Value};
use std::io::Write;
use std::path::Path;

const FILE: &str = "login.json";

pub struct Login {
    pub ticket: Ticket,
    pub token: String,
    pub team: String,
}

impl Login {
    pub fn load(dir: &Path) -> Option<Login> {
        let v: Value = serde_json::from_str(&std::fs::read_to_string(dir.join(FILE)).ok()?).ok()?;
        let text = |k: &str| v[k].as_str().map(str::to_string);
        Some(Login { ticket: Ticket::parse(&text("ticket")?).ok()?, token: text("token")?, team: text("team")? })
    }

    /// Readable only by this user: the token signs in without a password.
    pub fn save(&self, dir: &Path) -> std::io::Result<()> {
        std::fs::create_dir_all(dir)?;
        let path = dir.join(FILE);
        let _ = std::fs::remove_file(&path);
        let mut o = std::fs::OpenOptions::new();
        o.write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut o, 0o600);
        let v = json!({ "ticket": self.ticket.encode(), "token": self.token, "team": self.team });
        o.open(path)?.write_all(v.to_string().as_bytes())
    }
}

impl TeamState {
    pub(super) fn forget_login(&self) {
        if let Some(d) = &self.dir {
            let _ = std::fs::remove_file(d.join(FILE));
        }
    }
}
