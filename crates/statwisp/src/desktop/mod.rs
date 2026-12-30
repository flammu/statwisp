mod capabilities;
mod diagnostics;
#[cfg(target_os = "windows")]
mod gdi;
#[cfg(target_os = "linux")]
mod host;
mod instance;
#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
mod panel;
mod placement;
mod preferences;
mod render;
#[cfg(any(test, target_os = "macos", target_os = "windows"))]
mod strip;
#[cfg(target_os = "windows")]
mod taskbar;
mod tray;
mod updates;
mod window;
#[cfg(all(target_os = "linux", feature = "x11"))]
mod x11;
#[cfg(target_os = "windows")]
use gdi::Renderer;
#[cfg(target_os = "linux")]
use linux::Renderer;
#[cfg(target_os = "macos")]
use macos::Renderer;

use capabilities::{Capabilities, Capability, Platform};
use panel::{Edit, Editor, Menu, MetricEdit, Page, Palette};
use placement::Placement;
use statwisp::{runtime::Runtime, settings::Settings, view::View};
use std::{path::PathBuf, sync::Arc, time::Instant};
use tray::Tray;
use window::Native;
use winit::{
    application::ApplicationHandler,
    dpi::{LogicalSize, PhysicalPosition},
    event::WindowEvent,
    event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy},
    keyboard::{Key, NamedKey},
    window::WindowId,
};

type Proxy = Arc<EventLoopProxy<Event>>;

#[derive(Clone, Copy)]
struct Options {
    pin: bool,
    activate: bool,
    click_through: bool,
    strip: bool,
    #[cfg(any(not(target_os = "linux"), feature = "x11"))]
    opacity: u8,
    #[cfg(target_os = "macos")]
    all_spaces: bool,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            pin: true,
            activate: true,
            click_through: false,
            strip: false,
            #[cfg(any(not(target_os = "linux"), feature = "x11"))]
            opacity: 100,
            #[cfg(target_os = "macos")]
            all_spaces: false,
        }
    }
}

impl From<accesskit_winit::Event> for Event {
    fn from(event: accesskit_winit::Event) -> Self {
        Self::Accessibility(Box::new(event))
    }
}

enum Event {
    Accessibility(Box<accesskit_winit::Event>),
    SampleReady,
    Update(updates::Message),
    Command(Command),
    #[cfg(target_os = "linux")]
    StatusHost(bool),
    #[cfg(target_os = "windows")]
    Taskbar(Option<taskbar::Space>),
    #[cfg(target_os = "windows")]
    StatusMenu(PhysicalPosition<i32>),
}

#[cfg(any(target_os = "windows", target_os = "macos"))]
#[derive(Clone, Copy, PartialEq)]
enum Surface {
    Overlay,
    #[cfg(target_os = "windows")]
    Taskbar,
    #[cfg(target_os = "macos")]
    MenuBar,
}

#[derive(Clone, Copy, PartialEq)]
enum Command {
    Drag,
    Done,
    Menu(PhysicalPosition<i32>),
    #[cfg(any(target_os = "windows", target_os = "macos"))]
    SetVisibility(Surface, bool),
    #[cfg(target_os = "macos")]
    ToggleCompact,
    TogglePause,
    ToggleOverlay,
    Close,
    Restore,
    Back,
    Settings,
    CheckUpdates,
    Update(updates::Action),
    Metrics,
    Metric(MetricEdit),
    Edit(Edit),
    Save,
    Reload,
    Quit,
}

