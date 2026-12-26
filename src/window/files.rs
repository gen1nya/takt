//! Serialize submissions so a small file cannot overtake a folder being scanned.
use super::{Intent, Window, gio, glib, queue};
use crate::{player::Player, view::View};
use gtk::prelude::*;
use std::{cell::RefCell, collections::VecDeque, path::PathBuf, rc::Rc};

enum Selection {
    Files(Vec<PathBuf>),
    Remaining(PathBuf),
}

#[derive(Default)]
pub(super) struct Loader {
    active: RefCell<Option<glib::JoinHandle<()>>>,
    waiting: RefCell<VecDeque<(Selection, Intent)>>,
}

impl Loader {
    pub(super) fn cancel(&self) {
        self.waiting.borrow_mut().clear();
        if let Some(task) = self.active.take() {
            task.abort();
        }
    }
}

impl Window {
    pub fn open(self: &Rc<Self>, files: &[gio::File], intent: Intent) {
        let paths: Vec<_> = files.iter().filter_map(|file| file.path()).collect();
        if paths.is_empty() {
            self.notify("Выберите локальный файл или папку");
            return;
        }
        self.load(Selection::Files(paths), intent);
    }

    pub(super) fn continue_folder(self: &Rc<Self>) {
        if let Some(current) = self.player.borrow().track.as_ref() {
            self.load(Selection::Remaining(current.path.clone()), Intent::Append);
        }
    }

    fn load(self: &Rc<Self>, selection: Selection, intent: Intent) {
        if intent == Intent::Play {
            self.loader.cancel();
        }
        self.loader
            .waiting
            .borrow_mut()
            .push_back((selection, intent));
        if self.loader.active.borrow().is_some() {
            return;
        }
        let weak = Rc::downgrade(self);
        let task = glib::spawn_future_local(async move {
            while let Some(ui) = weak.upgrade() {
                let Some((selection, intent)) = ui.loader.waiting.borrow_mut().pop_front() else {
                    ui.loader.active.take();
                    break;
                };
                let result = gio::spawn_blocking(move || match selection {
                    Selection::Files(paths) => (queue::expand(paths), "Нет доступных аудиофайлов"),
                    Selection::Remaining(path) => {
                        (queue::remaining(&path), "Дальше в папке нет треков")
                    }
                })
                .await;
                match result {
                    Ok((tracks, message)) if tracks.is_empty() => ui.notify(message),
                    Ok((tracks, _)) => ui.submit(tracks, intent),
                    Err(_) => ui.notify("Не удалось прочитать папку"),
                }
            }
        });
        self.loader.active.replace(Some(task));
    }

    fn submit(self: &Rc<Self>, tracks: Vec<PathBuf>, intent: Intent) {
        if intent == Intent::Play {
            let layout = self.view.borrow().layout;
            *self.view.borrow_mut() = View::new(layout);
            self.canvas.set_cursor_from_name(None);
        }
        self.view.borrow_mut().notice = None;
        self.player.borrow_mut().submit(tracks, intent);
        self.refresh();
    }

    pub(super) fn probe_visible(self: &Rc<Self>, v: &mut View, p: &Player) {
        let count = p.upcoming.len();
        // At most one background probe batch, even when scrolling rapidly.
        let visible = v.visible(count);
        v.durations
            .retain(|path, _| visible.clone().any(|i| p.upcoming[i] == *path));
        if self.probing.get() {
            return;
        }
        let missing: Vec<_> = visible
            .map(|i| &p.upcoming[i])
            .filter(|path| !v.durations.contains_key(*path))
            .cloned()
            .collect();
        if missing.is_empty() {
            return;
        }
        self.probing.set(true);
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let results = gio::spawn_blocking(move || {
                missing
                    .into_iter()
                    .map(|path| {
                        let ms = queue::duration(&path);
                        (path, ms)
                    })
                    .collect::<Vec<_>>()
            })
            .await;
            if let Some(ui) = weak.upgrade() {
                ui.probing.set(false);
                if let Ok(rows) = results {
                    ui.view.borrow_mut().durations.extend(rows);
                    ui.sync_panel(&ui.player.borrow());
                    ui.canvas.queue_draw();
                }
            }
        });
    }

    pub(super) fn choose_folder(self: &Rc<Self>, intent: Intent) {
        let dialog = gtk::FileDialog::builder()
            .title(if intent == Intent::Play {
                "Слушать папку"
            } else {
                "Добавить папку в очередь"
            })
            .build();
        let ui = Rc::downgrade(self);
        dialog.select_folder(Some(&self.window), gio::Cancellable::NONE, move |result| {
            if let (Ok(folder), Some(ui)) = (result, ui.upgrade()) {
                ui.open(&[folder], intent);
            }
        });
    }

    pub(super) fn choose(self: &Rc<Self>, intent: Intent) {
        let audio = gtk::FileFilter::new();
        audio.set_name(Some("Аудиофайлы"));
        audio.add_mime_type("audio/*");
        for ext in queue::AUDIO {
            audio.add_suffix(ext);
        }
        let all = gtk::FileFilter::new();
        all.set_name(Some("Все файлы"));
        all.add_pattern("*");
        let filters = gio::ListStore::new::<gtk::FileFilter>();
        filters.extend_from_slice(&[audio.clone(), all]);
        let dialog = gtk::FileDialog::builder()
            .title(if intent == Intent::Play {
                "Открыть аудиофайлы"
            } else {
                "Добавить в очередь"
            })
            .filters(&filters)
            .default_filter(&audio)
            .build();
        let ui = Rc::downgrade(self);
        dialog.open_multiple(Some(&self.window), gio::Cancellable::NONE, move |result| {
            if let (Ok(list), Some(ui)) = (result, ui.upgrade()) {
                let files: Vec<_> = list
                    .iter::<glib::Object>()
                    .filter_map(|item| item.ok()?.downcast::<gio::File>().ok())
                    .collect();
                ui.open(&files, intent);
            }
        });
    }
}
