use std::ffi::{c_char, c_int, CStr};
use std::ptr::NonNull;
use std::time::Instant;

use libloading::Library;

use super::{Action, Device, Navigation, Sample, IDLE_POLL, STICK_ENTER};

const INIT_GAMECONTROLLER: u32 = 0x0000_2000;
const A: c_int = 0;
const B: c_int = 1;
const X: c_int = 2;
const Y: c_int = 3;
const START: c_int = 6;
const LEFT_SHOULDER: c_int = 9;
const RIGHT_SHOULDER: c_int = 10;
const DPAD_UP: c_int = 11;
const DPAD_DOWN: c_int = 12;
const DPAD_LEFT: c_int = 13;
const DPAD_RIGHT: c_int = 14;
const LEFT_X: c_int = 0;
const LEFT_Y: c_int = 1;
const RIGHT_X: c_int = 2;
const RIGHT_Y: c_int = 3;

#[repr(C)]
struct Controller {
    _opaque: [u8; 0],
}

struct Api {
    set_main_ready: unsafe extern "C" fn(),
    set_hint: unsafe extern "C" fn(*const c_char, *const c_char) -> c_int,
    init: unsafe extern "C" fn(u32) -> c_int,
    quit: unsafe extern "C" fn(u32),
    error: unsafe extern "C" fn() -> *const c_char,
    pump_events: unsafe extern "C" fn(),
    flush_events: unsafe extern "C" fn(u32, u32),
    lock_joysticks: unsafe extern "C" fn(),
    unlock_joysticks: unsafe extern "C" fn(),
    count: unsafe extern "C" fn() -> c_int,
    instance_id: unsafe extern "C" fn(c_int) -> i32,
    is_controller: unsafe extern "C" fn(c_int) -> c_int,
    open: unsafe extern "C" fn(c_int) -> *mut Controller,
    close: unsafe extern "C" fn(*mut Controller),
    name: unsafe extern "C" fn(*mut Controller) -> *const c_char,
    kind: Option<unsafe extern "C" fn(*mut Controller) -> c_int>,
    vendor: Option<unsafe extern "C" fn(*mut Controller) -> u16>,
    attached: unsafe extern "C" fn(*mut Controller) -> c_int,
    button: unsafe extern "C" fn(*mut Controller, c_int) -> u8,
    axis: unsafe extern "C" fn(*mut Controller, c_int) -> i16,
    _library: Library,
}

impl Api {
    fn load(library: Library) -> Result<Self, libloading::Error> {
        unsafe fn symbol<T: Copy>(library: &Library, name: &CStr) -> Result<T, libloading::Error> {
            unsafe { library.get(name.to_bytes_with_nul()).map(|symbol| *symbol) }
        }

        unsafe {
            Ok(Self {
                set_main_ready: symbol(&library, c"SDL_SetMainReady")?,
                set_hint: symbol(&library, c"SDL_SetHint")?,
                init: symbol(&library, c"SDL_InitSubSystem")?,
                quit: symbol(&library, c"SDL_QuitSubSystem")?,
                error: symbol(&library, c"SDL_GetError")?,
                pump_events: symbol(&library, c"SDL_PumpEvents")?,
                flush_events: symbol(&library, c"SDL_FlushEvents")?,
                lock_joysticks: symbol(&library, c"SDL_LockJoysticks")?,
                unlock_joysticks: symbol(&library, c"SDL_UnlockJoysticks")?,
                count: symbol(&library, c"SDL_NumJoysticks")?,
                instance_id: symbol(&library, c"SDL_JoystickGetDeviceInstanceID")?,
                is_controller: symbol(&library, c"SDL_IsGameController")?,
                open: symbol(&library, c"SDL_GameControllerOpen")?,
                close: symbol(&library, c"SDL_GameControllerClose")?,
                name: symbol(&library, c"SDL_GameControllerName")?,
                kind: symbol(&library, c"SDL_GameControllerGetType").ok(),
                vendor: symbol(&library, c"SDL_GameControllerGetVendor").ok(),
                attached: symbol(&library, c"SDL_GameControllerGetAttached")?,
                button: symbol(&library, c"SDL_GameControllerGetButton")?,
                axis: symbol(&library, c"SDL_GameControllerGetAxis")?,
                _library: library,
            })
        }
    }
}

#[cfg(windows)]
fn load_library() -> Result<Library, libloading::Error> {
    use libloading::os::windows::{Library as WindowsLibrary, LOAD_LIBRARY_SEARCH_DEFAULT_DIRS};

    unsafe { WindowsLibrary::load_with_flags("SDL2.dll", LOAD_LIBRARY_SEARCH_DEFAULT_DIRS) }
        .map(Library::from)
}

#[cfg(all(unix, not(target_os = "macos")))]
fn load_library() -> Result<Library, libloading::Error> {
    unsafe { Library::new("libSDL2-2.0.so.0").or_else(|_| Library::new("libSDL2.so")) }
}