pub fn run(path: Option<PathBuf>) -> Result<(), String> {
    let mut builder = EventLoop::<Event>::with_user_event();
    #[cfg(target_os = "macos")]
    {
        use winit::platform::macos::EventLoopBuilderExtMacOS;
        builder.with_default_menu(false);
    }
    let event_loop = builder.build().map_err(|e| e.to_string())?;
    let proxy = Arc::new(event_loop.create_proxy());
    let Some(instance) =
        instance::acquire(&proxy).map_err(|e| format!("Session setup failed: {e}"))?
    else {
        return Ok(());
    };
    let use_defaults = path.is_none();
    let path = match path {
        Some(path) => path,
        None => dirs::config_dir()
            .ok_or("Cannot locate the user configuration directory")?
            .join(if cfg!(target_os = "linux") {
                "statwisp"
            } else {
                "StatWisp"
            })
            .join("statwisp.toml"),
    };
    let (settings, error) = match preferences::load(&path, use_defaults) {
        Ok(settings) => (settings, None),
        Err(error) => {
            eprintln!("{}: {error}", path.display());
            (Settings::defaults()?, Some(error))
        }
    };
    let worker = proxy.clone();
    let runtime = Runtime::start(settings, move || {
        worker.send_event(Event::SampleReady).is_ok()
    })
    .map_err(|e| e.to_string())?;
    let view = View::from_reading(runtime.reading());
    let mut app = Desktop {
        runtime,
        proxy,
        path,
        error,
        view,
        initialized: false,
        updates: updates::Controller::new(),
        placement: Placement::load(),
        platform: Platform::default(),
        diagnostics: diagnostics::Diagnostics::from_env(),
        force_interactive: false,
        tray: None,
        main: None,
        page: Page::Monitor,
        editor: None,
        menu: None,
        metrics: None,
        metric_error: None,
        failure: None,
        renderer_failed: false,
        #[cfg(target_os = "windows")]
        taskbar: taskbar::Taskbar::default(),
        #[cfg(target_os = "linux")]
        observer: None,
        #[cfg(target_os = "macos")]
        app_menu: None,
    };
    event_loop.run_app(&mut app).map_err(|e| e.to_string())?;
    drop(instance);
    if let Some(restart) = app.updates.restart {
        restart.launch().map_err(|e| e.to_string())?;
    }
    app.failure.map_or(Ok(()), Err)
}

struct Desktop {
    runtime: Runtime,
    proxy: Proxy,
    path: PathBuf,
    error: Option<String>,
    view: View,
    initialized: bool,
    updates: updates::Controller,
    placement: Placement,
    platform: Platform,
    diagnostics: Option<Box<diagnostics::Diagnostics>>,
    force_interactive: bool,
    tray: Option<Tray>,
    main: Option<Native>,
    page: Page,
    editor: Option<Editor>,
    menu: Option<(Native, Menu)>,
    metrics: Option<Native>,
    metric_error: Option<String>,
    failure: Option<String>,
    renderer_failed: bool,
    #[cfg(target_os = "windows")]
    taskbar: taskbar::Taskbar,
    #[cfg(target_os = "linux")]
    observer: Option<zbus::Task<()>>,
    #[cfg(target_os = "macos")]
    app_menu: Option<tray_icon::menu::Menu>,
}
impl Desktop {
    fn interactive_window(&mut self, id: WindowId) -> Option<&mut Native> {
        self.main
            .iter_mut()
            .chain(self.metrics.iter_mut())
            .chain(self.updates.window.iter_mut())
            .chain(self.menu.as_mut().map(|(window, _)| window))
            .find(|native| native.window.id() == id)
    }

    fn capabilities(&self) -> Capabilities {
        self.platform.effective(self.tray.is_some())
    }

    #[cfg(target_os = "macos")]
    fn install_app_menu(&mut self) {
        match tray::app_menu(self.runtime.settings().draft().language.labels()) {
            Ok(menu) => self.app_menu = Some(menu),
            Err(e) => eprintln!("App menu unavailable: {e}"),
        }
    }

    fn register(&mut self) {
        match Tray::new(self.runtime.settings().draft().language.labels()) {
            Ok(tray) => self.tray = Some(tray),
            Err(e) => eprintln!("Status item unavailable: {e}"),
        }
    }

    fn hide(&mut self) {
        if let Some(native) = self.main.take()
            && self.page == Page::Monitor
        {
            self.placement.remember(&native.window);
        }
        self.editor = None;
    }

