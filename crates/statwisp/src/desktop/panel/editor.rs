use super::{
    super::{Capabilities, Capability},
    Command, Frame, Palette,
    layout::Row,
};
use crate::updater::{self, CURRENT};
use accesskit::Role;
use std::{borrow::Cow, path::Path};

use statwisp::i18n::{Labels, Language};
#[cfg(any(target_os = "linux", target_os = "windows"))]
use statwisp::settings::MAX_GPU_INDEX;
use statwisp::settings::{
    Draft, MAX_INTERVAL, MAX_OPACITY, MIN_INTERVAL, MIN_OPACITY, OverlaySize, Settings,
};
use sysinfo::Networks;

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Edit {
    Interval(i64),
    #[cfg(any(target_os = "linux", target_os = "windows"))]
    Gpu(i32),
    Opacity(i8),
    Language(Language),
    Size(OverlaySize),
    #[cfg(not(target_os = "windows"))]
    Visibility,
    #[cfg(target_os = "macos")]
    AllSpaces,
    #[cfg(target_os = "macos")]
    CompactMenuBar,
    AutoCheck,
    Pin,
    ClickThrough,
    All,
    Interface(usize),
}

pub(in crate::desktop) struct Editor {
    pub draft: Draft,
    pub dirty: bool,
    interfaces: Vec<String>,
    path: String,
    notice: &'static str,
}

impl Editor {
    pub fn new(settings: &Settings, path: &Path, notice: &'static str) -> Self {
        let mut interfaces = settings.interfaces().to_vec();
        if let Ok(networks) = Networks::new_with_refreshed_list() {
            interfaces.extend(
                networks
                    .keys()
                    .filter_map(|name| name.to_str())
                    .filter(|name| !name.trim().is_empty())
                    .map(str::to_owned),
            );
        }
        interfaces.sort();
        interfaces.dedup();
        Self {
            draft: settings.draft().clone(),
            dirty: false,
            interfaces,
            path: path.display().to_string(),
            notice,
        }
    }

    pub fn edit(&mut self, edit: Edit, active: &Settings) {
        let sampling = &mut self.draft.sampling;
        let overlay = &mut self.draft.overlay;
        match edit {
            Edit::Interval(delta) => {
                sampling.interval_ms = sampling
                    .interval_ms
                    .saturating_add_signed(delta)
                    .clamp(MIN_INTERVAL, MAX_INTERVAL)
            }
            Edit::Opacity(delta) => {
                overlay.opacity_percent = overlay
                    .opacity_percent
                    .saturating_add_signed(delta)
                    .clamp(MIN_OPACITY, MAX_OPACITY)
            }
            #[cfg(any(target_os = "linux", target_os = "windows"))]
            Edit::Gpu(delta) => {
                sampling.gpu_index = sampling
                    .gpu_index
                    .map_or(0, |index| index + 1)
                    .saturating_add_signed(delta)
                    .min(MAX_GPU_INDEX + 1)
                    .checked_sub(1);
            }
            Edit::Language(language) => self.draft.language = language,
            Edit::Size(size) => overlay.size = size,
            #[cfg(not(target_os = "windows"))]
            Edit::Visibility => overlay.visible = !overlay.visible,
            Edit::ClickThrough => overlay.click_through = !overlay.click_through,
            #[cfg(target_os = "macos")]
            Edit::AllSpaces => self.draft.macos.all_spaces = !self.draft.macos.all_spaces,
            #[cfg(target_os = "macos")]
            Edit::CompactMenuBar => {
                self.draft.macos.compact_menu_bar = !self.draft.macos.compact_menu_bar
            }
            Edit::AutoCheck => self.draft.updates.auto_check = !self.draft.updates.auto_check,
            Edit::Pin => overlay.always_on_top = !overlay.always_on_top,
            Edit::All => sampling.interfaces.clear(),
            Edit::Interface(index) => {
                let Some(name) = self.interfaces.get(index) else {
                    return;
                };
                if sampling.interfaces.contains(name) {
                    sampling.interfaces.retain(|n| n != name);
                } else {
                    sampling.interfaces.push(name.clone());
                }
            }
        }
        self.update_dirty(active);
    }

    pub fn update_dirty(&mut self, active: &Settings) {
        self.dirty = &self.draft != active.draft();
        self.notice = if self.dirty {
            self.draft.language.labels().unsaved
        } else {
            ""
        };
    }

