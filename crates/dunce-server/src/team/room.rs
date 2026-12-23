//! One team file while someone is in it: the document, its session and its autosave.

use crate::{store, Wire};
use dunce_collab::wire::{self, encode, HostWire, ToGuest, ToHost};
use dunce_collab::{HostSession, PeerId, Role};
use dunce_doc::Document;
use dunce_net::Host;
use std::{
    collections::BTreeMap,
    path::PathBuf,
    time::{Duration, Instant},
};

const AUTOSAVE: Duration = Duration::from_secs(3);
const BACKUPS: usize = 3;
const BACKUP_EVERY: Duration = Duration::from_secs(600);

/// How long a file nobody is in stays loaded: longer than an editor keeps redialling after a lost
/// connection, so it comes back to the session it knows.
const LINGER: Duration = Duration::from_secs(180);

/// The server's transport, except that holding a session's resume secret never replaces signing in.
struct Gated<'a>(Wire<'a>);

impl HostWire for Gated<'_> {
    fn send(&self, net: u32, bytes: Vec<u8>) {
        self.0.send(net, bytes);
    }
    fn send_presence(&self, net: u32, bytes: &[u8]) {
        self.0.send_presence(net, bytes);
    }
    fn kick(&self, net: u32) {
        self.0.kick(net);
    }
    fn join_token(&self, net: u32) -> Option<String> {
        self.0.join_token(net)
    }
    fn allow_resume(&self, _token: &str) {}
}

pub struct Room {
    path: PathBuf,
    doc: Document,
    sess: HostSession,
    /// Session peer index to transport number.
    peers: BTreeMap<PeerId, u32>,
    presence: BTreeMap<PeerId, Vec<u8>>,
    dirty: bool,
    last_save: Instant,
    last_seen: Instant,
}

impl Room {
    pub fn open(path: PathBuf, name: &str) -> Result<Room, String> {
        let mut doc = dunce_library::load_external(&path).map_err(|e| format!("The file cannot be opened: {e}"))?;
        doc.name = name.to_string();
        let sess = HostSession::new(&mut doc);
        Ok(Room { path, doc, sess, peers: BTreeMap::new(), presence: BTreeMap::new(), dirty: false, last_save: Instant::now(), last_seen: Instant::now() })
    }

    pub fn is_empty(&self) -> bool {
        self.peers.is_empty()
    }

    /// Nobody came back; everything is on disk.
    pub fn done(&self) -> bool {
        self.peers.is_empty() && !self.dirty && self.last_seen.elapsed() > LINGER
    }

    pub fn saved(&self) -> bool {
        !self.dirty
    }

    pub fn save_due(&self, now: bool) -> bool {
        self.dirty && (now || self.last_save.elapsed() >= AUTOSAVE)
    }

    pub fn save(&mut self) -> Result<(), String> {
        self.last_save = Instant::now();
        let json = self.doc.to_json().map_err(|e| format!("cannot serialize: {e}"))?;
        store::rotate_backups(&self.path, BACKUPS, BACKUP_EVERY);
        crate::save_atomic(&self.path, json.as_bytes())?;
        self.dirty = false;
        Ok(())
    }

    fn peer(&self, net: u32) -> Option<PeerId> {
        self.peers.iter().find(|(_, n)| **n == net).map(|(p, _)| *p)
    }

    pub fn join(&mut self, host: &Host, net: u32, role: Role) {
        let wire = Gated(Wire(host));
        let peers = &self.peers;
        let j = wire::admit(&mut self.sess, &wire, &self.doc, net, role, |p| peers.get(&p).copied());
        for bytes in self.presence.values() {
            wire.send_presence(net, bytes);
        }
        self.peers.insert(j.peer, net);
        self.set_role(host, net, role);
    }

    pub fn leave(&mut self, host: &Host, net: u32) {
        let Some(p) = self.peer(net) else { return };
        self.peers.remove(&p);
        self.last_seen = Instant::now();
        self.sess.remove_peer(p);
        self.presence.remove(&p);
        let gone = serde_json::json!({ "peer": p, "name": "", "page": 0, "cursor": null, "sel": [], "view": [0.0, 0.0, 1.0], "gone": true });
        wire::relay(&Wire(host), p, &encode(&gone), self.peers.iter().map(|(p, n)| (*p, *n)));
    }

    pub fn set_role(&mut self, host: &Host, net: u32, role: Role) {
        let Some(p) = self.peer(net) else { return };
        if self.sess.role(p) != Some(role) {
            self.sess.set_role(p, role);
            Wire(host).send(net, encode(&ToGuest::Role(role)));
        }
    }

    pub fn message(&mut self, host: &Host, net: u32, msg: ToHost) {
        let Some(p) = self.peer(net) else { return };
        match msg {
            ToHost::Sync(msg) => {
                let before = self.sess.seq();
                let outs = self.sess.receive(&mut self.doc, p, msg);
                wire::route(&Wire(host), outs, self.peers.iter().map(|(p, n)| (*p, *n)));
                self.dirty |= self.sess.seq() != before;
            }
            // No font system here: every font is "cannot share".
            ToHost::Fonts(keys) => wire::answer_fonts(&Wire(host), net, keys, |_| None),
        }
    }

    /// Passes a cursor on, under the name of the account it belongs to.
    pub fn presence(&mut self, host: &Host, net: u32, name: &str, bytes: &[u8]) {
        let Some(p) = self.peer(net) else { return };
        let Ok(serde_json::Value::Object(mut o)) = serde_json::from_slice(bytes) else { return };
        o.insert("peer".into(), p.into());
        o.insert("name".into(), name.into());
        o.remove("gone");
        let out = encode(&serde_json::Value::Object(o));
        wire::relay(&Wire(host), p, &out, self.peers.iter().map(|(p, n)| (*p, *n)));
        self.presence.insert(p, out);
    }
}
