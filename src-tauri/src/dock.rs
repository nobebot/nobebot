//! The dock: a small bar on top of everything else, with all bots of the profile.
//!
//! A card with news and a list belong to it, and nothing can be larger than its
//! window. So the window is much larger than the bar, and what is empty in it lets
//! all clicks through. The bar is in the middle of the window where there is room
//! for that, and moves inside of it near the edges of the screen, because not every
//! desktop lets a window leave the screen.

use std::sync::{Mutex, MutexGuard};

use serde::{Deserialize, Serialize};
use tauri::{
    App, AppHandle, Config, Emitter, Manager, PhysicalPosition, PhysicalSize, State, WebviewWindow,
    WindowEvent, window::Color,
};

use crate::{
    news::News,
    panel,
    settings::{Edge, Settings},
    team::{BotId, TabId},
};

/// Must match the label in tauri.conf.json and the capability files.
pub const LABEL: &str = "dock";
/// What the bots are doing, see `panel::view::DockView`.
pub const EVENT: &str = "dock";
const NEWS: &str = "dock-news";
/// The settings, the profile or the place have changed.
const CHANGED: &str = "dock-changed";

/// The size of the window in logical pixels. The dock has room for a card on every
/// side of it.
const SIZE: (f64, f64) = (760., 860.);
/// How far the bar stays away from the edges of the screen.
const MARGIN: f64 = 8.;
/// The color of `--solid-background`.
const BACKGROUND: Color = Color(0x1f, 0x1f, 0x24, 0xff);

/// Must run before the window is created.
pub fn configure(config: &mut Config, solid_background: bool) {
    let window = config
        .app
        .windows
        .iter_mut()
        .find(|window| window.label == LABEL)
        .expect("tauri.conf.json defines the dock");
    if solid_background {
        window.transparent = false;
        window.background_color = Some(BACKGROUND);
    }
    if cfg!(target_os = "linux") {
        // GTK gives windows that are not resizable the size that it likes. The
        // size limits still apply.
        window.resizable = true;
    }
}

#[derive(Default)]
pub struct Dock(Mutex<Layout>);

#[derive(Default)]
struct Layout {
    /// The width and height of the bar, in logical pixels.
    bar: (f64, f64),
    /// What can be clicked, in logical pixels of the window.
    parts: Vec<Part>,
    /// Where the user has dragged it to, if they have not let go.
    dragged: Option<Dragged>,
}

struct Dragged {
    /// From the mouse to the middle of the bar.
    grip: (f64, f64),
    middle: (i32, i32),
}

#[derive(Clone, Copy, Debug, PartialEq, Deserialize)]
pub struct Part {
    x: f64,
    y: f64,
    width: f64,
    height: f64,
}

/// Where the page has to draw the bar. Matches `Place` in src/dock/window.ts.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct Place {
    /// The middle of the bar, in logical pixels of the window.
    x: f64,
    y: f64,
    /// Only the desktop itself can move windows, as on Wayland.
    is_fixed: bool,
}

/// A rectangle in physical pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Area {
    x: i32,
    y: i32,
    width: i32,
    height: i32,
}

impl Area {
    /// The nearest point in it that is at least so far away from the edges.
    fn nearest(&self, (x, y): (i32, i32), (left, top): (i32, i32)) -> (i32, i32) {
        let clamp = |value: i32, start: i32, size: i32, room: i32| {
            // It may be too big, and then the middle is best.
            let room = room.min(size / 2);
            value.clamp(start + room, start + size - room)
        };
        (
            clamp(x, self.x, self.width, left),
            clamp(y, self.y, self.height, top),
        )
    }

    fn distance(&self, point: (i32, i32)) -> i64 {
        let near = self.nearest(point, (0, 0));
        let square = |a: i32, b: i32| i64::from(a - b).pow(2);
        square(near.0, point.0) + square(near.1, point.1)
    }
}

/// The window and the bar in it, in physical pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Frame {
    window: Area,
    /// The middle of the bar on the desktop.
    middle: (i32, i32),
}

