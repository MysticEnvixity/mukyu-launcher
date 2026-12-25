mod controller;
mod cover_art;

pub mod games_ui;
pub mod music_ui;
pub mod onecc_ui;
pub mod print_ui;
pub mod reader_ui;
pub mod update_ui;

use std::cell::RefCell;
use std::collections::VecDeque;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};

use slint::{ComponentHandle, Model, ModelRc, VecModel};

use crate::theme::{self, Renderer, Rgb, ThemeSettings};
use crate::{AppApi, AppWindow, DialogApi, DialogButton, SettingsApi, Theme};

pub const ACCENT: i32 = 0;
pub const DANGER: i32 = 1;
pub const NEUTRAL: i32 = 2;
const WINDOW_CORNER_RADIUS: f32 = 22.0;

type Response = Box<dyn FnOnce(usize)>;

struct PendingDialog {
    heading: String,
    message: String,
    buttons: Vec<(String, i32)>,
    cancel: usize,
    on_response: Option<Response>,
}

pub struct Ctx {
    pub app: AppWindow,
    theme: RefCell<ThemeSettings>,
    dark: RefCell<bool>,
    dialogs: RefCell<VecDeque<PendingDialog>>,
    active_dialog: RefCell<Option<PendingDialog>>,
    pub games: RefCell<games_ui::GamesState>,
    pub music: RefCell<music_ui::MusicState>,
    pub onecc: RefCell<onecc_ui::OneccState>,
    pub print: RefCell<print_ui::PrintState>,
    pub readers: RefCell<Vec<reader_ui::Reader>>,
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    timers: RefCell<Vec<slint::Timer>>,
}

thread_local! {
    static CTX: RefCell<Option<Rc<Ctx>>> = const { RefCell::new(None) };
}

pub fn ctx() -> Rc<Ctx> {
    CTX.with(|c| c.borrow().clone().expect("UI context"))
}

pub fn post(f: impl FnOnce(&Rc<Ctx>) + Send + 'static) {
    let _ = slint::invoke_from_event_loop(move || {
        if let Some(c) = CTX.with(|c| c.borrow().clone()) {
            f(&c);
        }
    });
}

pub fn after(ms: u64, f: impl FnOnce() + 'static) {
    slint::Timer::single_shot(std::time::Duration::from_millis(ms), f);
}

/// Bring the launcher window back in front of other windows.
#[cfg_attr(windows, allow(dead_code))]
pub fn focus_window(c: &Rc<Ctx>) {
    let _ = c.app.show();
    c.app.window().set_minimized(false);
    crate::platform::raise_window(&c.app.window());
}

/// Show the thprac file chooser and save the picked executable. `done` runs on
/// the UI thread after the new path is saved.
pub fn choose_thprac_async(done: impl FnOnce(&Rc<Ctx>, PathBuf) + Send + 'static) {
    let start = crate::thprac::configured()
        .and_then(|p| p.parent().map(|d| d.to_path_buf()))
        .or_else(dirs::document_dir);
    std::thread::spawn(move || {
        let picked = crate::filepicker::pick_blocking(
            "Select the thprac executable",
            &["*.exe"],
            "Executable files",
            start.as_deref(),
        );
        post(move |c| match picked {
            crate::filepicker::Picked::File(path) => match crate::thprac::set_path(&path.display().to_string()) {
                Ok(exe) => {
                    c.app.global::<SettingsApi>().set_thprac_path(exe.display().to_string().into());
                    done(c, exe);
                }
                Err(e) => c.message("thprac path not set", &e),
            },
            crate::filepicker::Picked::Cancelled => {}
            crate::filepicker::Picked::Unavailable => {
                c.message("No file chooser available", "The file dialog could not be opened. Put the path of thprac.exe in %APPDATA%\\mukyulauncher\\thprac.json instead.");
            }
        });
    });
}

pub fn color(rgb: Rgb) -> slint::Color {
    let c = |v: f64| v.round().clamp(0.0, 255.0) as u8;
    slint::Color::from_rgb_u8(c(rgb[0]), c(rgb[1]), c(rgb[2]))
}

pub fn model<T: Clone + 'static>(items: Vec<T>) -> ModelRc<T> {
    ModelRc::new(VecModel::from(items))
}


