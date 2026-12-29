use super::{Desktop, Editor, MetricEdit, Page};
use statwisp::settings::{Draft, Settings};
use std::{fs, io, path::Path};
use winit::event_loop::ActiveEventLoop;

pub(super) fn load(path: &Path, default_if_missing: bool) -> Result<Settings, String> {
    match fs::read_to_string(path) {
        Ok(source) => Settings::parse(&source),
        Err(error) if error.kind() == io::ErrorKind::NotFound && default_if_missing => {
            Settings::defaults()
        }
        Err(error) => Err(error.to_string()),
    }
}

impl Desktop {
    // Shortcuts commit one field without accepting other pending editor changes.
    pub(super) fn save_field<T: Clone>(
        &mut self,
        field: impl Fn(&mut Draft) -> &mut T,
        edit: impl FnOnce(&mut T),
    ) -> Result<bool, String> {
        let active = self.runtime.settings();
        let mut next = active.draft().clone();
        edit(field(&mut next));
        if &next == active.draft() {
            return Ok(false);
        }
        let settings = next.save(&self.path, active)?;
        if let Some(editor) = &mut self.editor {
            field(&mut editor.draft).clone_from(field(&mut next));
            editor.update_dirty(&settings);
        }
        self.runtime.configure(settings);
        Ok(true)
    }

    pub(super) fn metric(&mut self, el: &ActiveEventLoop, edit: MetricEdit) {
        match self.save_field(|draft| &mut draft.metrics, |metrics| edit.apply(metrics)) {
            Ok(false) => return,
            Ok(true) => {
                self.metric_error = None;
                if let Some(native) = &self.main
                    && self.page == Page::Monitor
                {
                    let size = Page::Monitor.window_size(self.runtime.settings(), el);
                    self.placement.remember(&native.window);
                    let _ = native.window.request_inner_size(size);
                    if let Some(pos) = self.placement.resolve(size, el) {
                        native.window.set_outer_position(pos);
                    }
                }
            }
            Err(error) => self.metric_error = Some(error),
        }
        if let Some(native) = &self.metrics {
            native.window.request_redraw();
        }
    }

    pub(super) fn apply_preferences(&mut self, saving: bool) {
        let Some(editor) = &self.editor else { return };
        let result = if saving {
            editor.draft.save(&self.path, self.runtime.settings())
        } else {
            load(&self.path, false)
        };
        let settings = match result {
            Ok(settings) => settings,
            Err(error) => {
                self.error = Some(error);
                return;
            }
        };
        self.error = None;
        self.metric_error = None;
        self.force_interactive = false;
        let labels = settings.draft().language.labels();
        let notice = if saving {
            labels.saved
        } else {
            labels.reloaded
        };
        self.editor = Some(Editor::new(&settings, &self.path, notice));
        let language_changed =
            settings.draft().language != self.runtime.settings().draft().language;
        self.runtime.configure(settings);
        if language_changed {
            if let Some(tray) = &self.tray {
                tray.set_language(labels);
            }
            #[cfg(target_os = "macos")]
            self.install_app_menu();
        }
        if let Some(native) = &self.metrics {
            if language_changed {
                native.window.set_title(labels.metrics_title);
            }
            native.window.request_redraw();
        }
    }
}
