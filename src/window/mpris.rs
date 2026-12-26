//! Bridge the existing GApplication session bus to Plasma's media controls.
use super::{ID, Player, Window};
use gtk::{
    gio,
    glib::{self, Variant, clone, variant::ObjectPath},
    prelude::*,
};
use std::{
    cell::{Cell, RefCell},
    collections::BTreeMap,
    rc::Rc,
};

const PATH: &str = "/org/mpris/MediaPlayer2";
const PLAYER: &str = "org.mpris.MediaPlayer2.Player";
type Properties = BTreeMap<&'static str, Variant>;

fn track_path(player: &Player) -> ObjectPath {
    ObjectPath::try_from(format!("{PATH}/Track/{}", player.track_id)).unwrap()
}

fn get(p: &Player, key: &str) -> Variant {
    match key {
        "CanRaise" | "CanQuit" | "CanControl" => true.to_variant(),
        "Identity" => "Такт".to_variant(),
        "DesktopEntry" => ID.to_variant(),
        "SupportedUriSchemes" => ["file"].to_variant(),
        "SupportedMimeTypes" => [
            "audio/mpeg",
            "audio/flac",
            "audio/ogg",
            "audio/mp4",
            "audio/vnd.wave",
            "audio/aac",
            "audio/x-opus+ogg",
            "audio/x-vorbis+ogg",
        ]
        .to_variant(),
        "CanGoNext" => (!p.upcoming.is_empty()).to_variant(),
        "CanGoPrevious" => p.has_previous().to_variant(),
        "CanPlay" | "CanPause" => p.track.is_some().to_variant(),
        "CanSeek" => (p.track.is_some() && p.duration > 0).to_variant(),
        "Rate" | "MinimumRate" | "MaximumRate" => 1.0.to_variant(),
        "Volume" => (if p.muted { 0. } else { p.volume }).to_variant(),
        "LoopStatus" => (if p.repeat { "Track" } else { "None" }).to_variant(),
        "PlaybackStatus" => (if p.playing {
            "Playing"
        } else if p.track.is_none() || p.ended {
            "Stopped"
        } else {
            "Paused"
        })
        .to_variant(),
        "Position" => (p.elapsed as i64 * 1000).to_variant(),
        "Metadata" => {
            let mut tags = Properties::new();
            if let Some(t) = &p.track {
                tags.insert("mpris:trackid", track_path(p).to_variant());
                tags.insert("mpris:length", (p.duration as i64 * 1000).to_variant());
                tags.insert("xesam:title", t.title.to_variant());
                tags.insert("xesam:artist", [&t.artist].to_variant());
                tags.insert("xesam:album", t.album.to_variant());
            }
            tags.to_variant()
        }
        _ => false.to_variant(),
    }
}

fn action(ui: &Rc<Window>, name: &str, args: Variant) {
    match name {
        "Raise" => ui.present(),
        "Quit" => ui.window.close(),
        "OpenUri" => ui.open(
            &[gio::File::for_uri(&args.child_get::<String>(0))],
            super::Intent::Play,
        ),
        _ => {
            let mut p = ui.player.borrow_mut();
            match name {
                "PlayPause" => {
                    let play = !p.playing;
                    p.set_playing(play);
                }
                "Play" => p.set_playing(true),
                "Pause" => p.set_playing(false),
                "Stop" => {
                    ui.loader.cancel();
                    p.stop();
                }
                "Next" => p.next(),
                "Previous" => p.previous(),
                "Seek" => p.offset(args.child_get::<i64>(0) / 1000),
                "SetPosition" if args.child_get::<ObjectPath>(0) == track_path(&p) => {
                    let ms = args.child_get::<i64>(1) / 1000;
                    if ms >= 0 && ms as u64 <= p.duration {
                        p.seek(ms as u64);
                    }
                }
                _ => return,
            }
            drop(p);
            ui.refresh();
        }
    }
}

pub struct Media {
    connection: gio::DBusConnection,
    last: RefCell<Properties>,
    last_seek: Cell<u64>,
}

impl Media {
    pub fn register(ui: &Rc<Window>, connection: gio::DBusConnection) -> Result<Self, glib::Error> {
        let node = gio::DBusNodeInfo::for_xml(include_str!("mpris.xml"))?;
        for interface in node.interfaces() {
            connection
                .register_object(PATH, interface)
                .method_call(clone!(
                    #[weak]
                    ui,
                    move |_, _, _, _, method, args, inv| {
                        inv.return_value(None);
                        action(&ui, method, args);
                    }
                ))
                .property(clone!(
                    #[weak]
                    ui,
                    #[upgrade_or]
                    false.to_variant(),
                    move |_, _, _, _, key| get(&ui.player.borrow(), key)
                ))
                .set_property(clone!(
                    #[weak]
                    ui,
                    #[upgrade_or]
                    false,
                    move |_, _, _, _, key, value| {
                        let mut p = ui.player.borrow_mut();
                        match key {
                            "Volume" => {
                                let Some(v) = value.get::<f64>().filter(|v| v.is_finite()) else {
                                    return false;
                                };
                                p.set_volume(v);
                            }
                            "LoopStatus" => match value.str() {
                                Some("None") => p.repeat = false,
                                Some("Track") => p.repeat = true,
                                _ => return false,
                            },
                            "Rate" => return value.get::<f64>() == Some(1.0),
                            _ => return false,
                        }
                        drop(p);
                        ui.refresh();
                        true
                    }
                ))
                .build()?;
        }
        // The connection and this name live for the lifetime of the single window.
        gio::bus_own_name_on_connection(
            &connection,
            "org.mpris.MediaPlayer2.takt",
            gio::BusNameOwnerFlags::NONE,
            |_, _| {},
            |_, _| {},
        );
        Ok(Self {
            connection,
            last: RefCell::default(),
            last_seek: Cell::new(0),
        })
    }

    pub fn update(&self, p: &Player) {
        let mut last = self.last.borrow_mut();
        let mut changed = Properties::new();
        for key in [
            "PlaybackStatus",
            "LoopStatus",
            "Volume",
            "Metadata",
            "CanPlay",
            "CanPause",
            "CanSeek",
            "CanGoPrevious",
            "CanGoNext",
        ] {
            let value = get(p, key);
            if last.get(key) != Some(&value) {
                last.insert(key, value.clone());
                changed.insert(key, value);
            }
        }
        if !changed.is_empty() {
            let args = (PLAYER, changed, Vec::<String>::new()).to_variant();
            let _ = self.connection.emit_signal(
                None,
                PATH,
                "org.freedesktop.DBus.Properties",
                "PropertiesChanged",
                Some(&args),
            );
        }
        if self.last_seek.replace(p.seek_id) != p.seek_id {
            let args = (p.elapsed as i64 * 1000,).to_variant();
            let _ = self
                .connection
                .emit_signal(None, PATH, PLAYER, "Seeked", Some(&args));
        }
    }
}