impl Ctx {
    pub fn dialog(&self, heading: &str, message: &str, buttons: &[(&str, i32)], cancel: usize, on_response: Option<Response>) {
        self.dialogs.borrow_mut().push_back(PendingDialog {
            heading: heading.into(),
            message: message.into(),
            buttons: buttons.iter().map(|(t, r)| (t.to_string(), *r)).collect(),
            cancel,
            on_response,
        });
        if self.active_dialog.borrow().is_none() {
            self.next_dialog();
        }
    }

    pub fn message(&self, heading: &str, message: &str) {
        self.dialog(heading, message, &[("OK", ACCENT)], 0, None);
    }

    fn next_dialog(&self) {
        let next = self.dialogs.borrow_mut().pop_front();
        let api = self.app.global::<DialogApi>();
        match next {
            Some(d) => {
                api.set_heading(d.heading.clone().into());
                api.set_message(d.message.clone().into());
                api.set_buttons(model(
                    d.buttons.iter().map(|(t, r)| DialogButton { text: t.into(), role: *r }).collect(),
                ));
                api.set_cancel_index(d.cancel as i32);
                api.set_open(true);
                *self.active_dialog.borrow_mut() = Some(d);
            }
            None => api.set_open(false),
        }
    }

    fn respond(&self, index: usize) {
        let Some(mut d) = self.active_dialog.borrow_mut().take() else { return };
        let callback = d.on_response.take();
        self.next_dialog();
        if let Some(cb) = callback {
            after(0, move || cb(index));
        }
    }

    pub fn dialog_open(&self) -> bool {
        self.active_dialog.borrow().is_some()
    }
}


pub fn hsv_to_rgb(h: f64, s: f64, v: f64) -> Rgb {
    let h = h.rem_euclid(1.0) * 6.0;
    let (s, v) = (s.clamp(0.0, 1.0), v.clamp(0.0, 1.0));
    let i = h.floor();
    let f = h - i;
    let (p, q, t) = (v * (1.0 - s), v * (1.0 - s * f), v * (1.0 - s * (1.0 - f)));
    let (r, g, b) = match i as i32 % 6 {
        0 => (v, t, p),
        1 => (q, v, p),
        2 => (p, v, t),
        3 => (p, q, v),
        4 => (t, p, v),
        _ => (v, p, q),
    };
    [r * 255.0, g * 255.0, b * 255.0]
}

pub fn hex_to_hsv(hex: &str) -> Option<(f64, f64, f64)> {
    let hex = theme::normalize_hex(hex)?;
    if hex.len() != 7 {
        return None;
    }
    let [r, g, b] = theme::hex_rgb(&hex).map(|c| c / 255.0);
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let v = max;
    if max == min {
        return Some((0.0, 0.0, v));
    }
    let s = (max - min) / max;
    let rc = (max - r) / (max - min);
    let gc = (max - g) / (max - min);
    let bc = (max - b) / (max - min);
    let h = if r == max { bc - gc } else if g == max { 2.0 + rc - bc } else { 4.0 + gc - rc };
    Some(((h / 6.0).rem_euclid(1.0), s, v))
}

impl Ctx {
    pub fn is_dark(&self) -> bool {
        *self.dark.borrow()
    }

    pub fn apply_theme(&self, save: bool) {
        let settings = self.theme.borrow().clone();
        let palette = theme::manual_palette(&settings.mode, &settings.accent_color);
        let dark = palette.is_dark();
        let t = self.app.global::<Theme>();
        t.set_bg(color(palette.bg));
        t.set_surface(color(palette.surface));
        t.set_surface_alt(color(palette.surface_alt));
        t.set_surface_high(color(palette.surface_high));
        t.set_popover(color(palette.popover));
        t.set_fg(color(palette.fg));
        t.set_fg_dim(color(palette.fg_dim));
        t.set_fg_disabled(color(palette.fg_disabled));
        t.set_accent(color(palette.accent));
        t.set_accent_hover(color(palette.accent_hover));
        t.set_on_accent(color(palette.on_accent));
        t.set_dark(dark);
        *self.dark.borrow_mut() = dark;
        let s = self.app.global::<SettingsApi>();
        s.set_dark(dark);
        s.set_accent(settings.accent_color.clone().into());
        if save {
            settings.save();
        }
        music_ui::refresh_palette(self);
    }

    fn set_accent(&self, hex: &str, save: bool) {
        let Some(hex) = theme::normalize_hex(hex) else { return };
        self.theme.borrow_mut().accent_color = hex;
        self.apply_theme(save);
    }

