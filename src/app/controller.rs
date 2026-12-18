mod sdl2;

use std::ptr::NonNull;
use std::rc::Rc;
use std::time::{Duration, Instant};

use sdl3_sys::error::SDL_GetError;
use sdl3_sys::events::{SDL_Event, SDL_EventType, SDL_PollEvent};
use sdl3_sys::gamepad::*;
use sdl3_sys::hints::{
    SDL_SetHint, SDL_HINT_JOYSTICK_ALLOW_BACKGROUND_EVENTS, SDL_HINT_WINDOWS_ENABLE_MESSAGELOOP,
};
use sdl3_sys::init::{SDL_InitSubSystem, SDL_QuitSubSystem, SDL_INIT_GAMEPAD};
use sdl3_sys::joystick::SDL_JoystickID;
use sdl3_sys::main::SDL_SetMainReady;
use slint::platform::{Key, WindowEvent};
use slint::winit_030::WinitWindowAccessor;
use slint::{ComponentHandle, Timer, TimerMode, Window};

use super::{ctx, reader_ui, Ctx};
use crate::{
    AddGameApi, AppApi, ChangelogApi, ControllerApi, ControllerDevice, DialogApi, DownloadApi, GameSettingsApi,
    GamesApi, SettingsApi, UpdateApi, WindowInfo,
};

const IDLE_POLL: Duration = Duration::from_millis(180);
const ACTIVE_POLL: Duration = Duration::from_millis(16);
const FIRST_REPEAT: Duration = Duration::from_millis(325);
const REPEAT: Duration = Duration::from_millis(105);
const STICK_ENTER: i32 = 16_000;
const STICK_RELEASE: i32 = 10_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Action {
    Back,
    GameSettings,
    Accept,
    PreviousTab,
    NextTab,
    AppSettings,
    Favorite,
    Move(Direction),
}

