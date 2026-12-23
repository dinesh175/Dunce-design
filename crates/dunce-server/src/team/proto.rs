//! What a member's app and the team server say to each other.

use serde::{Deserialize, Serialize};

/// `dunce://team/<ticket>` or, for someone new, `dunce://team/<ticket>/<invite code>`.
pub const TEAM_SCHEME: &str = "dunce://team/";

/// Shown when connecting ([`dunce_net::GuestOptions::credentials`]).
#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum Credentials {
    /// By name and password; `invite` creates the account when the name is new.
    Login { invite: Option<String>, name: String, password: String },
    /// Signed in before. `file` opens that file; without it the connection shows the team.
    Token { token: String, file: Option<String> },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Person {
    pub id: String,
    pub name: String,
    pub owner: bool,
    /// May look but not edit.
    pub view_only: bool,
    pub online: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FileInfo {
    pub id: String,
    pub name: String,
    /// `Design`, `Board` or `Deck`.
    pub kind: String,
    /// Milliseconds since 1970.
    pub modified: u64,
    /// Names of the people in it now.
    pub here: Vec<String>,
}

/// Server to member, on the connection that shows the team.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum ToMember {
    /// First message. `token` signs this computer in from now on (only after a password login).
    Welcome {
        team: String,
        you: Person,
        token: Option<String>,
    },
    /// The whole list, whenever something changed.
    State {
        files: Vec<FileInfo>,
        people: Vec<Person>,
    },
    /// The file asked for with [`ToTeam::Create`] is there.
    Created {
        id: String,
    },
    /// Answer to [`ToTeam::Invite`].
    Invite {
        code: String,
    },
    Error(String),
}

/// Member to server.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum ToTeam {
    /// Adds a file; `doc` is a `.dunce` document.
    Create {
        name: String,
        doc: String,
    },
    RenameFile {
        id: String,
        name: String,
    },
    /// Moves the file to the server's `removed` folder. Owner only, like everything below.
    RemoveFile {
        id: String,
    },
    Invite {
        view_only: bool,
    },
    SetViewOnly {
        person: String,
        view_only: bool,
    },
    RemovePerson {
        person: String,
    },
}

/// Splits a team link into its ticket and invite code.
pub fn parse_link(text: &str) -> Option<(dunce_net::Ticket, Option<String>)> {
    let flat: String = text.chars().filter(|c| !c.is_whitespace()).collect();
    if !flat.get(..TEAM_SCHEME.len())?.eq_ignore_ascii_case(TEAM_SCHEME) {
        return None;
    }
    let mut parts = flat[TEAM_SCHEME.len()..].split('/');
    let ticket = dunce_net::Ticket::parse(parts.next()?).ok()?;
    let code = parts.next().filter(|c| !c.is_empty()).map(str::to_ascii_lowercase);
    Some((ticket, code))
}

pub fn link(ticket: &dunce_net::Ticket, code: Option<&str>) -> String {
    let mut s = format!("{TEAM_SCHEME}{}", ticket.encode());
    if let Some(c) = code {
        s.push('/');
        s.push_str(c);
    }
    s
}