    fn sync_picker(&self) {
        let accent = self.theme.borrow().accent_color.clone();
        let s = self.app.global::<SettingsApi>();
        if let Some((h, sat, v)) = hex_to_hsv(&accent) {
            if sat > 0.02 && v > 0.02 {
                s.set_hue(h as f32);
            }
            s.set_sat(sat as f32);
            s.set_val(v as f32);
        }
        s.set_hex_text(accent.into());
    }
}

fn setup_settings(c: &Rc<Ctx>) {
    let s = c.app.global::<SettingsApi>();
    if cfg!(windows) {
        s.set_build_title("Windows build".into());
    } else {
        let os = if cfg!(target_os = "linux") { "Linux" } else { std::env::consts::OS };
        s.set_build_title(format!("{os} build").into());
    }
    s.set_build_arch(std::env::consts::ARCH.into());
    s.set_version(env!("CARGO_PKG_VERSION").into());
    s.set_system_title_bar(c.theme.borrow().system_title_bar);
    s.on_set_system_title_bar(|enabled| {
        let c = ctx();
        c.app.global::<SettingsApi>().set_system_title_bar(enabled);
        let mut settings = c.theme.borrow_mut();
        settings.system_title_bar = enabled;
        settings.save();
    });
    s.set_hide_library_view_button(c.theme.borrow().hide_library_view_button);
    s.on_set_hide_library_view_button(|hidden| {
        let c = ctx();
        c.app.global::<SettingsApi>().set_hide_library_view_button(hidden);
        let mut settings = c.theme.borrow_mut();
        settings.hide_library_view_button = hidden;
        settings.save();
    });
    s.set_show_clear_badges(c.theme.borrow().show_clear_badges);
    s.on_set_show_clear_badges(|on| {
        let c = ctx();
        c.app.global::<SettingsApi>().set_show_clear_badges(on);
        let mut settings = c.theme.borrow_mut();
        settings.show_clear_badges = on;
        settings.save();
    });
    s.set_show_group_headings(c.theme.borrow().show_group_headings);
    s.on_set_show_group_headings(|on| {
        let c = ctx();
        c.app.global::<SettingsApi>().set_show_group_headings(on);
        {
            let mut settings = c.theme.borrow_mut();
            settings.show_group_headings = on;
            settings.save();
        }
        games_ui::rebuild_cards(&c);
    });
    s.set_show_game_type_labels(c.theme.borrow().show_game_type_labels);
    s.on_set_show_game_type_labels(|on| {
        let c = ctx();
        c.app.global::<SettingsApi>().set_show_game_type_labels(on);
        let mut settings = c.theme.borrow_mut();
        settings.show_game_type_labels = on;
        settings.save();
    });
    s.set_show_last_played(c.theme.borrow().show_last_played);
    s.on_set_show_last_played(|on| {
        let c = ctx();
        c.app.global::<SettingsApi>().set_show_last_played(on);
        let mut settings = c.theme.borrow_mut();
        settings.show_last_played = on;
        settings.save();
    });
    s.set_confirm_stop_game(c.theme.borrow().confirm_stop_game);
    s.on_set_confirm_stop_game(|on| {
        let c = ctx();
        c.app.global::<SettingsApi>().set_confirm_stop_game(on);
        let mut settings = c.theme.borrow_mut();
        settings.confirm_stop_game = on;
        settings.save();
    });
    // thprac auto-inject: the user picks thprac.exe once in General settings.
    let thprac_shown = crate::thprac::configured()
        .map(|p| p.display().to_string())
        .unwrap_or_else(crate::thprac::saved_path);
    s.set_thprac_path(thprac_shown.into());
    s.on_choose_thprac(|| {
        choose_thprac_async(|_, _| {});
    });
    s.on_clear_thprac(|| {
        let c = ctx();
        crate::thprac::clear_path();
        c.app.global::<SettingsApi>().set_thprac_path("".into());
    });
    s.set_auto_inject_thprac(c.theme.borrow().auto_inject_thprac);
    s.on_set_auto_inject_thprac(|on| {
        let c = ctx();
        c.app.global::<SettingsApi>().set_auto_inject_thprac(on);
        let mut settings = c.theme.borrow_mut();
        settings.auto_inject_thprac = on;
        settings.save();
    });
    s.set_close_after_thprac(c.theme.borrow().close_after_thprac);
    s.on_set_close_after_thprac(|close| {
        let c = ctx();
        c.app.global::<SettingsApi>().set_close_after_thprac(close);
        let mut settings = c.theme.borrow_mut();
        settings.close_after_thprac = close;
        settings.save();
    });
    s.set_thprac_error_in_launcher(c.theme.borrow().thprac_error_in_launcher);
    s.on_set_thprac_error_in_launcher(|in_launcher| {
        let c = ctx();
        c.app.global::<SettingsApi>().set_thprac_error_in_launcher(in_launcher);
        let mut settings = c.theme.borrow_mut();
        settings.thprac_error_in_launcher = in_launcher;
        settings.save();
    });
    s.set_opengl(c.theme.borrow().renderer == Renderer::Opengl);
    s.set_opengl_active(!c.app.global::<Theme>().get_software_rendering());
    s.on_set_renderer(|opengl| choose_renderer(&ctx(), opengl));
    controller::setup_ui(c);
    c.sync_picker();

    s.on_hsv_color(|h, sat, v| color(hsv_to_rgb(h as f64, sat as f64, v as f64)));
    s.on_close(|| {
        let c = ctx();
        let s = c.app.global::<SettingsApi>();
        s.set_picker_open(false);
        s.set_open(false);
        update_ui::reset_manual_check(&c);
    });
    s.on_set_dark(|dark| {
        let c = ctx();
        {
            let mut t = c.theme.borrow_mut();
            t.mode = if dark { "dark".into() } else { "light".into() };
        }
        c.apply_theme(true);
    });
    s.on_pick_preset(|hex| {
        let c = ctx();
        c.set_accent(&hex, true);
        c.sync_picker();
    });
    s.on_picker_changed(|h, sat, v, fin| {
        let c = ctx();
        let hex = theme::rgb_hex(hsv_to_rgb(h as f64, sat as f64, v as f64));
        c.app.global::<SettingsApi>().set_hex_text(hex.clone().into());
        c.set_accent(&hex, fin);
    });
    s.on_hex_entered(|text| {
        let c = ctx();
        let t = text.trim();
        let re = regex::Regex::new(r"^#?[0-9a-fA-F]{6}$").unwrap();
        if !re.is_match(t) {
            return;
        }
        c.set_accent(t, true);
        let s = c.app.global::<SettingsApi>();
        if let Some((h, sat, v)) = hex_to_hsv(t) {
            if sat > 0.02 && v > 0.02 {
                s.set_hue(h as f32);
            }
            s.set_sat(sat as f32);
            s.set_val(v as f32);
        }
    });
    s.on_step_hex(|index, step| {
        let c = ctx();
        let settings = c.app.global::<SettingsApi>();
        let mut digits: Vec<_> = settings.get_accent().trim_start_matches('#').chars().collect();
        let Some(digit) = digits.get_mut(index as usize) else { return };
        let Some(value) = digit.to_digit(16) else { return };
        *digit = char::from_digit((value as i32 + step).rem_euclid(16) as u32, 16).unwrap_or('0');
        let hex: slint::SharedString = format!("#{}", digits.into_iter().collect::<String>()).into();
        settings.set_hex_text(hex.clone());
        settings.invoke_hex_entered(hex);
    });
    s.on_open_github(|| {
        let _ = open::that_detached("https://github.com/MysticEnvixity/mukyu-launcher");
    });
}