impl Frame {
    /// `area` is the part of the screen without the bars of the system, and `spot`
    /// is where the user wants the middle of the bar.
    fn new(
        area: Area,
        scale: f64,
        spot: Option<(i32, i32)>,
        edge: Edge,
        (width, height): (f64, f64),
    ) -> Self {
        let physical = |value: f64| (value * scale).round() as i32;
        let spot = spot.unwrap_or({
            let (right, bottom) = (area.x + area.width, area.y + area.height);
            let (x, y) = (area.x + area.width / 2, area.y + area.height / 2);
            match edge {
                Edge::Bottom => (x, bottom),
                Edge::Top => (x, area.y),
                Edge::Left => (area.x, y),
                Edge::Right => (right, y),
            }
        });
        let room = (
            physical(width / 2. + MARGIN),
            physical(height / 2. + MARGIN),
        );
        let middle = area.nearest(spot, room);
        let size = (
            physical(SIZE.0).min(area.width),
            physical(SIZE.1).min(area.height),
        );
        // All of the window stays on the screen.
        let center = area.nearest(middle, (size.0 / 2, size.1 / 2));
        Self {
            window: Area {
                x: (center.0 - size.0 / 2).max(area.x),
                y: (center.1 - size.1 / 2).max(area.y),
                width: size.0,
                height: size.1,
            },
            middle,
        }
    }
}

pub fn setup(app: &App) {
    app.manage(Dock::default());
    let window = app
        .get_webview_window(LABEL)
        .expect("tauri.conf.json defines the dock");
    // Until the page says what can be clicked.
    platform::prepare(&window);
    let _ = place(app.handle());
    window.on_window_event(|event| {
        // There is nothing to close it with, but the desktop may have a shortcut.
        if let WindowEvent::CloseRequested { api, .. } = event {
            api.prevent_close();
        }
    });
}

pub fn show(app: &AppHandle) -> tauri::Result<()> {
    let Some(window) = app.get_webview_window(LABEL) else {
        return Ok(());
    };
    if !window.is_visible()? {
        // The screens may have changed.
        place(app)?;
        window.show()?;
        let _ = app.emit_to(LABEL, CHANGED, ());
    }
    Ok(())
}

pub fn hide(app: &AppHandle) -> tauri::Result<()> {
    match app.get_webview_window(LABEL) {
        Some(window) => window.hide(),
        None => Ok(()),
    }
}

/// Has to be called after a change in the settings that the dock shows.
pub fn refresh(app: &AppHandle) {
    if let Err(error) = app.emit_to(LABEL, CHANGED, ()) {
        eprintln!("could not update the dock: {error}");
    }
}

/// Matches `NewsAbout` in src/dock/view.ts.
#[derive(Clone, Serialize)]
struct NewsAbout {
    tab: TabId,
    bot: BotId,
    news: News,
}

/// Shows it for a moment, unless the user sees it anyway.
pub fn tell(app: &AppHandle, tab: TabId, bot: BotId, news: News) {
    if app.state::<Settings>().get().dock && !panel::is_looked_at(app) {
        let _ = app.emit_to(LABEL, NEWS, NewsAbout { tab, bot, news });
    }
}

fn lock(app: &AppHandle) -> Option<MutexGuard<'_, Layout>> {
    // Commands may arrive before the setup is over.
    app.try_state::<Dock>()
        .map(|dock| dock.inner().0.lock().unwrap())
}

/// Moves the window to where it belongs.
fn place(app: &AppHandle) -> tauri::Result<Option<Place>> {
    let Some(window) = app.get_webview_window(LABEL) else {
        return Ok(None);
    };
    let (edge, saved) = {
        let settings = app.state::<Settings>();
        let values = settings.get();
        (values.dock_edge, values.dock_spot)
    };
    let (bar, dragged) = {
        let Some(layout) = lock(app) else {
            return Ok(None);
        };
        let dragged = layout.dragged.as_ref().map(|dragged| dragged.middle);
        (layout.bar, dragged)
    };
    let spot = dragged.or(saved);
    if platform::is_fixed() {
        return Ok(Some(Place {
            x: SIZE.0 / 2.,
            y: SIZE.1 / 2.,
            is_fixed: true,
        }));
    }
    let primary = window.primary_monitor()?;
    let monitors = window.available_monitors()?;
    let monitors = monitors.iter().map(|monitor| {
        let area = monitor.work_area();
        // Not every desktop knows how much of the screen its bars take.
        let (position, size) = if area.size.width > 0 && area.size.height > 0 {
            (area.position, area.size)
        } else {
            (*monitor.position(), *monitor.size())
        };
        let area = Area {
            x: position.x,
            y: position.y,
            width: size.width as i32,
            height: size.height as i32,
        };
        let is_primary = primary
            .as_ref()
            .is_some_and(|primary| primary.position() == monitor.position());
        (area, monitor.scale_factor(), is_primary)
    });
    let nearest = monitors.min_by_key(|(area, _, is_primary)| match spot {
        Some(spot) => area.distance(spot),
        None => i64::from(!is_primary),
    });
    let Some((area, scale, _)) = nearest else {
        return Ok(None);
    };
    let frame = Frame::new(area, scale, spot, edge, bar);
    if let Some(mut layout) = lock(app)
        && let Some(dragged) = &mut layout.dragged
    {
        dragged.middle = frame.middle;
    }
    let Area {
        x,
        y,
        width,
        height,
    } = frame.window;
    let size = PhysicalSize::new(width as u32, height as u32);
    if window.inner_size()? != size {
        window.set_min_size(Some(size))?;
        window.set_max_size(Some(size))?;
        window.set_size(size)?;
    }
    if window.outer_position()? != PhysicalPosition::new(x, y) {
        window.set_position(PhysicalPosition::new(x, y))?;
    }
    Ok(Some(Place {
        x: f64::from(frame.middle.0 - x) / scale,
        y: f64::from(frame.middle.1 - y) / scale,
        is_fixed: false,
    }))
}