    pub fn draw(&self, f: &mut Frame, p: &Palette, error: Option<&str>, caps: Capabilities) {
        let l = self.draft.language.labels();
        let overlay = &self.draft.overlay;
        let sampling = &self.draft.sampling;
        let version = format!("StatWisp v{CURRENT}");
        let path = path_label(&self.path, f.size.width);
        let (body, mut footer) = f.dialog(
            p,
            l.settings,
            if self.notice.is_empty() {
                &version
            } else {
                self.notice
            },
            error.unwrap_or(&path),
            error.is_some(),
        );
        if let Some(access) = &mut f.access {
            access.root.set_language(self.draft.language.key());
            access.root.set_description(error.unwrap_or(&self.path));
        }
        let languages =
            Language::ALL.map(|language| (language.labels().name, Edit::Language(language)));
        let sizes = OverlaySize::ALL.map(|size| (size.label(l), Edit::Size(size)));
        let interval = sampling.interval_ms;
        let opacity = overlay.opacity_percent;
        #[cfg(any(target_os = "linux", target_os = "windows"))]
        let gpu = sampling.gpu_index;
        let mut fields = vec![
            Field::Section(l.monitoring),
            Field::Stepper(
                l.sampling_interval,
                format!("{interval} ms"),
                (Edit::Interval(-500), interval > MIN_INTERVAL),
                (Edit::Interval(500), interval < MAX_INTERVAL),
            ),
            #[cfg(any(target_os = "linux", target_os = "windows"))]
            Field::Stepper(
                l.gpu_index,
                gpu.map_or_else(|| l.automatic.to_owned(), |i| format!("GPU {i}")),
                (Edit::Gpu(-1), gpu.is_some()),
                (Edit::Gpu(1), gpu != Some(MAX_GPU_INDEX)),
            ),
            Field::Action(l.displayed_metrics, l.edit, Command::Metrics),
            Field::Section(l.appearance),
            Field::Choices(l.language, &languages, Edit::Language(self.draft.language)),
            Field::Choices(l.overlay_size, &sizes, Edit::Size(overlay.size)),
            if caps.opacity.available() {
                Field::Stepper(
                    l.opacity,
                    format!("{opacity}%"),
                    (Edit::Opacity(-5), opacity > MIN_OPACITY),
                    (Edit::Opacity(5), opacity < MAX_OPACITY),
                )
            } else {
                Field::Unavailable(l.opacity, caps.opacity)
            },
            Field::Toggle(l.pin, overlay.always_on_top, Edit::Pin, caps.pin),
            #[cfg(not(target_os = "windows"))]
            Field::Toggle(
                l.startup,
                overlay.visible,
                Edit::Visibility,
                if caps.tray {
                    Capability::Available
                } else {
                    Capability::MissingTray
                },
            ),
            #[cfg(target_os = "macos")]
            Field::Toggle(
                l.all_spaces,
                self.draft.macos.all_spaces,
                Edit::AllSpaces,
                Capability::Available,
            ),
            #[cfg(target_os = "macos")]
            Field::Toggle(
                l.compact,
                self.draft.macos.compact_menu_bar,
                Edit::CompactMenuBar,
                Capability::Available,
            ),
            Field::Toggle(
                l.click_through,
                overlay.click_through,
                Edit::ClickThrough,
                caps.click_through,
            ),
            Field::Section(l.updates),
        ];
        if updater::configured() {
            fields.extend([
                Field::Action(&version, l.check_updates, Command::CheckUpdates),
                Field::Toggle(
                    l.auto_check,
                    self.draft.updates.auto_check,
                    Edit::AutoCheck,
                    Capability::Available,
                ),
            ]);
        } else {
            fields.push(Field::Hint(l.updates_unconfigured));
        }
        fields.push(Field::Interfaces(sampling.interfaces.is_empty()));
        let mut list = f.list(p, body, fields.len() + self.interfaces.len(), None);
        for (i, field) in fields.iter().enumerate() {
            field.draw(&mut list.row(p, i), p, l);
        }
        for (i, name) in self.interfaces.iter().enumerate() {
            let mut row = list.row(p, fields.len() + i);
            let selected = sampling.interfaces.contains(name);
            row.control(
                row.bounds,
                name,
                Command::Edit(Edit::Interface(i)),
                selected,
                true,
                |node| {
                    node.set_role(Role::CheckBox);
                    node.set_toggled(selected.into());
                },
            );
        }

        let save = footer.take_right((footer.2 / 4).min(98));
        let back = footer.take_right((footer.2 / 3).min(98));
        let reload = footer.take_left(112);
        f.button(p, reload, l.reload, Command::Reload, false);
        f.button(
            p,
            back,
            if self.dirty { l.discard } else { l.back },
            Command::Back,
            false,
        );
        f.button(p, save, l.save, Command::Save, true);
    }
}

fn path_label(path: &str, width: u32) -> Cow<'_, str> {
    let budget = (width.saturating_sub(36) / 7).max(4) as usize;
    let count = path.chars().count();
    if count <= budget {
        return path.into();
    }
    let prefix = budget / 3;
    let suffix = budget - prefix - 1;
    path.chars()
        .take(prefix)
        .chain(['…'])
        .chain(path.chars().skip(count - suffix))
        .collect::<String>()
        .into()
}