fn choose_renderer(c: &Rc<Ctx>, opengl: bool) {
    let s = c.app.global::<SettingsApi>();
    if s.get_opengl() == opengl {
        return;
    }
    s.set_opengl(opengl);
    {
        let mut settings = c.theme.borrow_mut();
        settings.renderer = if opengl { Renderer::Opengl } else { Renderer::Software };
        settings.save();
    }
    if s.get_opengl_active() == opengl {
        return;
    }
    let name = if opengl { "OpenGL" } else { "software rendering" };
    c.dialog(
        &format!("Restart to use {name}?"),
        &format!("Mukyu Launcher needs to restart to switch to {name}. You can also restart it later."),
        &[("Later", NEUTRAL), ("Restart now", ACCENT)],
        0,
        Some(Box::new(|choice| {
            if choice != 1 {
                return;
            }
            let c = ctx();
            match crate::relaunch(None) {
                Ok(()) => quit(&c),
                Err(e) => c.message("Couldn't restart", &format!("Close and reopen Mukyu Launcher to apply the change. ({e})")),
            }
        })),
    );
}

fn show_opengl_error(c: &Rc<Ctx>, reason: &str) {
    let reason = if reason.is_empty() { String::new() } else { format!(" Reason: {reason}.") };
    c.dialog(
        "OpenGL couldn't start",
        &format!("Mukyu Launcher is using software rendering for now.{reason} We recommend switching back to software rendering so this doesn't happen again."),
        &[("Keep OpenGL", NEUTRAL), ("Use software rendering", ACCENT)],
        0,
        Some(Box::new(|choice| {
            if choice == 1 {
                choose_renderer(&ctx(), false);
            }
        })),
    );
}