/// Without an error, because the dock would only look a bit wrong.
fn placed(app: &AppHandle) -> Option<Place> {
    place(app)
        .inspect_err(|error| eprintln!("could not place the dock: {error}"))
        .ok()
        .flatten()
}

/// The bar has another size now, or is drawn for the first time.
#[tauri::command]
pub fn place_dock(width: f64, height: f64, app: AppHandle) -> Option<Place> {
    lock(&app)?.bar = (width, height);
    placed(&app)
}

/// Everything else in the window lets clicks through.
#[tauri::command]
pub fn set_dock_parts(parts: Vec<Part>, window: WebviewWindow, app: AppHandle) {
    if window.label() == LABEL
        && let Some(mut layout) = lock(&app)
    {
        platform::let_through(&window, &parts);
        layout.parts = parts;
    }
}

/// The user has clicked something that they can write in or close with a key. Most
/// desktops do not give a dock the keyboard for a click.
#[tauri::command]
pub fn focus_dock(window: WebviewWindow) {
    let _ = window.set_focus();
}

/// The user drags the bar. The first call says where they have taken hold of it, as
/// the way from the mouse to the middle of the bar in logical pixels.
#[tauri::command]
pub fn drag_dock(grip: Option<(f64, f64)>, window: WebviewWindow, app: AppHandle) -> Option<Place> {
    let mouse = window.cursor_position().ok()?;
    let scale = window.scale_factor().ok()?;
    {
        let mut layout = lock(&app)?;
        if let Some((x, y)) = grip {
            layout.dragged = Some(Dragged {
                grip: (x * scale, y * scale),
                middle: (0, 0),
            });
        }
        let dragged = layout.dragged.as_mut()?;
        dragged.middle = (
            (mouse.x + dragged.grip.0).round() as i32,
            (mouse.y + dragged.grip.1).round() as i32,
        );
    }
    placed(&app)
}

/// The user has let go, so it stays there.
#[tauri::command]
pub fn drop_dock(settings: State<'_, Settings>, app: AppHandle) {
    let dragged = lock(&app).and_then(|mut layout| layout.dragged.take());
    if let Some(Dragged { middle, .. }) = dragged {
        settings.change(|values| values.dock_spot = Some(middle));
    }
}

#[cfg(target_os = "linux")]
mod platform {
    use gtk::{
        cairo::{RectangleInt, Region},
        gdk::{self, Display},
        prelude::*,
    };
    use tauri::WebviewWindow;

    use super::Part;

    pub fn prepare(window: &WebviewWindow) {
        if let Ok(window) = window.gtk_window() {
            // It must not take the keyboard from the panel or from another program,
            // and not get it when the panel closes either.
            window.set_focus_on_map(false);
            window.set_type_hint(gdk::WindowTypeHint::Dock);
        }
        let_through(window, &[]);
    }

    /// The display server itself does it, so nothing has to follow the mouse.
    pub fn let_through(window: &WebviewWindow, parts: &[Part]) {
        let parts: Vec<_> = parts
            .iter()
            .map(|part| {
                let (x, y) = (part.x.floor(), part.y.floor());
                let right = (part.x + part.width).ceil();
                let bottom = (part.y + part.height).ceil();
                RectangleInt::new(x as i32, y as i32, (right - x) as i32, (bottom - y) as i32)
            })
            .collect();
        if let Ok(window) = window.gtk_window() {
            window.input_shape_combine_region(Some(&Region::create_rectangles(&parts)));
        }
    }

    /// Wayland does not let apps know or choose where their windows are.
    pub fn is_fixed() -> bool {
        Display::default().is_some_and(|display| display.type_().name() == "GdkWaylandDisplay")
    }
}

#[cfg(not(target_os = "linux"))]
mod platform {
    use std::{thread, time::Duration};

    use tauri::{Manager, WebviewWindow};

    use super::{Dock, Part};

    /// How often to look where the mouse is.
    const TICK: Duration = Duration::from_millis(40);

