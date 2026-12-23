//! The browser build has no team: a browser tab can neither be the server nor reach one.

use crate::app::App;
use crate::home::{Act, Dialog, Home};
use egui::{Context, Rect, Ui};

pub const AVAILABLE: bool = false;

#[derive(Default)]
pub struct TeamState;

impl TeamState {
    pub fn can_add(&self) -> bool {
        false
    }
}

pub fn pump(_app: &mut App, _ctx: &Context) {}
pub fn show(_app: &mut App, _h: &mut Home, _ui: &mut Ui, _rect: Rect, _acts: &mut Vec<Act>) {}
pub fn preset(_app: &mut App, _panel: &str) {}
pub fn share_body(_app: &mut App, _ui: &mut Ui, _p: &egui::Painter, _x0: f32, _w: f32, _y: &mut f32) {}
pub fn finish_dialog(_app: &mut App, _d: &Dialog) -> bool {
    false
}
pub fn is_link(_text: &str) -> bool {
    false
}

impl App {
    pub fn open_team_link(&mut self, _link: &str) {}
    pub fn share_to_team(&mut self, _id: &str) {}
    pub fn team_shutdown(&mut self) {}
    pub fn drain_team_file(&mut self, g: crate::collab::GuestState) {
        g.link.leave();
    }
}