fn setup_app_api(c: &Rc<Ctx>) {
    use slint::winit_030::{winit::event::WindowEvent, EventResult, WinitWindowAccessor};

    let a = c.app.global::<AppApi>();
    a.on_minimize_window(|| ctx().app.window().set_minimized(true));
    a.on_toggle_window_maximized(|| {
        let c = ctx();
        let window = c.app.window();
        if window.is_fullscreen() {
            window.set_fullscreen(false);
        } else {
            window.set_maximized(!window.is_maximized());
        }
    });
    a.on_close_window(|| {
        ctx().app.window().dispatch_event(slint::platform::WindowEvent::CloseRequested);
    });
    let app = c.app.as_weak();
    #[cfg(windows)]
    let mut corners = crate::platform::WindowCorners::default();
    c.app.window().on_winit_window_event(move |window, event| {
        controller::desktop_input(event);
        if matches!(event, WindowEvent::ScaleFactorChanged { .. }) {
            after(0, || {
                let c = ctx();
                if c.app.global::<Theme>().get_software_rendering() {
                    games_ui::load_covers(&c);
                    print_ui::scale_changed(&c);
                }
            });
        }
        if matches!(event, WindowEvent::RedrawRequested | WindowEvent::Resized(_) | WindowEvent::Focused(_)
            | WindowEvent::ScaleFactorChanged { .. })
        {
            if let Some(app) = app.upgrade() {
                if let Some(expanded) = window.with_winit_window(|native| {
                    let expanded = native.fullscreen().is_some() || native.is_maximized();
                    #[cfg(windows)]
                    corners.update(
                        native,
                        !app.global::<SettingsApi>().get_system_title_bar(),
                        expanded,
                        WINDOW_CORNER_RADIUS,
                    );
                    expanded
                }) {
                    app.global::<AppApi>().set_window_expanded(expanded);
                }
            }
        }
        EventResult::Propagate
    });
    a.on_tab_changed(|tab| {
        let c = ctx();
        if tab == 0 {
            games_ui::refresh_clears(&c);
        }
        if tab == 1 {
            music_ui::on_shown(&c);
        } else if tab == 2 {
            print_ui::on_shown(&c);
        }
        if tab == 3 {
            onecc_ui::reload(&c);
        }
        if tab == 4 {
            onecc_ui::refresh_stats(&c);
        }
    });
    a.on_escape(|| {
        let c = ctx();
        let changelog = c.app.global::<crate::ChangelogApi>();
        if changelog.get_open() {
            changelog.invoke_close();
        } else if update_ui::is_open(&c) {
            update_ui::close(&c);
        } else if c.dialog_open() {
            let cancel = c.active_dialog.borrow().as_ref().map(|d| d.cancel).unwrap_or(0);
            c.respond(cancel);
        } else if c.app.global::<crate::ExportApi>().get_open() {
            c.app.global::<crate::ExportApi>().set_open(false);
        } else if print_ui::download_open(&c) {
            print_ui::cancel_download(&c);
        } else if c.app.global::<SettingsApi>().get_picker_open() {
            c.app.global::<SettingsApi>().set_picker_open(false);
        } else if c.app.global::<SettingsApi>().get_open() {
            c.app.global::<SettingsApi>().invoke_close();
        } else if c.app.global::<crate::GamesApi>().get_settings_open() {
            games_ui::close_settings(&c);
        } else if c.app.global::<crate::AddGameApi>().get_open() {
            c.app.global::<crate::AddGameApi>().invoke_cancel();
        }
    });
    a.on_scrim_clicked(|| {
        let c = ctx();
        if c.dialog_open() || print_ui::download_open(&c) {
            return;
        }
        if c.app.global::<crate::ExportApi>().get_open() {
            c.app.global::<crate::ExportApi>().set_open(false);
        } else if c.app.global::<crate::AddGameApi>().get_open() {
            c.app.global::<crate::AddGameApi>().invoke_cancel();
        } else if c.app.global::<SettingsApi>().get_open() {
            c.app.global::<SettingsApi>().invoke_close();
        } else if c.app.global::<crate::GamesApi>().get_settings_open() {
            games_ui::close_settings(&c);
        }
    });
    let d = c.app.global::<DialogApi>();
    d.on_response(|i| ctx().respond(i as usize));
}