    /// A window here takes either all clicks or none, so it depends on what is below
    /// the mouse.
    pub fn prepare(window: &WebviewWindow) {
        let _ = window.set_ignore_cursor_events(true);
        let window = window.clone();
        thread::spawn(move || {
            let mut is_through = true;
            loop {
                thread::sleep(TICK);
                match window.is_visible() {
                    Ok(true) => {}
                    Ok(false) => continue,
                    Err(_) => return,
                }
                let Some(is_part) = is_on_part(&window) else {
                    continue;
                };
                if is_part == is_through && window.set_ignore_cursor_events(!is_part).is_ok() {
                    is_through = !is_part;
                }
            }
        });
    }

    fn is_on_part(window: &WebviewWindow) -> Option<bool> {
        let mouse = window.cursor_position().ok()?;
        let corner = window.inner_position().ok()?;
        let scale = window.scale_factor().ok()?;
        let x = (mouse.x - f64::from(corner.x)) / scale;
        let y = (mouse.y - f64::from(corner.y)) / scale;
        let dock = window.state::<Dock>();
        let layout = dock.inner().0.lock().unwrap();
        // The mouse may be faster than the bar.
        let is_on = |part: &Part| {
            (part.x..part.x + part.width).contains(&x)
                && (part.y..part.y + part.height).contains(&y)
        };
        Some(layout.dragged.is_some() || layout.parts.iter().any(is_on))
    }

    /// The thread looks at the parts.
    pub fn let_through(_: &WebviewWindow, _: &[Part]) {}

    pub fn is_fixed() -> bool {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCREEN: Area = Area {
        x: 1920,
        y: 0,
        width: 1920,
        height: 1040,
    };
    const BAR: (f64, f64) = (300., 60.);

    fn frame(spot: Option<(i32, i32)>, edge: Edge) -> Frame {
        Frame::new(SCREEN, 1., spot, edge, BAR)
    }

    fn is_inside(outer: Area, inner: Area) -> bool {
        inner.x >= outer.x
            && inner.y >= outer.y
            && inner.x + inner.width <= outer.x + outer.width
            && inner.y + inner.height <= outer.y + outer.height
    }

    #[test]
    fn begins_in_the_middle_of_its_edge() {
        let middle = 1920 + 960;
        assert_eq!(frame(None, Edge::Bottom).middle, (middle, 1040 - 30 - 8));
        assert_eq!(frame(None, Edge::Top).middle, (middle, 30 + 8));
        assert_eq!(frame(None, Edge::Left).middle, (1920 + 150 + 8, 520));
        assert_eq!(frame(None, Edge::Right).middle, (3840 - 150 - 8, 520));
    }

    #[test]
    fn neither_the_bar_nor_the_window_leaves_the_screen() {
        for x in (1000..5000).step_by(70) {
            for y in (-500..2000).step_by(70) {
                let Frame { window, middle } = frame(Some((x, y)), Edge::Bottom);
                assert!(is_inside(SCREEN, window), "{window:?}");
                let bar = Area {
                    x: middle.0 - 150,
                    y: middle.1 - 30,
                    width: 300,
                    height: 60,
                };
                assert!(is_inside(window, bar), "{bar:?} {window:?}");
            }
        }
    }

    #[test]
    fn stays_where_the_user_has_put_it() {
        let spot = (2500, 400);
        let Frame { window, middle } = frame(Some(spot), Edge::Bottom);
        assert_eq!(middle, spot);
        // Room for a card on both sides.
        assert_eq!(window.x + window.width / 2, spot.0);
    }

    #[test]
    fn fits_on_small_screens_and_with_big_pixels() {
        let screen = Area {
            x: 0,
            y: 0,
            width: 1280,
            height: 720,
        };
        let Frame { window, .. } = Frame::new(screen, 2., None, Edge::Bottom, BAR);
        assert_eq!(window, screen);
    }

    #[test]
    fn all_mentions_of_the_window_agree() {
        let config: Config = serde_json::from_str(include_str!("../tauri.conf.json")).unwrap();
        let window = config.app.windows.iter().find(|w| w.label == LABEL);
        let window = window.unwrap();
        assert_eq!((window.width, window.height), SIZE);
        assert!(!window.visible && !window.focus && window.always_on_top);
        let capability = include_str!("../capabilities/dock.json");
        assert!(capability.contains(&format!("\"windows\": [\"{LABEL}\"]")));
    }

    #[test]
    fn the_solid_background_replaces_the_transparency() {
        let mut config: Config = serde_json::from_str(include_str!("../tauri.conf.json")).unwrap();
        configure(&mut config, true);
        let window = &config.app.windows[0];
        assert!(!window.transparent);
        assert_eq!(window.background_color, Some(BACKGROUND));
    }
}