    fn show(&mut self, el: &ActiveEventLoop, page: Page) {
        if let Some(native) = &self.main
            && page == self.page
            && page == Page::Settings
        {
            native.window.focus_window();
            return;
        }
        self.hide();
        self.page = page;
        if page == Page::Settings {
            self.platform = Platform::detect(el);
        }
        let capabilities = self.capabilities();
        let settings = self.runtime.settings();
        let size = page.window_size(settings, el);
        let position = self.placement.resolve(size, el);
        let options = Options {
            pin: capabilities.pin.available() && settings.overlay().always_on_top,
            activate: page != Page::Monitor,
            click_through: page == Page::Monitor
                && capabilities.click_through.available()
                && !self.force_interactive
                && settings.overlay().click_through,
            #[cfg(any(not(target_os = "linux"), feature = "x11"))]
            opacity: if page == Page::Monitor && capabilities.opacity.available() {
                settings.overlay().opacity_percent
            } else {
                100
            },
            #[cfg(target_os = "macos")]
            all_spaces: page == Page::Monitor && settings.draft().macos.all_spaces,
            ..Default::default()
        };
        match Native::open(el, "StatWisp", size, position, options, &self.proxy) {
            Ok(native) => {
                self.renderer_failed = false;
                self.main = Some(native);
                if page == Page::Settings {
                    self.editor = Some(Editor::new(settings, &self.path, ""));
                }
            }
            Err(e) => {
                self.renderer_failed = true;
                if self.tray.is_some() {
                    eprintln!("Overlay unavailable: {e}");
                } else {
                    self.failure = Some(e.to_string());
                    el.exit();
                }
            }
        }
    }

    fn lost_tray(&mut self, el: &ActiveEventLoop) {
        self.tray = None;
        self.menu = None;
        self.force_interactive = true;
        if self.main.is_none() || self.page != Page::Settings {
            self.show(el, Page::Monitor);
        }
    }

    fn refresh(&mut self, el: &ActiveEventLoop, sample: bool) {
        self.runtime.set_tray_available(self.capabilities().tray);
        let mut view = View::from_reading(self.runtime.reading());
        if let Some(tray) = &mut self.tray
            && let Err(e) = tray.update(
                &view,
                self.main.is_some(),
                &self.runtime,
                self.renderer_failed,
            )
        {
            eprintln!("Status update failed: {e}");
            self.lost_tray(el);
            self.runtime.set_tray_available(false);
            view = View::from_reading(self.runtime.reading());
        }
        #[cfg(target_os = "windows")]
        self.taskbar.sync(el, &self.proxy, &self.runtime);
        if let Some(native) = &self.main
            && (!sample
                || (self.page == Page::Monitor
                    && !self
                        .view
                        .matches_metrics(&view, &self.runtime.settings().draft().metrics)))
        {
            native.request_redraw();
        }
        if let Some(native) = &self.metrics
            && self.view.availability_changed(&view)
        {
            native.request_redraw();
        }
        self.view = view;
    }

    fn popup(&mut self, el: &ActiveEventLoop, mut pos: PhysicalPosition<i32>) {
        let menu = Menu::new(self);
        let size = LogicalSize::new(180, menu.height() as u32);
        for monitor in el.available_monitors() {
            let origin = monitor.position();
            let extent = monitor.size();
            let right = origin.x + extent.width as i32;
            let bottom = origin.y + extent.height as i32;
            if (origin.x..right).contains(&pos.x) && (origin.y..bottom).contains(&pos.y) {
                let pixels = size.to_physical::<i32>(monitor.scale_factor());
                pos.x = pos.x.min(right - pixels.width).max(origin.x);
                if pos.y + pixels.height > bottom {
                    pos.y = (pos.y - pixels.height).max(origin.y);
                }
                break;
            }
        }
        match Native::open(
            el,
            self.runtime.settings().draft().language.labels().menu_title,
            size,
            Some(pos),
            Options::default(),
            &self.proxy,
        ) {
            Ok(native) => {
                native.window.focus_window();
                self.menu = Some((native, menu));
            }
            Err(e) => eprintln!("Cannot show menu: {e}"),
        }
    }

