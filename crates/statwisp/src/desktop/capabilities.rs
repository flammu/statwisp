use winit::event_loop::ActiveEventLoop;

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum Capability {
    Available,
    #[default]
    Unsupported,
    Wayland,
    MissingTray,
    MissingInputShape,
    MissingCompositor,
}

impl Capability {
    pub fn available(self) -> bool {
        self == Self::Available
    }
}

#[derive(Clone, Copy)]
pub(super) struct Capabilities {
    pub tray: bool,
    pub click_through: Capability,
    pub pin: Capability,
    pub opacity: Capability,
}

impl Capabilities {
    pub fn can_position(_el: &ActiveEventLoop) -> bool {
        #[cfg(target_os = "linux")]
        {
            use winit::platform::wayland::ActiveEventLoopExtWayland;
            !_el.is_wayland()
        }
        #[cfg(not(target_os = "linux"))]
        true
    }
}

#[derive(Clone, Copy, Default)]
pub(super) struct Platform {
    click_through: Capability,
    pin: Capability,
    opacity: Capability,
}

impl Platform {
    pub fn detect(el: &ActiveEventLoop) -> Self {
        use Capability::*;
        if !Capabilities::can_position(el) {
            return Self {
                click_through: Wayland,
                pin: Wayland,
                opacity: Wayland,
            };
        }
        #[cfg(all(target_os = "linux", feature = "x11"))]
        let (input_shape, composited) = super::x11::capabilities();
        #[cfg(not(all(target_os = "linux", feature = "x11")))]
        let (input_shape, composited) = (true, true);

        Self {
            click_through: if input_shape {
                Available
            } else {
                MissingInputShape
            },
            pin: Available,
            opacity: if composited {
                Available
            } else {
                MissingCompositor
            },
        }
    }

    pub fn effective(self, tray: bool) -> Capabilities {
        Capabilities {
            tray,
            click_through: if !tray && self.click_through.available() {
                Capability::MissingTray
            } else {
                self.click_through
            },
            pin: self.pin,
            opacity: self.opacity,
        }
    }
}
