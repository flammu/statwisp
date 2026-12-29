use super::{Command, Frame, Labels, Palette, Rect};
use crate::{
    desktop::updates::{Action, State},
    updater::CURRENT,
};

impl Frame {
    pub(in crate::desktop) fn updates(
        &mut self,
        p: &Palette,
        l: &Labels,
        state: &State,
        dirty: bool,
    ) {
        let (w, h) = (self.size.width as i32, self.size.height as i32);
        let width = w - 32;
        self.background(p, w, h);
        if let Some(access) = &mut self.access {
            access.root.set_label(l.update_title);
        }
        self.hit(Rect(0, 0, w, 44), Command::Drag);
        let mut header = Rect(16, 8, width, 28);
        let version = header.take_right(width / 3);
        self.label(header, l.update_title, 16, p.text);
        self.text(version, &format!("v{CURRENT}"), 13, p.muted);
        self.fill(Rect(16, 44, width, 1), p.border);
        let mut heading = Rect(16, 56, width, 30);
        let mut footer = Rect(16, h - 46, width, 30);
        let mut buttons = Vec::with_capacity(4);
        let dismiss = |label| (Rect(w - 124, h - 46, 108, 30), label, Action::Dismiss, true);
        let (title, detail) = match state {
            State::Unconfigured => {
                buttons.push(dismiss(l.done));
                (
                    l.updates_unconfigured.to_owned(),
                    l.updates_build_hint.to_owned(),
                )
            }
            State::Available(update) => {
                let notes = heading.take_right(width * 2 / 5);
                buttons.push((notes, l.release_notes, Action::Releases, false));
                let install = footer.take_right(width * 2 / 5);
                let [skip, later] = footer.columns();
                buttons.push((skip, l.skip_update, Action::Skip, false));
                buttons.push((later, l.later, Action::Dismiss, false));
                let detail = match update.size() {
                    Some(_) if dirty => l.unsaved.to_owned(),
                    Some(size) => {
                        buttons.push((install, l.install_update, Action::Install, true));
                        format!("{:.1} MiB  ·  {}", size as f64 / 1048576., l.restart_hint)
                    }
                    None => l.manual_update.to_owned(),
                };
                (format!("{} v{}", l.available, update.version), detail)
            }
            State::Downloading(percent) => {
                self.fill(Rect(16, 108, width, 5), p.control);
                self.fill(
                    Rect(16, 108, width * i32::from(*percent) / 100, 5),
                    p.accent,
                );
                buttons.push(dismiss(l.cancel));
                (format!("{} {percent}%", l.downloading), String::new())
            }
            State::Installing => (l.installing.to_owned(), l.restart_hint.to_owned()),
            State::Checking | State::Idle => {
                buttons.push(dismiss(l.cancel));
                (l.checking.to_owned(), l.releases.to_owned())
            }
            State::Current | State::NoStableRelease | State::Failed(_) => {
                let done = footer.take_right((width / 3).min(108));
                let releases = footer.take_left(width * 2 / 5);
                buttons.push((releases, l.releases, Action::Releases, false));
                let message = if let State::Failed(reason) = state {
                    buttons.push((footer, l.retry, Action::Retry, false));
                    (l.update_failed.to_owned(), reason.to_string())
                } else if matches!(state, State::NoStableRelease) {
                    (l.no_stable_release.to_owned(), String::new())
                } else {
                    (l.current_version.to_owned(), String::new())
                };
                buttons.push((done, l.done, Action::Dismiss, true));
                message
            }
        };
        if let Some(access) = &mut self.access {
            access.root.set_description(if detail.is_empty() {
                format!("v{CURRENT}")
            } else {
                format!("v{CURRENT} · {detail}")
            });
            if let State::Downloading(percent) = state {
                access.progress(heading, l.downloading, *percent);
            } else {
                access.notice(heading, &title);
            }
        }
        self.label(
            heading,
            &title,
            15,
            if matches!(state, State::Failed(_)) {
                p.danger
            } else {
                p.accent
            },
        );
        self.label(Rect(16, 94, width, 30), &detail, 13, p.text);
        for (rect, label, action, selected) in buttons {
            self.button(p, rect, label, Command::Update(action), selected);
        }
    }
}