    #[cfg(any(target_os = "windows", target_os = "macos"))]
    fn set_visibility(&mut self, el: &ActiveEventLoop, surface: Surface, enabled: bool) {
        let result = match surface {
            Surface::Overlay => self.save_field(|d| &mut d.overlay.visible, |v| *v = enabled),
            #[cfg(target_os = "windows")]
            Surface::Taskbar => self.save_field(|d| &mut d.taskbar.visible, |v| *v = enabled),
            #[cfg(target_os = "macos")]
            Surface::MenuBar => {
                self.save_field(|d| &mut d.macos.compact_menu_bar, |v| *v = !enabled)
            }
        };
        if let Err(error) = result {
            self.error = Some(error);
            self.show(el, Page::Settings);
        } else if surface == Surface::Overlay && self.editor.is_none() {
            if enabled {
                self.force_interactive = false;
                self.show(el, Page::Monitor);
            } else if self.tray.is_some() {
                self.hide();
            }
        }
    }

    fn command(&mut self, el: &ActiveEventLoop, cmd: Command) {
        self.menu = None;
        if self.updates.installing() && matches!(cmd, Command::Quit | Command::Edit(_)) {
            self.show_updates(el);
            return;
        }
        match cmd {
            Command::CheckUpdates => self.check_updates(el),
            Command::Update(action) => self.update_action(action),
            Command::Drag => return,
            Command::Menu(pos) => {
                self.popup(el, pos);
                return;
            }
            Command::Quit => {
                el.exit();
                return;
            }
            Command::TogglePause => self.runtime.toggle_pause(),
            Command::Restore => {
                self.force_interactive = true;
                self.show(
                    el,
                    if self.editor.is_some() {
                        Page::Settings
                    } else {
                        Page::Monitor
                    },
                );
            }
            #[cfg(any(target_os = "windows", target_os = "macos"))]
            Command::SetVisibility(surface, enabled) => self.set_visibility(el, surface, enabled),
            #[cfg(target_os = "macos")]
            Command::ToggleCompact => {
                let compact = self.runtime.settings().draft().macos.compact_menu_bar;
                self.set_visibility(el, Surface::MenuBar, compact);
            }
            #[cfg(target_os = "macos")]
            Command::ToggleOverlay if self.editor.is_none() => {
                self.set_visibility(el, Surface::Overlay, self.main.is_none());
            }
            Command::ToggleOverlay if self.main.is_none() => {
                self.force_interactive = false;
                self.show(el, Page::Monitor);
            }
            Command::Close | Command::ToggleOverlay => {
                if self.tray.is_some() {
                    self.hide();
                } else {
                    self.show(el, Page::ConfirmQuit);
                }
            }
            Command::Back => {
                #[cfg(any(target_os = "windows", target_os = "macos"))]
                if self.tray.is_some() && !self.runtime.settings().overlay().visible {
                    self.hide();
                    self.refresh(el, false);
                    return;
                }
                self.show(el, Page::Monitor);
            }
            Command::Settings => self.show(el, Page::Settings),
            Command::Metrics => {
                if let Some(native) = &self.metrics {
                    native.window.focus_window();
                    return;
                }
                let size = panel::metrics_size(el);
                match Native::open(
                    el,
                    self.runtime
                        .settings()
                        .draft()
                        .language
                        .labels()
                        .metrics_title,
                    size,
                    self.placement.resolve(size, el),
                    Options::default(),
                    &self.proxy,
                ) {
                    Ok(native) => {
                        self.metrics = Some(native);
                        self.metric_error = None;
                    }
                    Err(e) => {
                        self.error = Some(e.to_string());
                        self.show(el, Page::Settings);
                    }
                }
            }
            Command::Done => self.metrics = None,
            Command::Metric(edit) => self.metric(el, edit),
            Command::Edit(edit) => {
                if let Some(editor) = &mut self.editor {
                    editor.edit(edit, self.runtime.settings());
                }
            }
            Command::Save | Command::Reload => self.apply_preferences(cmd == Command::Save),
        }
        if let Some(native) = &self.updates.window {
            native.window.set_title(
                self.runtime
                    .settings()
                    .draft()
                    .language
                    .labels()
                    .update_title,
            );
            native.request_redraw();
        }
        self.refresh(el, false);
    }
}

