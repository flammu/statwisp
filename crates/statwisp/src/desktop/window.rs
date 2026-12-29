use super::{
    Capabilities, Command, Options, Renderer,
    panel::{Frame, ROOT, Scroll, Semantics, Target},
    render::Renderer as _,
};
use accesskit::{Action, ActionData, ScrollUnit, TreeId};
use accesskit_winit::{Adapter, WindowEvent as AccessEvent};
use std::{error::Error, rc::Rc};
use winit::{
    dpi::{LogicalSize, PhysicalPosition},
    event::{ElementState, MouseButton, MouseScrollDelta, WindowEvent},
    event_loop::ActiveEventLoop,
    keyboard::{Key, ModifiersState, NamedKey},
    window::{Window, WindowLevel},
};

pub(super) struct Native {
    adapter: Option<Adapter>,
    access: Option<Box<Semantics>>,
    pub window: Rc<Window>,
    pub renderer: Renderer,
    #[cfg(target_os = "macos")]
    occluded: bool,
    hits: Vec<Target>,
    cursor: PhysicalPosition<f64>,
    pressed: Option<Command>,
    hover: Option<Command>,
    focus: Option<Command>,
    modifiers: ModifiersState,
    scroll: Scroll,
    scroll_anchor: Option<i32>,
    wheel_pixels: f64,
}

impl Native {
    pub fn open(
        el: &ActiveEventLoop,
        title: &str,
        size: LogicalSize<u32>,
        position: Option<PhysicalPosition<i32>>,
        options: Options,
        proxy: &super::Proxy,
    ) -> Result<Self, Box<dyn Error>> {
        let can_position = Capabilities::can_position(el);
        let mut attrs = Window::default_attributes()
            .with_title(title)
            .with_visible(false)
            .with_decorations(false)
            .with_resizable(false)
            .with_active(options.activate && !options.strip && !options.click_through)
            .with_window_level(if options.pin && can_position {
                WindowLevel::AlwaysOnTop
            } else {
                WindowLevel::Normal
            })
            .with_inner_size(size);
        if can_position && let Some(position) = position {
            attrs = attrs.with_position(position);
        }
        #[cfg(target_os = "windows")]
        {
            use winit::platform::windows::WindowAttributesExtWindows;
            attrs = attrs.with_skip_taskbar(true).with_drag_and_drop(false);
        }
        #[cfg(target_os = "macos")]
        {
            use winit::platform::macos::WindowAttributesExtMacOS;
            attrs = attrs.with_accepts_first_mouse(true);
        }
        let window = Rc::new(el.create_window(attrs)?);
        let renderer = Renderer::new(&window, options)?;
        let adapter = (!options.strip)
            .then(|| Adapter::with_event_loop_proxy(el, &window, proxy.as_ref().clone()));
        if adapter.is_some() {
            window.set_visible(true);
            #[cfg(target_os = "windows")]
            if let Err(error) = renderer.restore_opacity(options.opacity) {
                window.set_visible(false);
                return Err(error.into());
            }
        }
        window.request_redraw();
        Ok(Self {
            adapter,
            access: None,
            window,
            renderer,
            #[cfg(target_os = "macos")]
            occluded: false,
            hits: Vec::new(),
            cursor: PhysicalPosition::new(-1., -1.),
            pressed: None,
            hover: None,
            focus: None,
            modifiers: ModifiersState::default(),
            scroll: Scroll::default(),
            scroll_anchor: None,
            wheel_pixels: 0.,
        })
    }

    pub fn process_event(&mut self, event: &WindowEvent) {
        if let Some(adapter) = &mut self.adapter {
            adapter.process_event(&self.window, event);
        }
    }

    pub fn focused_command(&self) -> Option<Command> {
        self.focus
    }

    pub fn access_event(&mut self, event: AccessEvent) -> Option<Command> {
        self.adapter.as_ref()?;
        let request = match event {
            AccessEvent::InitialTreeRequested => {
                // X11 can map a positioned window without an initial move or resize.
                #[cfg(target_os = "linux")]
                self.process_event(&WindowEvent::Resized(self.window.inner_size()));
                self.access
                    .get_or_insert_with(|| Box::new(Semantics::new()));
                self.window.request_redraw();
                return None;
            }
            AccessEvent::AccessibilityDeactivated => {
                self.access = None;
                return None;
            }
            AccessEvent::ActionRequested(request) if request.target_tree == TreeId::ROOT => request,
            _ => return None,
        };
        let tree = self.access.as_ref()?;
        if request.target_node == ROOT {
            let step = if request.data == Some(ActionData::ScrollUnit(ScrollUnit::Page)) {
                self.scroll.visible as isize
            } else {
                1
            };
            let delta = match request.action {
                Action::ShowContextMenu if tree.context_menu => return Some(self.menu_command()),
                Action::ScrollUp => -step,
                Action::ScrollDown => step,
                _ => return None,
            };
            if self.scroll.shift(delta) {
                self.scrolled();
            }
            return None;
        }
        let cmd = tree.command(request.target_node)?;
        match request.action {
            Action::Focus if self.visible_target(cmd) => {
                self.focus = Some(cmd);
                self.hover = None;
                self.window.focus_window();
                self.request_redraw();
                None
            }
            Action::Click => {
                let cmd = self.activate(cmd)?;
                if matches!(cmd, Command::Metric(_)) {
                    self.focus = Some(cmd);
                }
                Some(cmd)
            }
            _ => None,
        }
    }

