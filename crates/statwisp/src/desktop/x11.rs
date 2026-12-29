use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::error::Error;
use x11rb::{
    protocol::{
        shape::ConnectionExt as _,
        xproto::{AtomEnum, ConnectionExt, PropMode},
    },
    wrapper::ConnectionExt as _,
};

pub(super) fn capabilities() -> (bool, bool) {
    let Ok((connection, screen)) = x11rb::connect(None) else {
        return (false, false);
    };
    let input_shape = connection
        .shape_query_version()
        .ok()
        .and_then(|cookie| cookie.reply().ok())
        .is_some_and(|v| (v.major_version, v.minor_version) >= (1, 1));
    let compositor = format!("_NET_WM_CM_S{screen}");
    let composited = connection
        .intern_atom(true, compositor.as_bytes())
        .ok()
        .and_then(|cookie| cookie.reply().ok())
        .filter(|atom| atom.atom != x11rb::NONE)
        .and_then(|atom| connection.get_selection_owner(atom.atom).ok())
        .and_then(|cookie| cookie.reply().ok())
        .is_some_and(|reply| reply.owner != x11rb::NONE);
    (input_shape, composited)
}

pub(super) fn opacity(window: &winit::window::Window, percent: u8) -> Result<(), Box<dyn Error>> {
    let RawWindowHandle::Xlib(handle) = window.window_handle()?.as_raw() else {
        return Ok(());
    };
    let (connection, _) = x11rb::connect(None)?;
    let atom = connection
        .intern_atom(false, b"_NET_WM_WINDOW_OPACITY")?
        .reply()?
        .atom;
    let alpha = (u64::from(percent) * u64::from(u32::MAX) / 100) as u32;
    connection
        .change_property32(
            PropMode::REPLACE,
            handle.window as u32,
            atom,
            AtomEnum::CARDINAL,
            &[alpha],
        )?
        .check()?;
    Ok(())
}
