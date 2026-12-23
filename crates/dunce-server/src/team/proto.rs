//! What a member's app and the team server say to each other.

use serde::{Deserialize, Serialize};

/// Starts every team link; see [`TeamLink`].
pub const TEAM_SCHEME: &str = "dunce://team/";

/// Shown when connecting ([`dunce_net::GuestOptions::credentials`]).
#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum Credentials {
    /// By name and password; `invite` creates the account when the name is new.
    Login { invite: Option<String>, name: String, password: String },
    /// Signed in before. `file` opens that file; without it the connection shows the team.
    Token { token: String, file: Option<String> },
}

/// What someone may do with a file.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Access {
    #[default]
    Edit,
    View,
}

/// Where someone's access to one file comes from. People of the whole team need none.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Grant {
    /// The file's link: they can do what the link allows at the moment.
    Link,
    /// Given to them by name.
    Own(Access),
}

/// Someone who has only some of the files.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Shared {
    pub person: String,
    pub grant: Grant,
}

/// An invitation to one file that was not used up yet.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Invited {
    pub code: String,
    pub emails: Vec<String>,
    pub access: Access,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Person {
    pub id: String,
    pub name: String,
    pub owner: bool,
    /// May look but not edit.
    pub view_only: bool,
    pub online: bool,
    /// Has only the files shared with them, not the whole team.
    #[serde(default)]
    pub guest: bool,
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
    /// What the person this is sent to may do with it.
    #[serde(default)]
    pub access: Access,
    /// What anyone with the file's link may do; `None` when the link lets nobody in.
    #[serde(default)]
    pub anyone: Option<Access>,
    /// Makes the file's link work for anyone. Empty when `anyone` is `None`.
    #[serde(default)]
    pub code: String,
    #[serde(default)]
    pub shared: Vec<Shared>,
    /// Only sent to the owner.
    #[serde(default)]
    pub invited: Vec<Invited>,
    /// People who may only view it and asked to edit, by id. The owner gets all, others themselves.
    #[serde(default)]
    pub asks: Vec<String>,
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
    /// Answer to [`ToTeam::InviteToFile`].
    InvitedToFile {
        file: String,
        emails: Vec<String>,
        code: String,
    },
    /// The owner said no to [`ToTeam::AskToEdit`].
    Refused {
        file: String,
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
    /// What anyone with the file's link may do. `None` ends the link; a later one has a new code.
    SetAnyone {
        file: String,
        access: Option<Access>,
    },
    /// Lets as many people in as there are addresses. The answer holds the code to send them.
    InviteToFile {
        file: String,
        emails: Vec<String>,
        access: Access,
    },
    CancelInvite {
        code: String,
    },
    /// For someone who does not have the whole team; `None` takes the file away.
    SetFileAccess {
        file: String,
        person: String,
        access: Option<Access>,
    },
    /// Lets a person who asked edit, or refuses.
    AnswerAsk {
        file: String,
        person: String,
        allow: bool,
    },
    /// Anyone who may only view the file: asks the owner to let them edit.
    AskToEdit {
        file: String,
    },
    /// Anyone: adds the file or team of a link's code to the account already signed in.
    Redeem {
        code: String,
    },
}

/// How a file link opens the file.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LinkView {
    #[default]
    Editor,
    Dev,
    Prototype,
}

/// `dunce://team/<ticket>[/<code>[/<file>[/dev|/proto]]]`, with `-` for no code.
#[derive(Clone, Debug)]
pub struct TeamLink {
    pub ticket: dunce_net::Ticket,
    pub code: Option<String>,
    pub file: Option<String>,
    pub view: LinkView,
}

impl TeamLink {
    pub fn parse(text: &str) -> Option<TeamLink> {
        let flat: String = text.chars().filter(|c| !c.is_whitespace()).collect();
        if !flat.get(..TEAM_SCHEME.len())?.eq_ignore_ascii_case(TEAM_SCHEME) {
            return None;
        }
        let mut parts = flat[TEAM_SCHEME.len()..].split('/');
        let ticket = dunce_net::Ticket::parse(parts.next()?).ok()?;
        let mut part = || parts.next().filter(|c| !c.is_empty() && *c != "-").map(str::to_ascii_lowercase);
        let (code, file) = (part(), part());
        let view = match part().as_deref() {
            Some("dev") => LinkView::Dev,
            Some("proto") => LinkView::Prototype,
            _ => LinkView::Editor,
        };
        Some(TeamLink { ticket, code, file, view })
    }
}

impl std::fmt::Display for TeamLink {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{TEAM_SCHEME}{}", self.ticket.encode())?;
        match (&self.code, &self.file) {
            (Some(c), _) => write!(f, "/{c}")?,
            (None, Some(_)) => f.write_str("/-")?,
            (None, None) => return Ok(()),
        }
        let Some(file) = &self.file else { return Ok(()) };
        write!(f, "/{file}")?;
        match self.view {
            LinkView::Editor => Ok(()),
            LinkView::Dev => f.write_str("/dev"),
            LinkView::Prototype => f.write_str("/proto"),
        }
    }
}