    pub fn request_redraw(&self) {
        #[cfg(target_os = "macos")]
        if self.occluded {
            return;
        }
        self.window.request_redraw();
    }

    pub fn draw(&mut self, layout: impl FnOnce(&mut Frame)) {
        let size = self.window.inner_size();
        if size.width == 0 || size.height == 0 {
            return;
        }
        if let Some(tree) = &mut self.access {
            tree.begin();
        }
        let mut f = Frame {
            hover: self.hover,
            focus: self.focus,
            size: size.to_logical(self.window.scale_factor()),
            scroll: self.scroll,
            access: self.access.take(),
            ..Default::default()
        };
        layout(&mut f);
        self.access = f.access;
        if let (Some(tree), Some(adapter)) = (&mut self.access, &mut self.adapter) {
            let update = tree.finish(f.size, self.window.scale_factor(), f.focus, f.scroll);
            adapter.update_if_active(|| update);
        }
        self.hits = f.hits;
        self.scroll = f.scroll;
        self.focus = f.focus;
        if let Some(cmd) = self.focus {
            match self.hits.iter().find(|target| target.command == cmd) {
                None => self.focus = None,
                Some(Target {
                    row: Some(index),
                    rect: None,
                    ..
                }) => {
                    self.scroll.reveal(*index);
                    self.request_redraw();
                }
                _ => {}
            }
        } else if self.scroll_anchor.is_none() {
            self.update_hover();
        }
        if let Err(error) = self.renderer.draw(&self.window, f.paint) {
            eprintln!("Cannot draw window: {error}");
        }
    }

    fn point(&self) -> (i32, i32) {
        let point = self.cursor.to_logical::<f64>(self.window.scale_factor());
        (point.x.floor() as i32, point.y.floor() as i32)
    }

    fn hit(&self) -> Option<Command> {
        let point = self.point();
        self.hits
            .iter()
            .rev()
            .find(|hit| hit.rect.is_some_and(|r| r.contains(point)))
            .map(|hit| hit.command)
    }

    fn visible_target(&self, command: Command) -> bool {
        self.hits
            .iter()
            .any(|hit| hit.command == command && hit.rect.is_some())
    }

    fn activate(&mut self, command: Command) -> Option<Command> {
        if !self.visible_target(command) {
            return None;
        }
        if matches!(command, Command::Metric(_)) {
            // An edit can move or disable several controls before the next redraw.
            for hit in &mut self.hits {
                if hit.row.is_some() {
                    hit.rect = None;
                }
            }
            self.hover = None;
            self.pressed = None;
            self.request_redraw();
        }
        Some(command)
    }

    fn update_hover(&mut self) {
        let hover = self.hit().filter(|cmd| *cmd != Command::Drag);
        if hover != self.hover {
            self.hover = hover;
            self.request_redraw();
        }
    }

    fn navigate(&mut self, backwards: bool) {
        let selected = self
            .hits
            .iter()
            .position(|hit| Some(hit.command) == self.focus);
        let count = self.hits.len();
        for step in 1..=count {
            let i = if backwards {
                (selected.unwrap_or(0) + count - step) % count
            } else {
                (selected.unwrap_or(count - 1) + step) % count
            };
            let target = self.hits[i];
            if target.command == Command::Drag || (selected.is_none() && target.rect.is_none()) {
                continue;
            }
            if let Some(index) = target.row {
                self.scroll.reveal(index);
            }
            self.focus = Some(target.command);
            self.hover = None;
            self.request_redraw();
            break;
        }
    }

    fn scrolled(&mut self) {
        self.focus = None;
        self.pressed = None;
        self.hover = None;
        self.request_redraw();
    }

    fn menu_command(&self) -> Command {
        let mut origin = self.window.inner_position().unwrap_or_default();
        let size = self.window.inner_size();
        origin.x += size.width as i32 / 2;
        origin.y += size.height as i32 / 2;
        Command::Menu(origin)
    }

