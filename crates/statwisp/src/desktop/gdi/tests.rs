use super::*;
use crate::desktop::render::Renderer as _;
use winit::{
    application::ApplicationHandler,
    dpi::LogicalSize,
    event::WindowEvent,
    event_loop::{ActiveEventLoop, EventLoop},
    platform::windows::{EventLoopBuilderExtWindows, WindowAttributesExtWindows},
    window::WindowId,
};

#[test]
#[ignore = "requires a Windows desktop session"]
fn hidden_overlay_hit_testing() {
    struct Probe {
        checked: bool,
    }

    impl ApplicationHandler for Probe {
        fn resumed(&mut self, el: &ActiveEventLoop) {
            for click_through in [false, true] {
                let attrs = Window::default_attributes()
                    .with_visible(false)
                    .with_active(false)
                    .with_skip_taskbar(true)
                    .with_drag_and_drop(false)
                    .with_decorations(false)
                    .with_resizable(false)
                    .with_inner_size(LogicalSize::new(160, 64));
                let window = Rc::new(el.create_window(attrs).expect("create hidden overlay"));
                let options = Options {
                    opacity: 80,
                    click_through,
                    ..Options::default()
                };
                let mut renderer = Renderer::new(&window, options).expect("initialize GDI");
                for (resizable, value) in [(false, "20%"), (true, "45%")] {
                    // Exercise the same winit style rewrite as showing a window, while hidden.
                    if resizable {
                        window.set_resizable(true);
                        renderer
                            .restore_opacity(options.opacity)
                            .expect("restore opacity after style change");
                    }
                    let area = Rect(0, 0, 160, 64);
                    let paint = vec![
                        Paint::Fill(area, 0x0f1826),
                        Paint::Text(area, value.into(), 14, 0xf3f8ff, TextAlign::Center),
                    ];
                    renderer.draw(&window, paint).expect("paint hidden overlay");
                    assert!(!renderer.hwnd.IsWindowVisible());
                    let style = renderer.hwnd.style_ex();
                    assert!(style.has(co::WS_EX::LAYERED));
                    assert_eq!(style.has(co::WS_EX::TRANSPARENT), click_through);
                }
            }
            self.checked = true;
            el.exit();
        }

        fn window_event(&mut self, _: &ActiveEventLoop, _: WindowId, _: WindowEvent) {}
    }

    let mut probe = Probe { checked: false };
    EventLoop::builder()
        .with_any_thread(true)
        .build()
        .expect("create Windows event loop")
        .run_app(&mut probe)
        .expect("run hidden overlay check");
    assert!(probe.checked);
}
