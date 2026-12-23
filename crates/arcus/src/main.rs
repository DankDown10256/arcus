// Without this Windows opens a console beside the window. A debug build keeps it, for the messages.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() -> std::process::ExitCode {
    arcus::run()
}
