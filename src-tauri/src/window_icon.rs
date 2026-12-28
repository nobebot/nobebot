//! Gives the windows on Linux the logo in every size that a desktop may ask for. Tauri
//! hands over a single picture, which the desktop then scales and blurs.

use std::io::Cursor;

use gtk::{Window, gdk_pixbuf::Pixbuf};

macro_rules! icons {
    ($($size:literal),+) => {
        [$(include_bytes!(concat!("../../assets/icons/", $size, "x", $size, ".png")).as_slice()),+]
    };
}

/// GTK leaves out whatever is beyond 512x512 pixels in total. See scripts/icons.ts.
const ICONS: [&[u8]; 16] = icons!(
    16, 20, 22, 24, 28, 30, 32, 36, 40, 44, 48, 64, 72, 96, 128, 256
);

/// For all windows without an icon of their own. Has to be called on the main thread.
pub fn set_up() {
    let icons: Result<Vec<_>, _> = ICONS
        .into_iter()
        .map(|icon| Pixbuf::from_read(Cursor::new(icon)))
        .collect();
    match icons {
        Ok(icons) => Window::set_default_icon_list(&icons),
        Err(error) => eprintln!("could not read the icons of the windows: {error}"),
    }
}