#[cfg(target_os = "macos")]
fn load_library() -> Result<Library, libloading::Error> {
    unsafe { Library::new("libSDL2-2.0.0.dylib").or_else(|_| Library::new("libSDL2.dylib")) }
}

struct Pad {
    device: Device,
    handle: NonNull<Controller>,
    navigation: Navigation,
}

pub(super) struct Gamepads {
    api: Api,
    pads: Vec<Pad>,
    scan_at: Instant,
}

impl Gamepads {
    pub(super) fn new() -> anyhow::Result<Self> {
        let api = Api::load(load_library()?)?;
        unsafe {
            (api.set_main_ready)();
            (api.set_hint)(
                c"SDL_GAMECONTROLLER_USE_BUTTON_LABELS".as_ptr(),
                c"0".as_ptr(),
            );
            (api.set_hint)(
                c"SDL_JOYSTICK_ALLOW_BACKGROUND_EVENTS".as_ptr(),
                c"1".as_ptr(),
            );
            (api.set_hint)(c"SDL_WINDOWS_ENABLE_MESSAGELOOP".as_ptr(), c"0".as_ptr());
            if (api.init)(INIT_GAMECONTROLLER) != 0 {
                let message = CStr::from_ptr((api.error)()).to_string_lossy();
                anyhow::bail!("{message}");
            }
        }
        Ok(Self {
            api,
            pads: Vec::new(),
            scan_at: Instant::now(),
        })
    }

    pub(super) fn devices(&self) -> impl Iterator<Item = &Device> {
        self.pads.iter().map(|pad| &pad.device)
    }

    pub(super) fn fresh_device(&self) -> Option<&Device> {
        self.pads
            .iter()
            .find(|pad| pad.navigation.fresh)
            .map(|pad| &pad.device)
    }

    pub(super) fn poll(&mut self, focused: bool) -> Option<Action> {
        unsafe {
            (self.api.pump_events)();
            (self.api.flush_events)(0, u16::MAX.into());
        }
        let now = Instant::now();
        if now >= self.scan_at {
            self.refresh_pads();
            self.scan_at = now + IDLE_POLL;
        }

        let mut action = None;
        for pad in &mut self.pads {
            let handle = pad.handle.as_ptr();
            let button = |button| unsafe { (self.api.button)(handle, button) != 0 };
            let axis = |axis| unsafe { i32::from((self.api.axis)(handle, axis)) };
            let sample = Sample {
                buttons: [B, Y, A, LEFT_SHOULDER, RIGHT_SHOULDER, START, X].map(button),
                dpad: (
                    i32::from(button(DPAD_RIGHT)) - i32::from(button(DPAD_LEFT)),
                    i32::from(button(DPAD_DOWN)) - i32::from(button(DPAD_UP)),
                ),
                sticks: [(axis(LEFT_X), axis(LEFT_Y)), (axis(RIGHT_X), axis(RIGHT_Y))],
                extra: [4, 5, 7, 8, 15, 16, 17, 18, 19, 20]
                    .into_iter()
                    .enumerate()
                    .fold(0, |bits, (index, key)| {
                        bits | (u32::from(button(key)) << index)
                    })
                    | (u32::from(axis(4) > STICK_ENTER) << 16)
                    | (u32::from(axis(5) > STICK_ENTER) << 17),
            };
            action = action.or(pad.navigation.update(sample, focused, now));
        }
        action
    }

    fn refresh_pads(&mut self) {
        let api = &self.api;
        unsafe {
            (api.lock_joysticks)();
            self.pads.retain(|pad| {
                if (api.attached)(pad.handle.as_ptr()) != 0 {
                    return true;
                }
                (api.close)(pad.handle.as_ptr());
                false
            });
            for index in 0..(api.count)() {
                let id = (api.instance_id)(index);
                if id < 0
                    || (api.is_controller)(index) == 0
                    || self.pads.iter().any(|pad| pad.device.id == i64::from(id))
                {
                    continue;
                }
                if let Some(handle) = NonNull::new((api.open)(index)) {
                    let ptr = handle.as_ptr();
                    let layout = match api.kind.map(|kind| kind(ptr)) {
                        Some(1 | 2) => 1,
                        Some(3 | 4 | 7) => 2,
                        Some(5 | 11..=13) => 3,
                        _ => 0,
                    };
                    let device = Device::new(
                        i64::from(id),
                        (api.name)(ptr),
                        layout,
                        api.vendor.map_or(0, |vendor| vendor(ptr)),
                    );
                    self.pads.push(Pad {
                        device,
                        handle,
                        navigation: Navigation::default(),
                    });
                }
            }
            (api.unlock_joysticks)();
        }
    }
}

impl Drop for Gamepads {
    fn drop(&mut self) {
        unsafe {
            for pad in self.pads.drain(..) {
                (self.api.close)(pad.handle.as_ptr());
            }
            (self.api.quit)(INIT_GAMECONTROLLER);
        }
    }
}
