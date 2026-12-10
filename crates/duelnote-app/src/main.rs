#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[allow(dead_code)] // Used once the live pipeline is wired to the window.
mod bridge;

fn main() {
    duelnote_ui::run();
}