impl ApplicationHandler<Event> for Desktop {
    fn resumed(&mut self, el: &ActiveEventLoop) {
        self.platform = Platform::detect(el);
        if self.initialized {
            if !self.runtime.paused() {
                self.runtime.restart();
            }
            self.refresh(el, true);
            return;
        }
        self.initialized = true;
        tray::install_handlers(&self.proxy);
        #[cfg(target_os = "macos")]
        self.install_app_menu();
        #[cfg(target_os = "linux")]
        match futures::executor::block_on(host::watch(self.proxy.clone())) {
            Ok(observer) => {
                self.observer = Some(observer);
                self.register();
            }
            Err(e) => eprintln!("Status host monitoring unavailable: {e}"),
        }
        #[cfg(not(target_os = "linux"))]
        self.register();
        if self.error.is_some() {
            self.show(el, Page::Settings);
        } else if self.tray.is_none() || self.runtime.settings().overlay().visible {
            self.show(el, Page::Monitor);
        }
        self.refresh(el, false);
    }

    fn user_event(&mut self, el: &ActiveEventLoop, event: Event) {
        match event {
            Event::Accessibility(event) => {
                let Some(native) = self.interactive_window(event.window_id) else {
                    return;
                };
                let command = native.access_event(event.window_event);
                if let Some((native, menu)) = &mut self.menu
                    && native.window.id() == event.window_id
                    && let Some(focused) = native.focused_command()
                {
                    menu.selected = menu.items.iter().position(|item| item.1 == focused);
                }
                if let Some(cmd) = command {
                    self.command(el, cmd);
                }
            }
            Event::Update(message) => self.update_message(el, message),
            Event::SampleReady => {
                self.runtime.sample_ready(Instant::now());
                if let Some(diagnostics) = &mut self.diagnostics {
                    diagnostics.sample(self.runtime.reading(), Instant::now());
                }
                self.refresh(el, true);
            }
            Event::Command(cmd) => self.command(el, cmd),
            #[cfg(target_os = "linux")]
            Event::StatusHost(available) => {
                if available {
                    if self.tray.is_none() {
                        self.register();
                    }
                } else {
                    self.lost_tray(el);
                }
                self.refresh(el, false);
            }
            #[cfg(target_os = "windows")]
            Event::Taskbar(space) => {
                self.taskbar.space = space;
                self.taskbar.sync(el, &self.proxy, &self.runtime);
            }
            #[cfg(target_os = "windows")]
            Event::StatusMenu(pos) => self.command(el, Command::Menu(pos)),
        }
    }