enum Field<'a> {
    Section(&'a str),
    Action(&'a str, &'a str, Command),
    Stepper(&'a str, String, (Edit, bool), (Edit, bool)),
    Choices(&'a str, &'a [(&'a str, Edit)], Edit),
    Toggle(&'a str, bool, Edit, Capability),
    Unavailable(&'a str, Capability),
    Hint(&'a str),
    Interfaces(bool),
}

fn reason(capability: Capability, l: &Labels) -> &'static str {
    match capability {
        Capability::Available => "",
        Capability::MissingTray => l.requires_tray,
        Capability::MissingInputShape => l.requires_input_shape,
        Capability::MissingCompositor => l.requires_compositor,
        Capability::Wayland => l.wayland,
        Capability::Unsupported => l.unsupported,
    }
}

impl Field<'_> {
    fn draw(&self, row: &mut Row<'_>, p: &Palette, l: &Labels) {
        let mut area = row.bounds;
        let control_width = (area.2 * 3 / 5).min(242);
        match *self {
            Self::Section(name) => {
                row.label(area, name, p.accent);
                row.report(|| name.to_owned());
            }
            Self::Hint(text) => {
                row.label(area, text, p.muted);
                row.report(|| text.to_owned());
            }
            Self::Action(title, label, cmd) => {
                let action = area.take_right(if cmd == Command::Metrics {
                    100
                } else {
                    control_width
                });
                row.label(area, title, p.text);
                row.control(action, label, cmd, false, true, |node| {
                    node.set_label(format!("{title} · {label}"));
                });
            }
            Self::Stepper(title, ref value, minus, plus) => {
                let mut center = area.take_right(control_width.min(192));
                let left = center.take_left(36);
                let right = center.take_right(36);
                row.label(area, title, p.text);
                row.text(center, value, p.text);
                for (r, symbol, verb, (edit, enabled)) in [
                    (left, "−", l.decrease, minus),
                    (right, "+", l.increase, plus),
                ] {
                    row.control(r, symbol, Command::Edit(edit), false, enabled, |node| {
                        node.set_label(format!("{verb} {title}"));
                        node.set_description(value.as_str());
                    });
                }
            }
            Self::Choices(title, choices, selected) => {
                let group = area.take_right(control_width);
                row.label(area, title, p.text);
                for (i, &(text, edit)) in choices.iter().enumerate() {
                    let cell = group.column(i, choices.len());
                    row.control(
                        cell,
                        text,
                        Command::Edit(edit),
                        edit == selected,
                        true,
                        |node| {
                            node.set_role(Role::RadioButton);
                            node.set_label(format!("{title} · {text}"));
                            node.set_toggled((edit == selected).into());
                        },
                    );
                }
            }
            Self::Toggle(title, value, edit, cap) => {
                if cap.available() {
                    let button = area.take_right(64);
                    row.label(area, title, p.text);
                    row.control(
                        button,
                        if value { l.on } else { l.off },
                        Command::Edit(edit),
                        value,
                        true,
                        |node| {
                            node.set_role(Role::Switch);
                            node.set_label(title);
                            node.set_toggled(value.into());
                        },
                    );
                } else {
                    let action = match edit {
                        Edit::ClickThrough if value => Some(l.disable),
                        #[cfg(not(target_os = "windows"))]
                        Edit::Visibility if !value => Some(l.enable),
                        _ => None,
                    };
                    if let Some(label) = action {
                        let button = area.take_right(74);
                        row.control(button, label, Command::Edit(edit), false, true, |node| {
                            node.set_label(format!("{label} {title}"));
                        });
                    }
                    let why = area.take_right(area.2 / 2);
                    let message = match edit {
                        #[cfg(not(target_os = "windows"))]
                        Edit::Visibility => l.startup_required,
                        _ => reason(cap, l),
                    };
                    row.label(area, title, p.text);
                    row.reason(why, message);
                    row.report(|| format!("{title} · {message}"));
                }
            }
            Self::Unavailable(title, capability) => {
                let why = area.take_right(control_width);
                row.label(area, title, p.text);
                let message = reason(capability, l);
                row.reason(why, message);
                row.report(|| format!("{title} · {message}"));
            }
            Self::Interfaces(all) => {
                let button = area.take_right(64);
                row.label(area, l.interfaces, p.accent);
                row.control(button, l.all, Command::Edit(Edit::All), all, true, |node| {
                    node.set_label(format!("{} · {}", l.interfaces, l.all));
                    node.set_toggled(all.into());
                });
            }
        }
    }
}
