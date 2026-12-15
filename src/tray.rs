//! The icon next to the Windows clock. The program keeps running there when its window is closed,
//! so teachers' phones keep working. Click: open the window. Menu: Open / Quit.

use std::sync::Arc;

use tray_icon::menu::{Menu, MenuEvent, MenuItem};
use tray_icon::{Icon, MouseButton, TrayIconBuilder, TrayIconEvent};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, GetMessageW, MSG, PostQuitMessage, TranslateMessage,
};

use crate::desktop::open_window;

/// Shows the tray icon and waits (running the Windows message loop) until Quit is chosen.
pub fn run(url: &str, open_label: &str, quit_label: &str) -> anyhow::Result<()> {
    let open = MenuItem::new(open_label, true, None);
    let quit = MenuItem::new(quit_label, true, None);
    let menu = Menu::new();
    menu.append_items(&[&open, &quit])?;

    let mut builder = TrayIconBuilder::new()
        .with_menu(Box::new(menu))
        .with_menu_on_left_click(false)
        .with_tooltip(format!("Markaz \u{2014} {url}"));
    // The program's own icon (resource 1, see build.rs).
    if let Ok(icon) = Icon::from_resource(1, Some((32, 32))) {
        builder = builder.with_icon(icon);
    }
    let _tray = builder.build()?;

    let open_id = open.id().clone();
    let quit_id = quit.id().clone();
    let menu_url = url.to_owned();
    MenuEvent::set_event_handler(Some(Arc::new(move |event: MenuEvent| {
        if event.id == open_id {
            open_window(&menu_url);
        } else if event.id == quit_id {
            // SAFETY: called on the thread that runs the message loop below.
            unsafe { PostQuitMessage(0) };
        }
    })));
    let click_url = url.to_owned();
    TrayIconEvent::set_event_handler(Some(move |event: TrayIconEvent| {
        if let TrayIconEvent::Click {
            button: MouseButton::Left,
            button_state: tray_icon::MouseButtonState::Up,
            ..
        } = event
        {
            open_window(&click_url);
        }
    }));

    // SAFETY: the standard Win32 message loop; `msg` is a valid MSG for every call.
    unsafe {
        let mut msg: MSG = std::mem::zeroed();
        while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
    Ok(())
}
