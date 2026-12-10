#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod backend;
mod bridge;
mod diag;
mod history;
mod live;
mod scan;
mod stats;
mod teams;

use std::rc::Rc;

fn main() {
    duelnote_ui::run(Rc::new(backend::StoreBackend::open_default()));
}
