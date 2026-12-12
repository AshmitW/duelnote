#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod backend;
mod bridge;
mod devices;
mod diag;
mod history;
mod live;
mod scan;
mod stats;
mod teams;

use std::rc::Rc;

fn main() {
    // A crash leaves its reason and place in the diagnostic log, when it's on.
    let default = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let place = info
            .location()
            .map(|l| format!(" at {}:{}", l.file(), l.line()))
            .unwrap_or_default();
        let reason = info
            .payload()
            .downcast_ref::<&str>()
            .map(|s| s.to_string())
            .or_else(|| info.payload().downcast_ref::<String>().cloned())
            .unwrap_or_default();
        let thread = std::thread::current()
            .name()
            .unwrap_or("unnamed")
            .to_string();
        diag::line(&format!("crash in thread {thread}{place}: {reason}"));
        default(info);
    }));
    duelnote_ui::run(Rc::new(backend::StoreBackend::open_default()));
}
