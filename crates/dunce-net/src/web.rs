//! The browser build has no peer-to-peer transport yet: sessions cannot be started or joined, and
//! every entry point says so. The types match the desktop ones, so the editor code stays the same.

use crate::{JoinError, NetError, Network, PeerId};
use std::convert::Infallible;

const WHY: &str = "live sessions work in the desktop app only for now";

#[derive(Clone, Debug)]
pub struct Ticket {
    pub password_required: bool,
    never: Infallible,
}

impl Ticket {
    pub fn parse(_text: &str) -> Result<Ticket, NetError> {
        Err(NetError::Ticket(WHY.into()))
    }
    pub fn to_link(&self) -> String {
        match self.never {}
    }
}

#[derive(Clone, Debug, Default)]
pub struct HostOptions {
    pub password: Option<String>,
    pub require_approval: bool,
    pub network: Network,
}

#[derive(Debug)]
pub enum HostEvent {
    Ready(Ticket),
    Failed(String),
    JoinRequest { request: u64, name: String },
    PeerJoined { peer: PeerId, name: String },
    PeerLeft { peer: PeerId },
    Message { peer: PeerId, bytes: Vec<u8> },
    Presence { peer: PeerId, bytes: Vec<u8> },
    JoinRefused { name: String, error: JoinError },
}

pub struct Host(Infallible);

impl Host {
    pub fn start(_opts: HostOptions) -> Result<Host, NetError> {
        Err(NetError::Bind(WHY.into()))
    }
    pub fn set_wake(&self, _f: Box<dyn Fn() + Send + Sync>) {
        match self.0 {}
    }
    pub fn drain(&self) -> Vec<HostEvent> {
        match self.0 {}
    }
    pub fn ticket(&self) -> Option<Ticket> {
        match self.0 {}
    }
    pub fn respond(&self, _request: u64, _accept: bool) {
        match self.0 {}
    }
    pub fn send(&self, _peer: PeerId, _bytes: Vec<u8>) -> Result<(), NetError> {
        match self.0 {}
    }
    pub fn send_presence(&self, _peer: PeerId, _bytes: &[u8]) -> Result<(), NetError> {
        match self.0 {}
    }
    pub fn kick(&self, _peer: PeerId) {
        match self.0 {}
    }
    pub fn join_token(&self, _peer: PeerId) -> Option<String> {
        match self.0 {}
    }
    pub fn allow_resume(&self, _token: &str) {
        match self.0 {}
    }
    pub fn revoke_resume(&self, _token: &str) {
        match self.0 {}
    }
    pub fn shutdown(&self) {
        match self.0 {}
    }
}

#[derive(Clone, Debug, Default)]
pub struct GuestOptions {
    pub network: Network,
    pub credentials: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DisconnectReason {
    Kicked,
    HostEnded,
    Left,
    Lost(String),
}

#[derive(Debug)]
pub enum GuestEvent {
    Joined { peer: PeerId },
    JoinFailed(JoinError),
    Message(Vec<u8>),
    Presence(Vec<u8>),
    Disconnected(DisconnectReason),
}

pub struct Guest(Infallible);

impl Guest {
    pub fn join_resume(_ticket: &Ticket, _name: &str, _password: Option<&str>, _opts: GuestOptions, _resume: Option<String>) -> Result<Guest, NetError> {
        Err(NetError::Connect(WHY.into()))
    }
    pub fn set_wake(&self, _f: Box<dyn Fn() + Send + Sync>) {
        match self.0 {}
    }
    pub fn drain(&self) -> Vec<GuestEvent> {
        match self.0 {}
    }
    pub fn send(&self, _bytes: Vec<u8>) -> Result<(), NetError> {
        match self.0 {}
    }
    pub fn send_presence(&self, _bytes: &[u8]) -> Result<(), NetError> {
        match self.0 {}
    }
    pub fn leave(&self) {
        match self.0 {}
    }
}