    fn window_event(&mut self, el: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        if let Some(native) = self.interactive_window(id) {
            native.process_event(&event);
        }
        let capabilities = self.capabilities();
        let settings = self.runtime.settings();
        let p = &Palette::CLASSIC;
        if let Some((native, menu)) = &mut self.menu
            && native.window.id() == id
        {
            match event {
                WindowEvent::RedrawRequested => native.draw(|f| menu.draw(f, p)),
                // X11 reports the initial focus state before the window manager activates the popup.
                #[cfg(all(target_os = "linux", feature = "x11"))]
                WindowEvent::Focused(true) => menu.was_focused = true,
                #[cfg(all(target_os = "linux", feature = "x11"))]
                WindowEvent::Focused(false)
                    if !menu.was_focused
                        && winit::platform::x11::ActiveEventLoopExtX11::is_x11(el) => {}
                // AppKit can queue the initial focus loss before the popup becomes key.
                #[cfg(target_os = "macos")]
                WindowEvent::Focused(false) if native.window.has_focus() => {}
                WindowEvent::Focused(false) | WindowEvent::CloseRequested => self.menu = None,
                WindowEvent::KeyboardInput { event, .. } if event.state.is_pressed() => {
                    match event.logical_key {
                        Key::Named(NamedKey::Escape) => self.menu = None,
                        Key::Named(NamedKey::ArrowDown | NamedKey::ArrowUp) => {
                            menu.cycle(event.logical_key == Key::Named(NamedKey::ArrowDown));
                            native.window.request_redraw();
                        }
                        Key::Named(NamedKey::Enter) => {
                            if let Some(i) = menu.selected {
                                let cmd = menu.items[i].1;
                                self.command(el, cmd);
                            }
                        }
                        _ => {}
                    }
                }
                other => {
                    if matches!(other, WindowEvent::CursorMoved { .. }) {
                        menu.selected = None;
                    }
                    if let Some(cmd) = native.input(other)
                        && !matches!(cmd, Command::Menu(_))
                    {
                        self.command(el, cmd);
                    }
                }
            }
            return;
        }
        if matches!(
            event,
            WindowEvent::MouseInput {
                state: winit::event::ElementState::Pressed,
                ..
            }
        ) {
            self.menu = None;
        }
        #[cfg(target_os = "windows")]
        if let Some(strip) = &mut self.taskbar.window
            && (strip.native.window.id() == id || strip.input.window.id() == id)
        {
            match event {
                WindowEvent::Destroyed => self.taskbar.window = None,
                WindowEvent::RedrawRequested if strip.native.window.id() == id => strip.draw(),
                WindowEvent::RedrawRequested => {}
                other => {
                    if let Some(cmd @ Command::Menu(_)) = strip.native.input(other) {
                        self.command(el, cmd);
                    }
                }
            }
            return;
        }
        if let Some(native) = &mut self.updates.window
            && native.window.id() == id
        {
            if matches!(event, WindowEvent::RedrawRequested) {
                native.draw(|f| {
                    f.updates(
                        p,
                        settings.draft().language.labels(),
                        &self.updates.state,
                        self.editor.as_ref().is_some_and(|e| e.dirty),
                    )
                });
            } else if let Some(cmd) = native.input(event) {
                match cmd {
                    Command::Back | Command::Close => self.update_action(updates::Action::Dismiss),
                    Command::Update(action) => self.update_action(action),
                    _ => {}
                }
            }
            return;
        }
        if let Some(native) = &mut self.metrics
            && native.window.id() == id
        {
            if matches!(event, WindowEvent::RedrawRequested) {
                native.draw(|f| {
                    f.metrics(
                        p,
                        settings.draft(),
                        self.metric_error.as_deref(),
                        &self.view,
                    )
                });
            } else if let Some(cmd) = native.input(event) {
                match cmd {
                    Command::Back | Command::Close | Command::Done => self.metrics = None,
                    Command::Metric(_) => self.command(el, cmd),
                    _ => {}
                }
            }
            return;
        }
        if let Some(native) = &mut self.main
            && native.window.id() == id
        {
            if matches!(event, WindowEvent::RedrawRequested) {
                if self.page == Page::Monitor
                    && let Some(diagnostics) = &mut self.diagnostics
                {
                    diagnostics.redraw();
                }
                native.draw(|f| match self.page {
                    Page::Monitor => f.monitor(p, settings, &self.view),
                    Page::Settings => {
                        if let Some(editor) = &mut self.editor {
                            editor.draw(f, p, self.error.as_deref(), capabilities);
                        }
                    }
                    Page::ConfirmQuit => f.confirm(p, settings.draft().language.labels()),
                });
            } else if let Some(cmd) = native.input(event) {
                match cmd {
                    Command::Back if self.page == Page::Monitor => self.menu = None,
                    Command::Menu(_) if self.page != Page::Monitor => {}
                    _ => self.command(el, cmd),
                }
            }
        }
    }

    fn about_to_wait(&mut self, el: &ActiveEventLoop) {
        if self.runtime.expire(Instant::now()) {
            self.refresh(el, true);
        }
        let next = self.update_deadline();
        let deadline = self.runtime.deadline().into_iter().chain(next).min();
        el.set_control_flow(deadline.map_or(ControlFlow::Wait, ControlFlow::WaitUntil));
    }

    fn exiting(&mut self, _: &ActiveEventLoop) {
        self.updates.stop();
        self.runtime.stop();
        if let Some(diagnostics) = self.diagnostics.take() {
            diagnostics.report(&self.runtime);
        }
        self.tray = None;
        self.hide();
        self.menu = None;
        self.metrics = None;
        #[cfg(target_os = "windows")]
        {
            self.taskbar = taskbar::Taskbar::default();
        }
    }
}
