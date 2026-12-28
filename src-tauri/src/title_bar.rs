//! The panel has no title bar of its own on Linux: the header of the page takes its place,
//! see src/panel/title-bar.ts. The frame around it is still the one of GTK, so the shadow,
//! the edges for resizing and snapping work as with any other window. The other systems keep
//! their title bar.

use gtk::{
    Box, CssProvider, STYLE_PROVIDER_PRIORITY_APPLICATION, StyleContext,
    cairo::Operator,
    gdk::{self, Event, EventButton, EventType, WindowState},
    glib::translate::ToGlibPtr,
    prelude::*,
};
use tauri::WebviewWindow;

/// The upper corners of the window are as round as this, in pixels.
const ROUND: i32 = 12;
/// The mouse button that moves the window.
const PRIMARY: i32 = 1;
/// The color must match src/palette.css.
const STYLE: &str = "
window.nobebot { background: #0e0e0f; }
window.nobebot decoration { border-radius: 12px 12px 0 0; }
window.nobebot.maximized decoration, window.nobebot.tiled decoration { border-radius: 0; }
";

/// Has to be called on the main thread, before the window is shown for the first time.
pub fn set_up(window: &WebviewWindow) -> tauri::Result<()> {
    let window = window.gtk_window()?;
    let style = CssProvider::new();
    if let Err(error) = style.load_from_data(STYLE.as_bytes()) {
        eprintln!("could not style the window: {error}");
    }
    if let Some(screen) = gdk::Screen::default() {
        StyleContext::add_provider_for_screen(&screen, &style, STYLE_PROVIDER_PRIORITY_APPLICATION);
    }
    window.style_context().add_class("nobebot");
    // GTK draws the frame instead of the desktop as soon as there is a title bar. This one
    // stays hidden when the window is shown, so it takes no room.
    let bar = Box::default();
    bar.set_no_show_all(true);
    window.set_titlebar(Some(&bar));
    // After everything else, because the page fills the corners.
    window.connect_local("draw", true, |values| {
        if let (Ok(window), Ok(picture)) = (values[0].get(), values[1].get()) {
            cut_corners(&window, &picture);
        }
        Some(false.to_value())
    });
    Ok(())
}

fn cut_corners(window: &gtk::ApplicationWindow, picture: &gtk::cairo::Context) {
    let full = WindowState::MAXIMIZED | WindowState::FULLSCREEN | WindowState::TILED;
    let state = window.window().map(|window| window.state());
    let (Some(page), Some(state)) = (window.child(), state) else {
        return;
    };
    if state.intersects(full) {
        return;
    }
    let page = page.allocation();
    let round = f64::from(ROUND);
    let top = f64::from(page.y());
    let left = f64::from(page.x());
    let right = left + f64::from(page.width());
    let quarter = std::f64::consts::FRAC_PI_2;
    picture.set_operator(Operator::Clear);
    // From the corner to the arc, and back along the edge.
    picture.move_to(left, top);
    picture.arc(
        left + round,
        top + round,
        round,
        2.0 * quarter,
        3.0 * quarter,
    );
    picture.close_path();
    picture.move_to(right, top);
    picture.arc(
        right - round,
        top + round,
        round,
        3.0 * quarter,
        4.0 * quarter,
    );
    picture.close_path();
    if let Err(error) = picture.fill() {
        eprintln!("could not cut the corners of the window: {error}");
    }
}

/// Hands the mouse over to the desktop, which moves the window until the button is up.
pub fn follow_mouse(window: &WebviewWindow) -> tauri::Result<()> {
    if let (Some(frame), Some(pointer)) = (window.gtk_window()?.window(), pointer()) {
        let (_, x, y) = pointer.position();
        frame.begin_move_drag(PRIMARY, x, y, gdk::ffi::GDK_CURRENT_TIME as u32);
    }
    // The page does not get to know that the button is up, and would ignore the next click.
    window.with_webview(|webview| release(webview.inner().upcast_ref()))
}

fn release(page: &gtk::Widget) {
    let (Some(window), Some(pointer)) = (page.window(), pointer()) else {
        return;
    };
    let (_, x, y, _) = window.device_position(&pointer);
    let (_, x_root, y_root) = pointer.position();
    let mut event = Event::new(EventType::ButtonRelease);
    event.set_device(Some(&pointer));
    if let Some(button) = event.downcast_mut::<EventButton>() {
        let button = button.as_mut();
        // The event lets go of it in the end.
        button.window = window.to_glib_full();
        button.button = PRIMARY as u32;
        button.state = gdk::ffi::GDK_BUTTON1_MASK;
        (button.x, button.y) = (x.into(), y.into());
        (button.x_root, button.y_root) = (x_root.into(), y_root.into());
    }
    page.event(&event);
}

fn pointer() -> Option<gdk::Device> {
    gdk::Display::default()?.default_seat()?.pointer()
}

/// The menu that the desktop has for every window, where the mouse is.
pub fn show_menu(window: &WebviewWindow) -> tauri::Result<()> {
    let (Some(window), Some(pointer)) = (window.gtk_window()?.window(), pointer()) else {
        return Ok(());
    };
    let (_, x, y) = pointer.position();
    let mut event = Event::new(EventType::ButtonPress);
    event.set_device(Some(&pointer));
    if let Some(button) = event.downcast_mut::<EventButton>() {
        let button = button.as_mut();
        button.button = 3;
        (button.x_root, button.y_root) = (x.into(), y.into());
    }
    window.show_window_menu(&mut event);
    Ok(())
}