    fn keyboard(&mut self, key: Key, repeat: bool) -> Option<Command> {
        if !repeat
            && (key == Key::Named(NamedKey::ContextMenu)
                || key == Key::Named(NamedKey::F10) && self.modifiers.shift_key())
        {
            return Some(self.menu_command());
        }
        match key {
            Key::Named(NamedKey::Escape) => return Some(Command::Back),
            Key::Named(NamedKey::Tab) => self.navigate(self.modifiers.shift_key()),
            Key::Named(NamedKey::ArrowUp | NamedKey::ArrowLeft) => self.navigate(true),
            Key::Named(NamedKey::ArrowDown | NamedKey::ArrowRight) => self.navigate(false),
            Key::Named(NamedKey::Enter | NamedKey::Space) if !repeat => {
                return self.activate(self.focus?);
            }
            Key::Named(
                direction
                @ (NamedKey::Home | NamedKey::End | NamedKey::PageUp | NamedKey::PageDown),
            ) => {
                let page = self.scroll.visible as isize;
                let delta = match direction {
                    NamedKey::Home => isize::MIN,
                    NamedKey::End => isize::MAX,
                    NamedKey::PageUp => -page,
                    _ => page,
                };
                if self.scroll.shift(delta) {
                    self.scrolled();
                }
            }
            Key::Character(s)
                if !repeat
                    && s.eq_ignore_ascii_case("s")
                    && (self.modifiers.control_key() || self.modifiers.super_key())
                    && self.hits.iter().any(|h| h.command == Command::Save) =>
            {
                return Some(Command::Save);
            }
            _ => {}
        }
        None
    }

    pub fn input(&mut self, event: WindowEvent) -> Option<Command> {
        match event {
            #[cfg(target_os = "macos")]
            WindowEvent::Occluded(occluded) => {
                self.occluded = occluded;
                if !occluded {
                    self.window.request_redraw();
                }
            }
            WindowEvent::Resized(_) | WindowEvent::ScaleFactorChanged { .. } => {
                self.window.request_redraw()
            }
            WindowEvent::CloseRequested => return Some(Command::Close),
            WindowEvent::Focused(false) => {
                self.pressed = None;
                self.scroll_anchor = None;
                self.modifiers = ModifiersState::default();
            }
            WindowEvent::ModifiersChanged(mods) => self.modifiers = mods.state(),
            WindowEvent::KeyboardInput { event, .. } if event.state.is_pressed() => {
                return self.keyboard(event.logical_key, event.repeat);
            }
            WindowEvent::CursorMoved { position, .. } => {
                self.cursor = position;
                if let Some(anchor) = self.scroll_anchor {
                    if self.scroll.drag_to(self.point().1, anchor) {
                        self.scrolled();
                    }
                    return None;
                }
                self.update_hover();
            }
            WindowEvent::CursorLeft { .. } => {
                self.cursor = PhysicalPosition::new(-1., -1.);
                if self.hover.take().is_some() {
                    self.window.request_redraw();
                }
            }
            WindowEvent::MouseInput {
                button: MouseButton::Left,
                state: ElementState::Pressed,
                ..
            } => {
                if self.focus.take().is_some() {
                    self.request_redraw();
                }
                if let Some(anchor) = self.scroll.drag_anchor(self.point()) {
                    self.scroll_anchor = Some(anchor);
                    if self.scroll.drag_to(self.point().1, anchor) {
                        self.scrolled();
                    }
                    return None;
                }
                self.pressed = self.hit();
                if self.pressed == Some(Command::Drag) {
                    self.pressed = None;
                    let _ = self.window.drag_window();
                }
            }
            WindowEvent::MouseInput {
                button: MouseButton::Left,
                state: ElementState::Released,
                ..
            } => {
                if self.scroll_anchor.take().is_some() {
                    return None;
                }
                let hit = self.hit();
                if self.pressed.take() == hit {
                    return self.activate(hit?);
                }
            }
            WindowEvent::MouseInput {
                button: MouseButton::Right,
                state: ElementState::Released,
                ..
            } => {
                let mut origin = self.window.inner_position().unwrap_or_default();
                origin.x += self.cursor.x as i32;
                origin.y += self.cursor.y as i32;
                return Some(Command::Menu(origin));
            }
            WindowEvent::MouseWheel { delta, .. } => {
                self.wheel_pixels -= match delta {
                    MouseScrollDelta::LineDelta(_, y) => f64::from(y) * Scroll::ROW_HEIGHT,
                    MouseScrollDelta::PixelDelta(pos) => pos.y / self.window.scale_factor(),
                };
                let rows = (self.wheel_pixels / Scroll::ROW_HEIGHT) as isize;
                self.wheel_pixels %= Scroll::ROW_HEIGHT;
                if self.scroll.shift(rows) {
                    self.scrolled();
                }
            }
            _ => {}
        }
        None
    }
}