const BUTTON_ACTIONS: [Action; 7] = [
    Action::Back,
    Action::GameSettings,
    Action::Accept,
    Action::PreviousTab,
    Action::NextTab,
    Action::AppSettings,
    Action::Favorite,
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Direction {
    Left,
    Right,
    Up,
    Down,
}

impl Direction {
    fn delta(self) -> (i32, i32) {
        match self {
            Self::Left => (-1, 0),
            Self::Right => (1, 0),
            Self::Up => (0, -1),
            Self::Down => (0, 1),
        }
    }
}

#[derive(Default)]
struct Sample {
    buttons: [bool; BUTTON_ACTIONS.len()],
    dpad: (i32, i32),
    sticks: [(i32, i32); 2],
    extra: u32,
}

impl Sample {
    fn direction(&self, previous: Option<Direction>) -> Option<Direction> {
        let (dx, dy) = self.dpad;
        if let Some(direction) = direction(dx, dy, 1) {
            return Some(direction);
        }
        let strongest = self
            .sticks
            .iter()
            .copied()
            .max_by_key(|(x, y)| x.abs().max(y.abs()))?;
        if let Some(held) = previous {
            let (hx, hy) = held.delta();
            let strength = self
                .sticks
                .iter()
                .map(|(x, y)| x * hx + y * hy)
                .max()
                .unwrap_or(0);
            if strength >= STICK_RELEASE
                && strength + 6_000 > strongest.0.abs().max(strongest.1.abs())
            {
                return Some(held);
            }
        }
        direction(strongest.0, strongest.1, STICK_ENTER)
    }
}

fn direction(x: i32, y: i32, threshold: i32) -> Option<Direction> {
    if x.abs().max(y.abs()) < threshold {
        return None;
    }
    Some(if x.abs() >= y.abs() {
        if x < 0 {
            Direction::Left
        } else {
            Direction::Right
        }
    } else if y < 0 {
        Direction::Up
    } else {
        Direction::Down
    })
}

#[derive(Default)]
struct Navigation {
    buttons: [bool; BUTTON_ACTIONS.len()],
    direction: Option<Direction>,
    repeat_at: Option<Instant>,
    armed: bool,
    extra: u32,
    fresh: bool,
}

impl Navigation {
    fn update(&mut self, sample: Sample, focused: bool, now: Instant) -> Option<Action> {
        let new_direction = sample.direction(self.direction);
        let pressed = sample
            .buttons
            .iter()
            .zip(self.buttons)
            .position(|(down, old)| *down && !old);
        self.buttons = sample.buttons;
        let extra_pressed = sample.extra & !self.extra != 0;
        self.extra = sample.extra;
        self.fresh = false;
        if !focused || !self.armed {
            self.armed = focused
                && new_direction.is_none()
                && !self.buttons.contains(&true)
                && self.extra == 0;
            self.direction = None;
            self.repeat_at = None;
            return None;
        }

        let moved = new_direction != self.direction;
        self.fresh = pressed.is_some() || extra_pressed || (moved && new_direction.is_some());
        self.direction = new_direction;
        let navigation = if moved {
            self.repeat_at = new_direction.map(|_| now + FIRST_REPEAT);
            new_direction.map(Action::Move)
        } else if self.repeat_at.is_some_and(|deadline| now >= deadline) {
            self.repeat_at = Some(now + REPEAT);
            new_direction.map(Action::Move)
        } else {
            None
        };
        pressed.map(|index| BUTTON_ACTIONS[index]).or(navigation)
    }
}

#[derive(Clone, PartialEq, Eq)]
struct Device {
    id: i64,
    name: String,
    layout: i32,
}

impl Device {
    fn new(id: i64, name: *const std::ffi::c_char, layout: i32, vendor: u16) -> Self {
        let name = if name.is_null() {
            String::from("Gamepad")
        } else {
            unsafe { std::ffi::CStr::from_ptr(name) }
                .to_string_lossy()
                .trim()
                .to_owned()
        };
        let name = if name.is_empty() {
            String::from("Gamepad")
        } else {
            name
        };
        let lower = name.to_ascii_lowercase();
        let layout = match (layout, vendor) {
            (1..=3, _) => layout,
            (_, 0x054c) => 2,
            (_, 0x057e) => 3,
            (_, 0x045e) => 1,
            _ if ["dualsense", "dualshock", "playstation"]
                .iter()
                .any(|family| lower.contains(family)) =>
            {
                2
            }
            _ if ["nintendo", "joy-con", "switch pro"]
                .iter()
                .any(|family| lower.contains(family)) =>
            {
                3
            }
            _ if lower.contains("xbox") || lower.contains("xinput") => 1,
            _ => 0,
        };
        Self { id, name, layout }
    }
}

fn sdl3_layout(kind: SDL_GamepadType) -> i32 {
    match kind {
        SDL_GAMEPAD_TYPE_PS3 | SDL_GAMEPAD_TYPE_PS4 | SDL_GAMEPAD_TYPE_PS5 => 2,
        SDL_GAMEPAD_TYPE_NINTENDO_SWITCH_PRO
        | SDL_GAMEPAD_TYPE_NINTENDO_SWITCH_JOYCON_LEFT
        | SDL_GAMEPAD_TYPE_NINTENDO_SWITCH_JOYCON_RIGHT
        | SDL_GAMEPAD_TYPE_NINTENDO_SWITCH_JOYCON_PAIR => 3,
        SDL_GAMEPAD_TYPE_XBOX360 | SDL_GAMEPAD_TYPE_XBOXONE | SDL_GAMEPAD_TYPE_STEAM => 1,
        _ => 0,
    }
}

struct Pad {
    id: SDL_JoystickID,
    device: Device,
    handle: NonNull<SDL_Gamepad>,
    navigation: Navigation,
}

impl Pad {
    fn read(&self) -> Sample {
        let button = |button| unsafe { SDL_GetGamepadButton(self.handle.as_ptr(), button) };
        let axis = |axis| unsafe { i32::from(SDL_GetGamepadAxis(self.handle.as_ptr(), axis)) };
        Sample {
            buttons: [
                button(SDL_GAMEPAD_BUTTON_EAST),
                button(SDL_GAMEPAD_BUTTON_NORTH),
                button(SDL_GAMEPAD_BUTTON_SOUTH),
                button(SDL_GAMEPAD_BUTTON_LEFT_SHOULDER),
                button(SDL_GAMEPAD_BUTTON_RIGHT_SHOULDER),
                button(SDL_GAMEPAD_BUTTON_START),
                button(SDL_GAMEPAD_BUTTON_WEST),
            ],
            dpad: (
                i32::from(button(SDL_GAMEPAD_BUTTON_DPAD_RIGHT))
                    - i32::from(button(SDL_GAMEPAD_BUTTON_DPAD_LEFT)),
                i32::from(button(SDL_GAMEPAD_BUTTON_DPAD_DOWN))
                    - i32::from(button(SDL_GAMEPAD_BUTTON_DPAD_UP)),
            ),
            sticks: [
                (axis(SDL_GAMEPAD_AXIS_LEFTX), axis(SDL_GAMEPAD_AXIS_LEFTY)),
                (axis(SDL_GAMEPAD_AXIS_RIGHTX), axis(SDL_GAMEPAD_AXIS_RIGHTY)),
            ],
            extra: [
                SDL_GAMEPAD_BUTTON_BACK,
                SDL_GAMEPAD_BUTTON_GUIDE,
                SDL_GAMEPAD_BUTTON_LEFT_STICK,
                SDL_GAMEPAD_BUTTON_RIGHT_STICK,
                SDL_GAMEPAD_BUTTON_MISC1,
                SDL_GAMEPAD_BUTTON_TOUCHPAD,
                SDL_GAMEPAD_BUTTON_RIGHT_PADDLE1,
                SDL_GAMEPAD_BUTTON_LEFT_PADDLE1,
                SDL_GAMEPAD_BUTTON_RIGHT_PADDLE2,
                SDL_GAMEPAD_BUTTON_LEFT_PADDLE2,
            ]
            .into_iter()
            .enumerate()
            .fold(0, |bits, (index, key)| {
                bits | (u32::from(button(key)) << index)
            }) | (u32::from(axis(SDL_GAMEPAD_AXIS_LEFT_TRIGGER) > STICK_ENTER) << 16)
                | (u32::from(axis(SDL_GAMEPAD_AXIS_RIGHT_TRIGGER) > STICK_ENTER) << 17),
        }
    }
}

impl Drop for Pad {
    fn drop(&mut self) {
        unsafe { SDL_CloseGamepad(self.handle.as_ptr()) };
    }
}

struct Gamepads {
    pads: Vec<Pad>,
}

impl Gamepads {
    fn new() -> Result<Self, String> {
        unsafe {
            SDL_SetMainReady();
            SDL_SetHint(SDL_HINT_JOYSTICK_ALLOW_BACKGROUND_EVENTS, c"1".as_ptr());
            SDL_SetHint(SDL_HINT_WINDOWS_ENABLE_MESSAGELOOP, c"0".as_ptr());
            if !SDL_InitSubSystem(SDL_INIT_GAMEPAD) {
                return Err(std::ffi::CStr::from_ptr(SDL_GetError())
                    .to_string_lossy()
                    .into_owned());
            }
        }
        Ok(Self { pads: Vec::new() })
    }

    fn poll(&mut self, focused: bool) -> Option<Action> {
        let mut event = std::mem::MaybeUninit::<SDL_Event>::uninit();
        while unsafe { SDL_PollEvent(event.as_mut_ptr()) } {
            let event = unsafe { event.assume_init() };
            match SDL_EventType(unsafe { event.r#type }) {
                SDL_EventType::GAMEPAD_ADDED => {
                    let id = unsafe { event.gdevice.which };
                    if !self.pads.iter().any(|pad| pad.id == id) {
                        if let Some(handle) = NonNull::new(unsafe { SDL_OpenGamepad(id) }) {
                            let device = unsafe {
                                let pad = handle.as_ptr();
                                let layout = sdl3_layout(SDL_GetRealGamepadType(pad));
                                let layout = if layout == 0 {
                                    sdl3_layout(SDL_GetGamepadType(pad))
                                } else {
                                    layout
                                };
                                Device::new(
                                    i64::from(id.0),
                                    SDL_GetGamepadName(pad),
                                    layout,
                                    SDL_GetGamepadVendor(pad),
                                )
                            };
                            self.pads.push(Pad {
                                id,
                                device,
                                handle,
                                navigation: Navigation::default(),
                            });
                        }
                    }
                }
                SDL_EventType::GAMEPAD_REMOVED => {
                    let id = unsafe { event.gdevice.which };
                    self.pads.retain(|pad| pad.id != id);
                }
                _ => {}
            }
        }

        let now = Instant::now();
        let mut action = None;
        for pad in &mut self.pads {
            let next = pad.navigation.update(pad.read(), focused, now);
            action = action.or(next);
        }
        action
    }
}

impl Drop for Gamepads {
    fn drop(&mut self) {
        self.pads.clear();
        unsafe { SDL_QuitSubSystem(SDL_INIT_GAMEPAD) };
    }
}

enum ControllerInput {
    Sdl3(Gamepads),
    Sdl2(sdl2::Gamepads),
}

impl ControllerInput {
    fn new() -> Option<Self> {
        let prefer_sdl2 =
            std::env::var("MUKYU_CONTROLLER_BACKEND").is_ok_and(|value| value == "sdl2");
        let backends = if prefer_sdl2 {
            [Self::sdl2, Self::sdl3]
        } else {
            [Self::sdl3, Self::sdl2]
        };
        backends.into_iter().find_map(|open| open())
    }

    fn sdl3() -> Option<Self> {
        match Gamepads::new() {
            Ok(gamepads) => Some(Self::Sdl3(gamepads)),
            Err(error) => {
                eprintln!("SDL3 controller backend unavailable: {error}");
                None
            }
        }
    }

    fn sdl2() -> Option<Self> {
        match sdl2::Gamepads::new() {
            Ok(gamepads) => Some(Self::Sdl2(gamepads)),
            Err(error) => {
                eprintln!("SDL2 controller backend unavailable: {error}");
                None
            }
        }
    }

    fn poll(&mut self, focused: bool) -> Option<Action> {
        match self {
            Self::Sdl3(gamepads) => gamepads.poll(focused),
            Self::Sdl2(gamepads) => gamepads.poll(focused),
        }
    }

    fn devices(&self) -> impl Iterator<Item = &Device> {
        let sdl3 = match self {
            Self::Sdl3(pads) => pads.pads.as_slice(),
            _ => &[],
        };
        let sdl2 = match self {
            Self::Sdl2(pads) => Some(pads),
            _ => None,
        };
        sdl3.iter()
            .map(|pad| &pad.device)
            .chain(sdl2.into_iter().flat_map(sdl2::Gamepads::devices))
    }

    fn fresh_device(&self) -> Option<&Device> {
        match self {
            Self::Sdl3(gamepads) => gamepads
                .pads
                .iter()
                .find(|pad| pad.navigation.fresh)
                .map(|pad| &pad.device),
            Self::Sdl2(gamepads) => gamepads.fresh_device(),
        }
    }
}

pub(super) fn focused(window: &Window) -> bool {
    window
        .with_winit_window(|native| native.has_focus())
        .unwrap_or(false)
}

pub(super) fn setup_ui(c: &Ctx) {
    let api = c.app.global::<ControllerApi>();
    {
        let settings = c.theme.borrow();
        api.set_mode(settings.controller_ui);
        api.set_layout(settings.controller_layout);
    }
    api.on_set_mode(|mode| {
        if !(0..=2).contains(&mode) {
            return;
        }
        let c = ctx();
        c.app.global::<ControllerApi>().set_mode(mode);
        let mut settings = c.theme.borrow_mut();
        settings.controller_ui = mode;
        settings.save();
        reader_ui::sync_controller(&c);
    });
    api.on_set_layout(|layout| {
        if !(0..=3).contains(&layout) {
            return;
        }
        let c = ctx();
        c.app.global::<ControllerApi>().set_layout(layout);
        let mut settings = c.theme.borrow_mut();
        settings.controller_layout = layout;
        settings.save();
        reader_ui::sync_controller(&c);
    });
}

pub(super) fn desktop_input(event: &slint::winit_030::winit::event::WindowEvent) {
    use slint::winit_030::winit::event::{ElementState, KeyEvent, WindowEvent};
    if matches!(
        event,
        WindowEvent::CursorMoved { .. }
            | WindowEvent::MouseWheel { .. }
            | WindowEvent::MouseInput {
                state: ElementState::Pressed,
                ..
            }
            | WindowEvent::KeyboardInput {
                event: KeyEvent {
                    state: ElementState::Pressed,
                    ..
                },
                ..
            }
    ) {
        let c = ctx();
        if c.app.get_controller_active() {
            set_controller_input(&c, false);
        }
    }
}

fn set_controller_input(c: &Ctx, active: bool) {
    let api = c.app.global::<ControllerApi>();
    c.app.set_controller_active(active);
    c.app.global::<GamesApi>().set_controller_active(active);
    if api.get_controller_input() != active {
        api.set_controller_input(active);
        reader_ui::sync_controller(c);
    }
}

pub(super) fn start() -> Option<Rc<Timer>> {
    let gamepads = std::cell::RefCell::new(ControllerInput::new()?);
    let timer = Rc::new(Timer::default());
    let weak_timer = Rc::downgrade(&timer);
    let interval = std::cell::Cell::new(IDLE_POLL);
    let connected = std::cell::RefCell::new(Vec::<Device>::new());
    let last_pad = std::cell::Cell::new(None::<i64>);
    timer.start(TimerMode::Repeated, IDLE_POLL, move || {
        let c = ctx();
        let reader = reader_ui::focused_reader(&c);
        let active = (reader.is_some() || focused(c.app.window()))
            && !c.app.global::<GameSettingsApi>().get_picker_open();
        let mut gamepads = gamepads.borrow_mut();
        let action = gamepads.poll(active);
        let mut known = connected.borrow_mut();
        let api = c.app.global::<ControllerApi>();
        if !gamepads.devices().eq(known.iter()) {
            *known = gamepads.devices().cloned().collect();
            let devices = known
                .iter()
                .map(|device| ControllerDevice {
                    name: device.name.as_str().into(),
                    layout: device.layout,
                })
                .collect::<Vec<_>>();
            api.set_devices(slint::ModelRc::new(slint::VecModel::from(devices)));
        }
        let fresh = gamepads.fresh_device();
        if let Some(device) = fresh {
            last_pad.set(Some(device.id));
        }
        let selected = known
            .iter()
            .find(|device| Some(device.id) == last_pad.get())
            .or(known.first());
        let layout = selected.map_or(1, |device| device.layout.max(1));
        if api.get_detected_layout() != layout {
            api.set_detected_layout(layout);
            reader_ui::sync_controller(&c);
        }
        let switched = fresh.is_some() && !c.app.get_controller_active();
        if switched && action != Some(Action::Favorite) {
            set_controller_input(&c, true);
        } else if known.is_empty() && c.app.get_controller_active() {
            set_controller_input(&c, false);
        }
        let next_interval = if known.is_empty() || !active {
            IDLE_POLL
        } else {
            ACTIVE_POLL
        };
        if interval.replace(next_interval) != next_interval {
            if let Some(timer) = weak_timer.upgrade() {
                timer.set_interval(next_interval);
            }
        }
        if let Some(action) = action.filter(|_| switched || c.app.get_controller_active()) {
            dispatch(&c, reader.as_ref(), action);
        }
        if switched && action == Some(Action::Favorite) {
            set_controller_input(&c, true);
        }
    });
    Some(timer)
}

fn key(window: &Window, key: Key) {
    window.dispatch_event(WindowEvent::KeyPressed { text: key.into() });
    window.dispatch_event(WindowEvent::KeyReleased { text: key.into() });
}

fn popup_action(window: &Window, action: Action) {
    match action {
        Action::Back => key(window, Key::Escape),
        Action::Accept => key(window, Key::Return),
        Action::Move(Direction::Up) => key(window, Key::UpArrow),
        Action::Move(Direction::Down) => key(window, Key::DownArrow),
        _ => {}
    }
}

fn dispatch_reader(reader: &crate::ReaderWindow, action: Action) {
    match action {
        Action::Accept => reader.invoke_poke(),
        Action::Back => reader.invoke_close_reader(),
        Action::Move(Direction::Right) => reader.invoke_next(),
        Action::Move(Direction::Left) => reader.invoke_prev(),
        _ => {}
    }
}

fn dispatch(c: &Rc<Ctx>, reader: Option<&crate::ReaderWindow>, action: Action) {
    if let Some(reader) = reader {
        dispatch_reader(reader, action);
        return;
    }

    if action == Action::Back {
        c.app.invoke_controller_cancel_press();
    }

    let settings = c.app.global::<SettingsApi>();
    let popup = c.app.global::<WindowInfo>().get_menu_open();
    let update_overlay =
        c.app.global::<UpdateApi>().get_open() || c.app.global::<ChangelogApi>().get_open();
    let action_dialog =
        c.app.global::<DialogApi>().get_open() || c.app.global::<DownloadApi>().get_open();
    let overlay = settings.get_open()
        || update_overlay
        || action_dialog
        || c.app.global::<AddGameApi>().get_open()
        || c.app.get_game_settings_active();
    let api = c.app.global::<AppApi>();
    if popup {
        popup_action(c.app.window(), action);
        return;
    }
    if overlay {
        match action {
            Action::Back => api.invoke_escape(),
            Action::Accept => c.app.invoke_controller_dialog_accept(),
            Action::Move(direction) => {
                let (x, y) = direction.delta();
                c.app.invoke_controller_dialog_move(x, y);
            }
            _ => {}
        }
        return;
    }
    if action == Action::Favorite {
        c.app.invoke_controller_favorite();
        return;
    }

    match action {
        Action::Move(direction) => {
            let (x, y) = direction.delta();
            c.app.invoke_controller_move(x, y);
        }
        Action::Accept => c.app.invoke_controller_accept(),
        Action::GameSettings => c.app.invoke_controller_settings(),
        Action::AppSettings => c.app.invoke_controller_app_settings(),
        Action::PreviousTab | Action::NextTab => {
            let step = if action == Action::PreviousTab { -1 } else { 1 };
            let current = api.get_tab();
            let tab = adjacent_tab(current, step);
            if tab != current {
                api.set_tab(tab);
                api.invoke_tab_changed(tab);
            }
        }
        Action::Back | Action::Favorite => {}
    }
}

fn adjacent_tab(current: i32, step: i32) -> i32 {
    (current + step).clamp(0, 4)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shoulder_tab_navigation_stops_at_both_ends() {
        assert_eq!([0, 1, 2, 3, 4].map(|tab| adjacent_tab(tab, -1)), [0, 0, 1, 2, 3]);
        assert_eq!([0, 1, 2, 3, 4].map(|tab| adjacent_tab(tab, 1)), [1, 2, 3, 4, 4]);
    }

    #[test]
    fn both_sticks_and_dpad_support_immediate_motion_and_repeats() {
        let now = Instant::now();
        let mut nav = Navigation::default();
        assert_eq!(nav.update(Sample::default(), true, now), None);
        let right_stick = || Sample {
            sticks: [(100, 0), (24_000, 1_000)],
            ..Sample::default()
        };
        assert_eq!(
            nav.update(right_stick(), true, now),
            Some(Action::Move(Direction::Right))
        );
        assert_eq!(
            nav.update(right_stick(), true, now + Duration::from_millis(50)),
            None
        );
        assert_eq!(
            nav.update(right_stick(), true, now + FIRST_REPEAT),
            Some(Action::Move(Direction::Right))
        );
        let left_stick = Sample {
            sticks: [(1_000, -23_000), (0, 0)],
            ..Sample::default()
        };
        assert_eq!(
            nav.update(left_stick, true, now + FIRST_REPEAT),
            Some(Action::Move(Direction::Up))
        );
        let dpad = Sample {
            dpad: (-1, 0),
            sticks: [(23_000, 0), (0, 0)],
            ..Sample::default()
        };
        assert_eq!(
            nav.update(dpad, true, now + FIRST_REPEAT),
            Some(Action::Move(Direction::Left))
        );
    }

    #[test]
    fn sdl_gamepad_hotplug_maps_physical_controls() {
        use sdl3_sys::joystick::{
            SDL_AttachVirtualJoystick, SDL_DetachVirtualJoystick, SDL_SetJoystickVirtualAxis,
            SDL_SetJoystickVirtualButton, SDL_VirtualJoystickDesc, SDL_JOYSTICK_TYPE_GAMEPAD,
        };

        let mut gamepads = Gamepads::new().expect("SDL gamepad subsystem");
        let desc = SDL_VirtualJoystickDesc {
            r#type: SDL_JOYSTICK_TYPE_GAMEPAD.0 as u16,
            naxes: SDL_GAMEPAD_AXIS_COUNT.0 as u16,
            nbuttons: SDL_GAMEPAD_BUTTON_COUNT.0 as u16,
            name: c"Mukyu test controller".as_ptr(),
            ..Default::default()
        };
        let id = unsafe { SDL_AttachVirtualJoystick(&desc) };
        assert_ne!(id.0, 0);
        assert_eq!(gamepads.poll(true), None);
        let pad = gamepads.pads.iter().find(|pad| pad.id == id).unwrap();
        assert_eq!(pad.device.name, "Mukyu test controller");
        assert!(!pad.navigation.fresh);
        let joystick = unsafe { SDL_GetGamepadJoystick(pad.handle.as_ptr()) };
        assert!(unsafe {
            SDL_SetJoystickVirtualButton(joystick, SDL_GAMEPAD_BUTTON_SOUTH.0, true)
        });
        assert_eq!(gamepads.poll(true), Some(Action::Accept));
        assert!(
            gamepads
                .pads
                .iter()
                .find(|pad| pad.id == id)
                .unwrap()
                .navigation
                .fresh
        );
        assert_eq!(gamepads.poll(true), None);
        assert!(
            !gamepads
                .pads
                .iter()
                .find(|pad| pad.id == id)
                .unwrap()
                .navigation
                .fresh
        );
        assert!(unsafe {
            SDL_SetJoystickVirtualButton(joystick, SDL_GAMEPAD_BUTTON_SOUTH.0, false)
        });
        assert!(unsafe {
            SDL_SetJoystickVirtualButton(joystick, SDL_GAMEPAD_BUTTON_NORTH.0, true)
        });
        assert_eq!(gamepads.poll(true), Some(Action::GameSettings));
        assert!(unsafe {
            SDL_SetJoystickVirtualButton(joystick, SDL_GAMEPAD_BUTTON_NORTH.0, false)
        });
        assert!(unsafe { SDL_SetJoystickVirtualButton(joystick, SDL_GAMEPAD_BUTTON_EAST.0, true) });
        assert_eq!(gamepads.poll(true), Some(Action::Back));
        assert!(unsafe {
            SDL_SetJoystickVirtualButton(joystick, SDL_GAMEPAD_BUTTON_EAST.0, false)
        });
        let set_button = |button: SDL_GamepadButton, pressed| {
            assert!(unsafe { SDL_SetJoystickVirtualButton(joystick, button.0, pressed) });
        };
        set_button(SDL_GAMEPAD_BUTTON_LEFT_SHOULDER, true);
        assert_eq!(gamepads.poll(true), Some(Action::PreviousTab));
        set_button(SDL_GAMEPAD_BUTTON_LEFT_SHOULDER, false);
        set_button(SDL_GAMEPAD_BUTTON_RIGHT_SHOULDER, true);
        assert_eq!(gamepads.poll(true), Some(Action::NextTab));
        set_button(SDL_GAMEPAD_BUTTON_RIGHT_SHOULDER, false);
        set_button(SDL_GAMEPAD_BUTTON_WEST, true);
        assert_eq!(gamepads.poll(true), Some(Action::Favorite));
        assert!(unsafe {
            SDL_SetJoystickVirtualAxis(joystick, SDL_GAMEPAD_AXIS_RIGHT_TRIGGER.0, i16::MAX)
        });
        assert_eq!(gamepads.poll(true), None);
        assert!(unsafe { SDL_DetachVirtualJoystick(id) });
        assert_eq!(gamepads.poll(true), None);
        assert!(gamepads.pads.iter().all(|pad| pad.id != id));
    }

    #[test]
    fn hints_switch_only_on_new_input() {
        let now = Instant::now();
        let mut nav = Navigation::default();
        let right = || Sample {
            dpad: (1, 0),
            ..Sample::default()
        };
        nav.update(Sample::default(), true, now);
        assert!(!nav.fresh);
        nav.update(right(), true, now);
        assert!(nav.fresh);
        assert_eq!(
            nav.update(right(), true, now + FIRST_REPEAT),
            Some(Action::Move(Direction::Right))
        );
        assert!(!nav.fresh);
        nav.update(Sample::default(), true, now + FIRST_REPEAT);
        assert!(!nav.fresh);
        let trigger = Sample {
            extra: 1 << 16,
            ..Sample::default()
        };
        assert_eq!(nav.update(trigger, true, now + FIRST_REPEAT), None);
        assert!(nav.fresh);
    }

    #[test]
    fn held_actions_cannot_repeat_or_fire_after_focus_returns() {
        let now = Instant::now();
        let mut nav = Navigation::default();
        let south = || Sample {
            buttons: [false, false, true, false, false, false, false],
            ..Sample::default()
        };
        assert_eq!(nav.update(Sample::default(), true, now), None);
        assert_eq!(nav.update(south(), true, now), Some(Action::Accept));
        assert_eq!(nav.update(south(), true, now + FIRST_REPEAT), None);
        assert_eq!(nav.update(south(), false, now), None);
        assert_eq!(nav.update(south(), true, now), None);
        assert_eq!(nav.update(Sample::default(), true, now), None);
        assert_eq!(nav.update(south(), true, now), Some(Action::Accept));
    }
}
