//! Keeps the computer from falling asleep while a bot works, if the user wants that. The
//! screen may still go dark. The system lets go by itself when the app ends, however it does.

use std::{
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Sender},
    },
    thread,
};

use tauri::{AppHandle, Manager};

use crate::settings::Settings;

pub struct Awake {
    /// Somebody works, and does not wait for the user.
    is_working: AtomicBool,
    wishes: Sender<bool>,
}

impl Awake {
    pub fn new() -> Self {
        let (wishes, wished) = mpsc::channel::<bool>();
        // Windows wants the same thread to hold on and to let go.
        thread::spawn(move || {
            let mut hold: Option<platform::Hold> = None;
            for wish in wished {
                if !wish {
                    hold = None;
                } else if hold.is_none() {
                    hold = platform::Hold::take();
                    if hold.is_none() {
                        eprintln!("could not keep the computer awake");
                    }
                }
            }
        });
        Self {
            is_working: AtomicBool::new(false),
            wishes,
        }
    }
}

/// Somebody has begun to work, or nobody does any more.
pub fn work_changed(app: &AppHandle, is_working: bool) {
    let awake = app.state::<Awake>();
    if awake.is_working.swap(is_working, Ordering::Relaxed) != is_working {
        refresh(app);
    }
}

/// Also has to be called when the user changes the setting.
pub fn refresh(app: &AppHandle) {
    let awake = app.state::<Awake>();
    let is_wanted = app.state::<Settings>().get().keep_awake;
    // Only fails when the app is shutting down.
    let _ = awake
        .wishes
        .send(is_wanted && awake.is_working.load(Ordering::Relaxed));
}

#[cfg(target_os = "linux")]
mod platform {
    use gtk::{
        gio::{self, BusType, Cancellable, DBusCallFlags, UnixFDList},
        glib::{Error, Variant},
        prelude::*,
    };

    const WHO: &str = "NobeBot";
    const WHY: &str = "Bots are working";
    /// In milliseconds.
    const PATIENCE: i32 = 2000;

    /// One of the services that desktops have for this.
    pub struct Service {
        name: &'static str,
        path: &'static str,
        interface: &'static str,
        /// What takes the hold back.
        release: &'static str,
    }

    /// Cinnamon, GNOME, MATE and others.
    const SESSION: Service = Service {
        name: "org.gnome.SessionManager",
        path: "/org/gnome/SessionManager",
        interface: "org.gnome.SessionManager",
        release: "Uninhibit",
    };
    /// KDE and Xfce.
    const POWER: Service = Service {
        name: "org.freedesktop.PowerManagement",
        path: "/org/freedesktop/PowerManagement/Inhibit",
        interface: "org.freedesktop.PowerManagement.Inhibit",
        release: "UnInhibit",
    };

    impl Service {
        fn call(&self, method: &str, values: &Variant) -> Result<Variant, Error> {
            gio::bus_get_sync(BusType::Session, Cancellable::NONE)?.call_sync(
                Some(self.name),
                self.path,
                self.interface,
                method,
                Some(values),
                None,
                DBusCallFlags::NO_AUTO_START,
                PATIENCE,
                Cancellable::NONE,
            )
        }

        fn hold(&'static self, values: &Variant) -> Option<Hold> {
            let answer = self.call("Inhibit", values).ok()?;
            let (cookie,) = answer.get::<(u32,)>()?;
            Some(Hold::Service(self, cookie))
        }
    }

    pub enum Hold {
        Service(&'static Service, u32),
        /// It lasts as long as this is open.
        Login {
            _open: UnixFDList,
        },
    }

    impl Hold {
        pub fn take() -> Option<Self> {
            // Only against sleeping. The screen would be 8.
            let suspend = 4_u32;
            SESSION
                .hold(&(WHO, 0_u32, WHY, suspend).to_variant())
                .or_else(|| POWER.hold(&(WHO, WHY).to_variant()))
                .or_else(Self::login)
        }

        /// For desktops without a service of their own.
        fn login() -> Option<Self> {
            let bus = gio::bus_get_sync(BusType::System, Cancellable::NONE).ok()?;
            let (_, open) = bus
                .call_with_unix_fd_list_sync(
                    Some("org.freedesktop.login1"),
                    "/org/freedesktop/login1",
                    "org.freedesktop.login1.Manager",
                    "Inhibit",
                    Some(&("idle", WHO, WHY, "block").to_variant()),
                    None,
                    DBusCallFlags::NONE,
                    PATIENCE,
                    None::<&UnixFDList>,
                    Cancellable::NONE,
                )
                .ok()?;
            Some(Self::Login { _open: open? })
        }
    }

    impl Drop for Hold {
        fn drop(&mut self) {
            if let Self::Service(service, cookie) = self
                && let Err(error) = service.call(service.release, &(*cookie,).to_variant())
            {
                eprintln!("could not let the computer sleep again: {error}");
            }
        }
    }
}

#[cfg(target_os = "windows")]
mod platform {
    const CONTINUOUS: u32 = 0x8000_0000;
    const SYSTEM_REQUIRED: u32 = 1;

    #[link(name = "kernel32")]
    unsafe extern "system" {
        /// Returns 0 if it has failed.
        safe fn SetThreadExecutionState(flags: u32) -> u32;
    }

    pub struct Hold;

    impl Hold {
        pub fn take() -> Option<Self> {
            (SetThreadExecutionState(CONTINUOUS | SYSTEM_REQUIRED) != 0).then_some(Self)
        }
    }

    impl Drop for Hold {
        fn drop(&mut self) {
            SetThreadExecutionState(CONTINUOUS);
        }
    }
}

#[cfg(target_os = "macos")]
mod platform {
    use std::process::{self, Child, Command};

    /// A program of the system, which also ends together with the app.
    pub struct Hold(Child);

    impl Hold {
        pub fn take() -> Option<Self> {
            let app = process::id().to_string();
            let caffeinate = Command::new("/usr/bin/caffeinate")
                .args(["-i", "-w", &app])
                .spawn();
            caffeinate.ok().map(Self)
        }
    }

    impl Drop for Hold {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
}
