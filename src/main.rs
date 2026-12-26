#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(windows)]
#[path = "windows/mod.rs"]
mod win;
#[cfg(not(windows))]
use gtk::cairo as graphics;
#[cfg(windows)]
use win::graphics;

#[cfg(windows)]
fn main() {
    win::run();
}

mod art;
mod design;
mod player;
mod queue;
mod spectrum;
mod view;

#[cfg(not(windows))]
mod window;

#[cfg(not(windows))]
use gtk::{gio, glib, prelude::*};
#[cfg(not(windows))]
use queue::Intent;

#[cfg(not(windows))]
const ID: &str = "local.takt.Player";

#[cfg(not(windows))]
fn main() -> glib::ExitCode {
    glib::set_application_name("Такт");
    let app = gtk::Application::new(
        Some(ID),
        gio::ApplicationFlags::HANDLES_OPEN | gio::ApplicationFlags::HANDLES_COMMAND_LINE,
    );
    app.add_main_option(
        "enqueue",
        glib::Char::from(b'e'),
        glib::OptionFlags::NONE,
        glib::OptionArg::None,
        "Добавить файлы или папки в конец очереди",
        None,
    );
    app.connect_startup(|app| {
        gst::init().expect("Не удалось запустить GStreamer");
        let ui = window::Window::new(app);
        app.connect_activate(glib::clone!(
            #[strong]
            ui,
            move |_| ui.present()
        ));
        app.connect_open(glib::clone!(
            #[strong]
            ui,
            move |_, files, _| {
                ui.open(files, Intent::Play);
                ui.present();
            }
        ));
        app.connect_command_line(glib::clone!(
            #[strong]
            ui,
            move |_, line| {
                let append = line.options_dict().contains("enqueue");
                let files: Vec<_> = line
                    .arguments()
                    .into_iter()
                    .skip(1)
                    .skip_while(|arg| arg == "--")
                    .map(|arg| line.create_file_for_arg(arg))
                    .collect();
                if !files.is_empty() {
                    ui.open(&files, if append { Intent::Append } else { Intent::Play });
                }
                if !append || !line.is_remote() || files.is_empty() {
                    ui.present();
                }
                glib::ExitCode::SUCCESS
            }
        ));
        app.connect_shutdown(move |_| ui.shutdown());
    });
    app.run()
}
