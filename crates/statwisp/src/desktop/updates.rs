use super::{Desktop, Event, Native, Options, Proxy};
use crate::updater::{self, Check, Download, Restart, Update};
use serde::{Deserialize, Serialize};
use std::{
    fs, io,
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use tempfile::NamedTempFile;
use winit::{dpi::LogicalSize, event_loop::ActiveEventLoop};

const DAY: Duration = Duration::from_secs(86400);

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Action {
    Install,
    Retry,
    Skip,
    Releases,
    Dismiss,
}

pub(super) enum State {
    Unconfigured,
    Idle,
    Checking,
    Current,
    NoStableRelease,
    Available(Update),
    Downloading(u8),
    Installing,
    Failed(&'static str),
}

pub(super) enum Message {
    Checked(io::Result<Check>),
    Progress(u8),
    Downloaded(io::Result<Download>),
    Installed(io::Result<Restart>),
}

#[derive(Default, Serialize, Deserialize)]
struct History {
    repository: String,
    last_check: u64,
    skipped: Option<String>,
}

fn history_path() -> io::Result<PathBuf> {
    dirs::state_dir()
        .or_else(dirs::data_local_dir)
        .map(|dir| dir.join("statwisp/updates.json"))
        .ok_or_else(|| io::Error::other("No local state directory"))
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

impl History {
    fn load() -> Self {
        let Some(repository) = updater::REPOSITORY else {
            return Self::default();
        };
        history_path()
            .and_then(fs::read)
            .ok()
            .and_then(|data| serde_json::from_slice::<Self>(&data).ok())
            .filter(|history| history.repository.eq_ignore_ascii_case(repository))
            .unwrap_or_else(|| Self {
                repository: repository.to_owned(),
                ..Self::default()
            })
    }

    fn save(&self) -> io::Result<()> {
        let path = history_path()?;
        let parent = path.parent().expect("History directory");
        fs::create_dir_all(parent)?;
        let mut file = NamedTempFile::new_in(parent)?;
        serde_json::to_writer(&mut file, self)?;
        file.persist(path)?;
        Ok(())
    }
}

pub(super) struct Controller {
    pub window: Option<Native>,
    pub state: State,
    pub restart: Option<Restart>,
    history: History,
    next: Instant,
    cancel: Arc<AtomicBool>,
    worker: Option<thread::JoinHandle<()>>,
}

impl Controller {
    pub fn new() -> Self {
        let history = History::load();
        let elapsed = Duration::from_secs(now().saturating_sub(history.last_check));
        Self {
            window: None,
            state: if updater::configured() {
                State::Idle
            } else {
                State::Unconfigured
            },
            restart: None,
            history,
            next: Instant::now() + DAY.saturating_sub(elapsed),
            cancel: Arc::default(),
            worker: None,
        }
    }

    pub fn installing(&self) -> bool {
        matches!(self.state, State::Installing)
    }

    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::Release);
    }

    pub fn stop(&mut self) {
        self.cancel();
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }

    fn start(
        &mut self,
        proxy: &Proxy,
        job: impl FnOnce(&AtomicBool, &Proxy) -> Message + Send + 'static,
    ) {
        self.cancel = Arc::default();
        let cancel = self.cancel.clone();
        let proxy = proxy.clone();
        self.worker = Some(thread::spawn(move || {
            let message = job(&cancel, &proxy);
            let _ = proxy.send_event(Event::Update(message));
        }));
    }

    fn check(&mut self, proxy: &Proxy) {
        if !updater::configured() {
            self.state = State::Unconfigured;
            return;
        }
        self.state = State::Checking;
        self.next = Instant::now() + DAY;
        self.history.last_check = now();
        if let Err(error) = self.history.save() {
            eprintln!("Cannot record update check: {error}");
        }
        self.start(proxy, |cancel, _| Message::Checked(updater::check(cancel)));
    }
}

impl Desktop {
    pub(super) fn update_deadline(&mut self) -> Option<Instant> {
        if !updater::configured()
            || !self.runtime.settings().draft().updates.auto_check
            || self.updates.window.is_some()
            || !matches!(self.updates.state, State::Idle)
        {
            return None;
        }
        if Instant::now() >= self.updates.next {
            self.updates.check(&self.proxy);
        }
        Some(self.updates.next)
    }

    pub(super) fn show_updates(&mut self, el: &ActiveEventLoop) {
        if let Some(native) = &self.updates.window {
            native.window.focus_window();
            return;
        }
        let size = super::panel::fit_display(LogicalSize::new(404, 196), el);
        let labels = self.runtime.settings().draft().language.labels();
        match Native::open(
            el,
            labels.update_title,
            size,
            self.placement.resolve(size, el),
            Options::default(),
            &self.proxy,
        ) {
            Ok(native) => self.updates.window = Some(native),
            Err(e) => eprintln!("Cannot open updates: {e}"),
        }
    }

    pub(super) fn check_updates(&mut self, el: &ActiveEventLoop) {
        self.show_updates(el);
        if matches!(self.updates.state, State::Idle) {
            self.updates.check(&self.proxy);
        }
    }

    pub(super) fn update_action(&mut self, action: Action) {
        let u = &mut self.updates;
        if u.installing() {
            return;
        }
        match action {
            Action::Dismiss | Action::Skip => {
                if action == Action::Skip
                    && let State::Available(update) = &u.state
                {
                    let previous = u.history.skipped.replace(update.version.to_string());
                    if let Err(e) = u.history.save() {
                        u.history.skipped = previous;
                        eprintln!("Cannot skip update: {e}");
                        u.state = State::Failed(
                            self.runtime
                                .settings()
                                .draft()
                                .language
                                .labels()
                                .skip_failed,
                        );
                        if let Some(native) = &u.window {
                            native.request_redraw();
                        }
                        return;
                    }
                }
                u.window = None;
                if matches!(u.state, State::Downloading(_) | State::Checking) {
                    u.cancel();
                } else if updater::configured() {
                    u.state = State::Idle;
                }
            }
            Action::Retry if matches!(u.state, State::Failed(_)) => u.check(&self.proxy),
            Action::Install
                if matches!(u.state, State::Available(_))
                    && !self.editor.as_ref().is_some_and(|e| e.dirty) =>
            {
                let State::Available(update) =
                    std::mem::replace(&mut u.state, State::Downloading(0))
                else {
                    unreachable!()
                };
                u.start(&self.proxy, |cancel, proxy| {
                    Message::Downloaded(updater::download(update, cancel, |percent| {
                        let _ = proxy.send_event(Event::Update(Message::Progress(percent)));
                    }))
                });
            }
            Action::Releases => {
                let Ok(mut url) = updater::releases() else {
                    return;
                };
                if let State::Available(update) = &u.state {
                    url.push_str(&format!("/tag/v{}", update.version));
                }
                if let Err(e) = open::that_detached(url) {
                    eprintln!("Cannot open releases: {e}");
                }
            }
            _ => return,
        }
        if let Some(native) = &self.updates.window {
            native.request_redraw();
        }
    }

    pub(super) fn update_message(&mut self, el: &ActiveEventLoop, message: Message) {
        let u = &mut self.updates;
        if u.cancel.load(Ordering::Acquire) {
            if !matches!(message, Message::Progress(_)) {
                u.state = State::Idle;
                if u.window.is_some() {
                    u.check(&self.proxy);
                }
            }
            return;
        }
        let labels = self.runtime.settings().draft().language.labels();
        let automatic = u.window.is_none();
        let failed = |error: io::Error, text| {
            eprintln!("Update failed: {error}");
            if automatic {
                State::Idle
            } else {
                State::Failed(text)
            }
        };
        u.state = match message {
            Message::Checked(Ok(Check::Available(update))) => {
                if automatic
                    && (!self.runtime.settings().draft().updates.auto_check
                        || u.history.skipped.as_deref() == Some(&update.version.to_string()))
                {
                    State::Idle
                } else {
                    State::Available(update)
                }
            }
            Message::Checked(Ok(_)) if automatic => State::Idle,
            Message::Checked(Ok(Check::Current)) => State::Current,
            Message::Checked(Ok(Check::NoStableRelease)) => State::NoStableRelease,
            Message::Checked(Err(e)) => failed(e, labels.check_failed),
            Message::Progress(n) => State::Downloading(n),
            Message::Downloaded(Err(e)) => failed(e, labels.download_failed),
            Message::Downloaded(Ok(_)) if self.editor.as_ref().is_some_and(|e| e.dirty) => {
                State::Failed(labels.unsaved)
            }
            Message::Downloaded(Ok(download)) => {
                u.start(&self.proxy, move |_, _| {
                    Message::Installed(download.install())
                });
                State::Installing
            }
            Message::Installed(Err(e)) => failed(e, labels.install_failed),
            Message::Installed(Ok(restart)) => {
                u.restart = Some(restart);
                el.exit();
                return;
            }
        };
        if let Some(native) = &u.window {
            native.request_redraw();
        } else if matches!(u.state, State::Available(_)) {
            self.show_updates(el);
        }
    }
}