#[cfg(target_os = "linux")]
fn raise_existing_instance() -> bool {
    let Some(conn) = crate::dbus::session() else { return false };
    let name = "org.mpris.MediaPlayer2.mukyulauncher";
    let owned = conn
        .call_method(Some("org.freedesktop.DBus"), "/org/freedesktop/DBus", Some("org.freedesktop.DBus"), "NameHasOwner", &(name,))
        .ok()
        .and_then(|r| r.body().deserialize::<bool>().ok())
        .unwrap_or(false);
    if !owned {
        return false;
    }
    conn.call_method(Some(name), "/org/mpris/MediaPlayer2", Some("org.mpris.MediaPlayer2"), "Raise", &()).is_ok()
}

fn wait_for_previous_instance() {
    let Some(pid) = std::env::var("MUKYU_WAIT_PID").ok().and_then(|p| p.parse::<u32>().ok()) else { return };
    #[cfg(target_os = "linux")]
    {
        let proc_dir = std::path::PathBuf::from(format!("/proc/{pid}"));
        let start = std::time::Instant::now();
        while proc_dir.exists() && start.elapsed() < std::time::Duration::from_secs(10) {
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
    }
    #[cfg(not(target_os = "linux"))]
    let _ = pid;
}

pub fn run(software_renderer: bool, mut opengl_error: Option<String>) -> anyhow::Result<()> {
    wait_for_previous_instance();
    #[cfg(target_os = "linux")]
    if std::env::var_os("MUKYU_ALLOW_MULTIPLE").is_none() && raise_existing_instance() {
        return Ok(());
    }
    #[cfg(windows)]
    crate::update::hold_instance_mutex();

    let mut selector = slint::BackendSelector::new();
    if software_renderer {
        selector = selector.backend_name("winit".into()).renderer_name("software".into());
    }
    selector
        .with_winit_window_attributes_hook(|attrs| {
            #[cfg(target_os = "linux")]
            {
                use slint::winit_030::winit::platform::{wayland::WindowAttributesExtWayland, x11::WindowAttributesExtX11};
                let attrs = WindowAttributesExtWayland::with_name(attrs, crate::paths::APP_ID, "");
                return WindowAttributesExtX11::with_name(attrs, crate::paths::APP_ID, crate::paths::APP_ID);
            }
            #[allow(unreachable_code)]
            attrs
        })
        .select()?;
    let app = AppWindow::new()?;
    let backend = std::env::var("SLINT_BACKEND").unwrap_or_default().to_ascii_lowercase();
    let renderer = backend.strip_prefix("winit-").unwrap_or(&backend);
    let mut software_renderer = software_renderer || matches!(renderer, "software" | "sw" | "skia-software");
    if !software_renderer && app.window().set_rendering_notifier(|_, _| {}).is_err() {
        software_renderer = true;
        opengl_error = Some("The graphics driver doesn't support OpenGL 2.0".into());
    }
    app.global::<Theme>().set_software_rendering(software_renderer);
    #[cfg(not(windows))]
    if (cfg!(target_os = "linux") || !software_renderer) && !backend.starts_with("linuxkms") {
        app.set_client_corner_radius(WINDOW_CORNER_RADIUS);
    }
    let settings = ThemeSettings::load();
    let c = Rc::new(Ctx {
        app,
        theme: RefCell::new(settings),
        dark: RefCell::new(true),
        dialogs: RefCell::new(VecDeque::new()),
        active_dialog: RefCell::new(None),
        games: RefCell::new(games_ui::GamesState::default()),
        music: RefCell::new(music_ui::MusicState::new()),
        onecc: RefCell::new(onecc_ui::OneccState::default()),
        print: RefCell::new(print_ui::PrintState::default()),
        readers: RefCell::new(Vec::new()),
        timers: RefCell::new(Vec::new()),
    });
    CTX.with(|cell| *cell.borrow_mut() = Some(c.clone()));

    c.apply_theme(false);
    setup_settings(&c);
    setup_app_api(&c);
    games_ui::setup(&c);
    music_ui::setup(&c);
    print_ui::setup(&c);
    onecc_ui::setup(&c);

    after(60, || {
        let c = ctx();
        c.app.global::<crate::GamesApi>().set_appeared(true);
        c.app.global::<crate::PrintApi>().set_appeared(true);
        c.app.global::<AppApi>().set_ready(true);
    });
    #[cfg(target_os = "linux")]
    {
        let t = slint::Timer::default();
        t.start(slint::TimerMode::Repeated, std::time::Duration::from_secs(45), crate::platform::trim_memory);
        after(6000, crate::platform::trim_memory);
        c.timers.borrow_mut().push(t);
    }

    c.app.window().on_close_requested(|| {
        quit(&ctx());
        slint::CloseRequestResponse::HideWindow
    });

    #[cfg(windows)]
    crate::platform::vsync_off_while(c.app.window(), reader_ui::any_open);
    c.app.show()?;
    #[cfg(target_os = "linux")]
    {
        let _ = slint::winit_030::invoke_from_active_event_loop(|_| after(5000, || {
            use slint::winit_030::WinitWindowAccessor;
            let c = ctx();
            if c.app.window().is_visible() && !c.app.window().has_winit_window() {
                let _ = slint::quit_event_loop();
            }
        }));
    }
    music_ui::attach_media(&c);
    update_ui::setup(&c);
    if let Some(reason) = opengl_error {
        after(700, move || show_opengl_error(&ctx(), &reason));
    }
    debug_hooks();
    let _controller = controller::start();
    slint::run_event_loop_until_quit()?;
    music_ui::shutdown(&ctx());
    crate::update::run_pending_installer(false);
    Ok(())
}

static QUIT_ONCE: AtomicBool = AtomicBool::new(false);

pub fn quit(c: &Rc<Ctx>) {
    if QUIT_ONCE.swap(true, Ordering::SeqCst) {
        return;
    }
    games_ui::close_settings(c);
    music_ui::shutdown(c);
    for r in c.readers.borrow_mut().drain(..) {
        r.close_now();
    }
    let _ = c.app.hide();
    let _ = slint::quit_event_loop();
}

fn debug_hooks() {
    let Ok(spec) = std::env::var("MUKYU_DEBUG") else { return };
    after(400, move || {
        let c = ctx();
        for item in spec.split(',') {
            let (k, v) = item.split_once(':').unwrap_or((item, ""));
            match k {
                "tab" => {
                    let t: i32 = v.parse().unwrap_or(0);
                    c.app.global::<AppApi>().set_tab(t);
                    c.app.global::<AppApi>().invoke_tab_changed(t);
                }
                "settings" => c.app.global::<SettingsApi>().set_open(true),
                "update-click" => {
                    let ms: u64 = v.parse().unwrap_or(4000);
                    after(ms, || ctx().app.global::<crate::UpdateApi>().invoke_update());
                }
                "update-ignore" => {
                    let ms: u64 = v.parse().unwrap_or(4000);
                    after(ms, || ctx().app.global::<crate::UpdateApi>().invoke_ignore());
                }
                "changelog-close" => {
                    let ms: u64 = v.parse().unwrap_or(5000);
                    after(ms, || ctx().app.global::<crate::ChangelogApi>().invoke_close());
                }
                "dump-update" => {
                    for ms in v.split('/').filter_map(|t| t.parse::<u64>().ok()) {
                        after(ms, move || {
                            let c = ctx();
                            let u = c.app.global::<crate::UpdateApi>();
                            let l = c.app.global::<crate::ChangelogApi>();
                            println!(
                                "t={ms} update_open={} state={} latest={} changelog_open={} changelog_version={} notes_len={} loading={} auto={} show_changelog={} previous={}",
                                u.get_open(),
                                u.get_state(),
                                u.get_latest(),
                                l.get_open(),
                                l.get_version(),
                                l.get_notes().len(),
                                l.get_loading(),
                                c.app.global::<SettingsApi>().get_auto_update(),
                                c.app.global::<SettingsApi>().get_show_changelog(),
                                l.get_previous()
                            );
                        });
                    }
                }
                "snapshot" => {
                    let (ms, path) = v.split_once('@').unwrap_or(("4000", v));
                    let ms: u64 = ms.parse().unwrap_or(4000);
                    let path = path.to_string();
                    after(ms, move || {
                        if let Ok(buf) = ctx().app.window().take_snapshot() {
                            let _ = image::RgbaImage::from_raw(buf.width(), buf.height(), buf.as_bytes().to_vec()).map(|img| img.save(&path));
                        }
                    });
                }
                "settings-page" => {
                    c.app.global::<SettingsApi>().set_open(true);
                    c.app.global::<SettingsApi>().set_page(v.parse().unwrap_or(2));
                }
                "update-disable" => {
                    let ms: u64 = v.parse().unwrap_or(4000);
                    after(ms, || ctx().app.global::<crate::UpdateApi>().invoke_set_auto(false));
                }
                "check-updates" => {
                    let ms: u64 = v.parse().unwrap_or(1000);
                    after(ms, || ctx().app.global::<SettingsApi>().invoke_check_updates());
                }
                "changelog-hide" => {
                    let ms: u64 = v.parse().unwrap_or(3000);
                    after(ms, || ctx().app.global::<crate::ChangelogApi>().invoke_set_show(false));
                }
                "update-restart" => {
                    let ms: u64 = v.parse().unwrap_or(9000);
                    after(ms, || ctx().app.global::<crate::UpdateApi>().invoke_restart());
                }
                "about" => {
                    c.app.global::<SettingsApi>().set_open(true);
                    c.app.global::<SettingsApi>().set_page(1);
                }
                "picker" => c.app.global::<SettingsApi>().set_picker_open(true),
                "light" => c.app.global::<SettingsApi>().invoke_set_dark(false),
                "game-settings" => {
                    let g = c.app.global::<crate::GamesApi>();
                    g.invoke_open_settings(v.parse().unwrap_or(5));
                }
                "random" => c.app.global::<crate::GamesApi>().invoke_random_game(),
                "random-shot" => {
                    let g = c.app.global::<crate::GamesApi>();
                    g.invoke_open_settings(v.parse().unwrap_or(5));
                    c.app.global::<crate::GameSettingsApi>().invoke_random_shot();
                }
                "dialog" => c.message("A game is already running", "Close Touhou 6 first and then launch Touhou 7?"),
                "launch" => c.app.global::<crate::GamesApi>().invoke_card_clicked(v.parse().unwrap_or(11)),
                "stop" => after(4000, || ctx().app.global::<crate::GamesApi>().invoke_stop_game()),
                "read" => c.app.global::<crate::PrintApi>().invoke_read(v.parse().unwrap_or(1)),
                "volume" => c.music.borrow_mut().debug_volume(v.parse().unwrap_or(0.0)),
                "play" => c.app.global::<crate::MusicApi>().invoke_play_pause(),
                "game" => {
                    let m = c.app.global::<crate::MusicApi>();
                    m.set_game_index(v.parse().unwrap_or(0));
                    m.invoke_game_selected(m.get_game_index());
                }
                "track" => {
                    let i: i32 = v.parse().unwrap_or(0);
                    after(2500, move || ctx().app.global::<crate::MusicApi>().invoke_track_activated(i));
                }
                "mode" => {
                    let m = c.app.global::<crate::MusicApi>();
                    m.set_mode(v.parse().unwrap_or(1));
                    m.invoke_mode_changed(m.get_mode());
                }
                "hover" => {
                    let (x, y) = v.split_once('/').unwrap_or(("0", "0"));
                    let x: f32 = x.parse().unwrap_or(0.0);
                    let y: f32 = y.parse().unwrap_or(0.0);
                    after(3000, move || {
                        let c = ctx();
                        for position in [slint::LogicalPosition::new(x - 1.0, y - 1.0), slint::LogicalPosition::new(x, y)] {
                            c.app.window().dispatch_event(slint::platform::WindowEvent::PointerMoved { position });
                        }
                    });
                }
                "running" => {
                    let g = c.app.global::<crate::GamesApi>();
                    g.set_running_key(v.into());
                    g.set_running_title("Touhou".into());
                    g.set_running_visible(true);
                }
                "library" => {
                    let mode = match v {
                        "split" => crate::LibraryMode::Split,
                        "carousel" => crate::LibraryMode::Carousel,
                        _ => crate::LibraryMode::Grid,
                    };
                    after(3000, move || {
                        let c = ctx();
                        let g = c.app.global::<crate::GamesApi>();
                        g.set_initial_library_mode(mode);
                        g.invoke_library_mode_changed(mode);
                    });
                }
                _ => {}
            }
        }
    });
}

pub fn update_row<T: Clone + 'static>(m: &ModelRc<T>, index: usize, f: impl FnOnce(&mut T)) {
    if let Some(mut row) = m.row_data(index) {
        f(&mut row);
        m.set_row_data(index, row);
    }
}
