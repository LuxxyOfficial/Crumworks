//! The window, drawn with plain Win32 GDI: no engine, no browser, no GPU code.

use std::cell::RefCell;
use std::f64::consts::TAU;
use std::path::{Path, PathBuf};
use std::ptr::{null, null_mut};
use std::sync::mpsc::Sender;
use std::time::{SystemTime, UNIX_EPOCH};

use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Shell::{DragAcceptFiles, DragFinish, DragQueryFileW, HDROP};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

use crate::audio::{self, Command};
use crate::game::{duration, pretty, Game, BAKERS, PERKS};
use crate::synth::Effect;

// Layout, in pixels at 100% display scaling.
const WIDTH: i32 = 1020;
const HEIGHT: i32 = 560;
const COOKIE: (i32, i32, i32) = (170, 260, 120); // centre x, centre y, radius
const SHOP_X: i32 = 340;
const ROW_Y: i32 = 52;
const ROW_H: i32 = 54;
const BUY_W: i32 = 270;
const BOOST_X: i32 = SHOP_X + BUY_W + 8;
const BOOST_W: i32 = 120;
const SIDE_X: i32 = BOOST_X + BOOST_W + 24;
const SIDE_W: i32 = 240;
const BAKE: (i32, i32) = (52, 96); // top, height
const PERK_Y: i32 = 180;
const PERK_H: i32 = 62;
const EXPORT_Y: i32 = 488;
const TOGGLE_Y: i32 = 514;
const TOGGLE_H: i32 = 30;

const AUTOSAVE_SECONDS: u64 = 30;
/// A longer gap between ticks than this means the PC was asleep.
const AWAY_AFTER: u64 = 60;

struct App {
    game: Game,
    last: u64,
    saved: u64,
    notice: String,
    pressed: bool,
    scale: f64,
    audio: Sender<Command>,
    effects: bool,
    music: bool,
}

impl App {
    fn play(&self, effect: Effect) {
        if self.effects {
            let _ = self.audio.send(Command::Play(effect));
        }
    }
}

/// Things that open a dialog, so must run while the game isn't borrowed.
enum Ask {
    SecondBake,
    Export,
}

thread_local! {
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
}

fn with_app<T>(f: impl FnOnce(&mut App) -> T) -> Option<T> {
    APP.with(|a| a.try_borrow_mut().ok()?.as_mut().map(f))
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

fn save_path() -> Option<PathBuf> {
    Some(
        PathBuf::from(std::env::var_os("APPDATA")?)
            .join("Crumworks")
            .join("save.txt"),
    )
}

fn welcome(game: &mut Game, saved: Option<u64>) -> String {
    let gone = saved.map_or(0, |s| now().saturating_sub(s));
    let made = game.away(gone);
    if made < 1.0 {
        return String::new();
    }
    format!(
        "Away {}: your bakery made {} crumbs",
        duration(gone),
        pretty(made)
    )
}

fn load() -> (Game, String) {
    let fresh = (Game::default(), String::new());
    let Some(path) = save_path() else {
        return fresh;
    };
    let Ok(text) = std::fs::read_to_string(&path) else {
        return fresh;
    };
    match Game::load_text(&text) {
        Some((mut game, saved)) => {
            let notice = welcome(&mut game, saved);
            (game, notice)
        }
        None => {
            // Keep a damaged save around rather than overwriting it.
            let _ = std::fs::rename(&path, path.with_extension("bad"));
            (
                Game::default(),
                "Your save was damaged. It's kept as save.bad".into(),
            )
        }
    }
}

fn write_save(path: &Path, game: &Game) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    // Write then rename, so a crash mid-write can't destroy the old file.
    let temp = path.with_extension("tmp");
    std::fs::write(&temp, game.save_text(now()))?;
    std::fs::rename(&temp, path)
}

fn save(game: &Game) {
    if let Some(path) = save_path() {
        let _ = write_save(&path, game);
    }
}

/// Sound choices live outside the save, so importing a save leaves them alone.
fn load_sound() -> (bool, bool) {
    let text = save_path()
        .and_then(|p| std::fs::read_to_string(p.with_file_name("settings.txt")).ok())
        .unwrap_or_default();
    let on = |key: &str| !text.lines().any(|l| l.trim() == key);
    (on("effects=off"), on("music=off"))
}

fn save_sound(effects: bool, music: bool) {
    let Some(path) = save_path() else { return };
    let word = |on: bool| if on { "on" } else { "off" };
    let text = format!("effects={}\nmusic={}\n", word(effects), word(music));
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let _ = std::fs::write(path.with_file_name("settings.txt"), text);
}

/// Keep a copy before anything that throws progress away.
fn back_up(game: &Game) {
    if let Some(path) = save_path() {
        let _ = write_save(&path.with_extension("bak"), game);
    }
}

unsafe fn message_box(hwnd: HWND, text: &str, buttons: u32) -> i32 {
    MessageBoxW(
        hwnd,
        wide(text).as_ptr(),
        wide("Crumworks").as_ptr(),
        buttons,
    )
}

unsafe fn export(hwnd: HWND) {
    let Some(game) = with_app(|app| app.game.clone()) else {
        return;
    };
    let documents = std::env::var_os("USERPROFILE")
        .map(|home| PathBuf::from(home).join("Documents"))
        .filter(|dir| dir.is_dir());
    let beside_game = || {
        std::env::current_exe()
            .ok()?
            .parent()
            .map(Path::to_path_buf)
    };
    let Some(dir) = documents.or_else(beside_game) else {
        return;
    };
    let path = dir.join(format!("crumworks-save-{}.txt", now()));
    let text = match write_save(&path, &game) {
        Ok(()) => format!(
            "Exported to:\n{}\n\nDrag it onto this window to import it.",
            path.display()
        ),
        Err(error) => format!("Couldn't export:\n{error}"),
    };
    message_box(hwnd, &text, MB_OK);
}

unsafe fn import(hwnd: HWND, drop: HDROP) {
    let mut name = [0u16; 1024];
    let length = DragQueryFileW(drop, 0, name.as_mut_ptr(), name.len() as u32) as usize;
    DragFinish(drop);
    let path = PathBuf::from(String::from_utf16_lossy(&name[..length]));
    // A save is tiny, so don't pull some huge dropped file into memory.
    let small = std::fs::metadata(&path).is_ok_and(|m| m.len() < 64 * 1024);
    let loaded = small
        .then(|| std::fs::read_to_string(&path).ok())
        .flatten()
        .and_then(|text| Game::load_text(&text));
    let Some((mut game, saved)) = loaded else {
        message_box(
            hwnd,
            "That isn't a Crumworks save, or it's damaged.",
            MB_OK | MB_ICONWARNING,
        );
        return;
    };
    let question =
        "Replace your current game with this save?\nThe current one is kept as save.bak.";
    if message_box(hwnd, question, MB_YESNO | MB_ICONQUESTION) != IDYES {
        return;
    }
    with_app(|app| {
        back_up(&app.game);
        app.notice = welcome(&mut game, saved);
        app.game = game;
        app.last = now();
        save(&app.game);
    });
    InvalidateRect(hwnd, null(), 0);
}

unsafe fn second_bake(hwnd: HWND) {
    let Some(gain) = with_app(|app| app.game.starter_waiting()).filter(|g| *g > 0) else {
        return;
    };
    let question = format!(
        "Start a second bake?\n\nYou gain {gain} starter (+10% each, forever).\nCrumbs, bakers and upgrades reset. Perks stay."
    );
    if message_box(hwnd, &question, MB_YESNO | MB_ICONQUESTION) == IDYES {
        with_app(|app| {
            back_up(&app.game);
            app.game.second_bake();
            app.play(Effect::SecondBake);
            app.notice.clear();
            save(&app.game);
        });
        InvalidateRect(hwnd, null(), 0);
    }
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

const fn rgb(r: u8, g: u8, b: u8) -> u32 {
    r as u32 | (g as u32) << 8 | (b as u32) << 16
}

const BACKGROUND: u32 = rgb(38, 28, 33);
const PANEL: u32 = rgb(66, 48, 54);
const PANEL_READY: u32 = rgb(120, 78, 52);
const TEXT: u32 = rgb(255, 240, 214);
const FADED: u32 = rgb(170, 148, 140);

struct Painter {
    dc: HDC,
    scale: f64,
}

impl Painter {
    fn px(&self, v: i32) -> i32 {
        (f64::from(v) * self.scale).round() as i32
    }

    unsafe fn fill(&self, x: i32, y: i32, w: i32, h: i32, colour: u32) {
        let rect = RECT {
            left: self.px(x),
            top: self.px(y),
            right: self.px(x + w),
            bottom: self.px(y + h),
        };
        let brush = CreateSolidBrush(colour);
        FillRect(self.dc, &rect, brush);
        DeleteObject(brush);
    }

    unsafe fn text(&self, s: &str, x: i32, y: i32, w: i32, size: i32, colour: u32, centred: bool) {
        let face = wide("Segoe UI");
        let font = CreateFontW(
            -self.px(size),
            0,
            0,
            0,
            600,
            0,
            0,
            0,
            DEFAULT_CHARSET as u32,
            0,
            0,
            CLEARTYPE_QUALITY as u32,
            0,
            face.as_ptr(),
        );
        let old = SelectObject(self.dc, font);
        SetTextColor(self.dc, colour);
        let mut rect = RECT {
            left: self.px(x),
            top: self.px(y),
            right: self.px(x + w),
            bottom: self.px(y + size * 2),
        };
        let align = if centred { DT_CENTER } else { DT_LEFT };
        let s = wide(s);
        DrawTextW(
            self.dc,
            s.as_ptr(),
            -1,
            &mut rect,
            align | DT_SINGLELINE | DT_NOPREFIX,
        );
        SelectObject(self.dc, old);
        DeleteObject(font);
    }

    unsafe fn shape(&self, colour: u32, draw: impl FnOnce(HDC)) {
        let brush = CreateSolidBrush(colour);
        let old_brush = SelectObject(self.dc, brush);
        let old_pen = SelectObject(self.dc, GetStockObject(NULL_PEN));
        draw(self.dc);
        SelectObject(self.dc, old_brush);
        SelectObject(self.dc, old_pen);
        DeleteObject(brush);
    }

    unsafe fn disc(&self, x: i32, y: i32, r: i32, colour: u32) {
        self.shape(colour, |dc| {
            Ellipse(
                dc,
                self.px(x - r),
                self.px(y - r),
                self.px(x + r),
                self.px(y + r),
            );
        });
    }

    /// Our cookie: a cog-shaped shortbread with a jam centre.
    unsafe fn cog_cookie(&self, x: i32, y: i32, r: i32) {
        const TEETH: usize = 12;
        let outline = |radius: f64, drop: i32| -> Vec<POINT> {
            (0..TEETH * 4)
                .map(|i| {
                    let angle = TAU * (i as f64 - 0.5) / (TEETH * 4) as f64;
                    let reach = if i % 4 < 2 { radius } else { radius * 0.86 };
                    POINT {
                        x: self.px(x + (angle.cos() * reach) as i32),
                        y: self.px(y + drop + (angle.sin() * reach) as i32),
                    }
                })
                .collect()
        };
        for (colour, drop) in [(rgb(150, 92, 42), 8), (rgb(226, 170, 92), 0)] {
            let points = outline(f64::from(r), drop);
            self.shape(colour, |dc| {
                Polygon(dc, points.as_ptr(), points.len() as i32);
            });
        }
        self.disc(x, y, r * 62 / 100, rgb(240, 193, 116));
        for i in 0..6 {
            let angle = TAU * f64::from(i) / 6.0;
            let reach = f64::from(r) * 0.48;
            let (dx, dy) = ((angle.cos() * reach) as i32, (angle.sin() * reach) as i32);
            self.disc(x + dx, y + dy, r / 20, rgb(150, 92, 42));
        }
        self.disc(x, y, r * 30 / 100, rgb(164, 40, 66));
        self.disc(x - r / 10, y - r / 10, r / 14, rgb(224, 112, 132));
    }
}

unsafe fn draw(dc: HDC, app: &App) {
    let p = Painter {
        dc,
        scale: app.scale,
    };
    let game = &app.game;
    SetBkMode(dc, TRANSPARENT as i32);
    p.fill(0, 0, WIDTH, HEIGHT, BACKGROUND);

    p.text(&pretty(game.crumbs), 0, 24, 340, 40, TEXT, true);
    let rate = game.per_second();
    let rate = if rate < 100.0 {
        format!("{rate:.1}")
    } else {
        pretty(rate)
    };
    p.text(
        &format!("crumbs  ·  {rate} per second"),
        0,
        82,
        340,
        17,
        FADED,
        true,
    );

    let (cx, cy, r) = COOKIE;
    p.cog_cookie(cx, cy, if app.pressed { r - 6 } else { r });
    p.text(
        &format!("+{} per click", pretty(game.per_click())),
        0,
        410,
        340,
        17,
        FADED,
        true,
    );

    p.text(&app.notice, 0, 536, WIDTH, 17, TEXT, true);
    p.text("BAKERY", SHOP_X, 18, BUY_W, 18, FADED, false);
    p.text("DOUBLE IT", BOOST_X, 18, BOOST_W, 18, FADED, true);
    side_panel(&p, game);
    let half = SIDE_W / 2 - 4;
    for (x, name, on) in [
        (SIDE_X, "Sounds", app.effects),
        (SIDE_X + half + 8, "Music", app.music),
    ] {
        p.fill(x, TOGGLE_Y, half, TOGGLE_H, PANEL);
        let label = format!("{name}: {}", if on { "on" } else { "off" });
        p.text(
            &label,
            x,
            TOGGLE_Y + 5,
            half,
            15,
            if on { TEXT } else { FADED },
            true,
        );
    }

    for (i, kind) in BAKERS.iter().enumerate() {
        let y = ROW_Y + ROW_H * i as i32;
        let cost = game.baker_cost(i);
        let ready = game.crumbs >= cost;
        p.fill(
            SHOP_X,
            y,
            BUY_W,
            ROW_H - 6,
            if ready { PANEL_READY } else { PANEL },
        );
        p.text(
            &format!("{}  ×{}", kind.name, game.owned[i]),
            SHOP_X + 12,
            y + 3,
            BUY_W,
            18,
            TEXT,
            false,
        );
        p.text(
            &format!("{} crumbs", pretty(cost)),
            SHOP_X + 12,
            y + 25,
            BUY_W,
            15,
            if ready { TEXT } else { FADED },
            false,
        );
        boost_button(&p, game, y, game.boost_cost(i));
    }

    let y = ROW_Y + ROW_H * BAKERS.len() as i32;
    p.text(
        &format!("Floury Fingers  ·  level {}", game.finger),
        SHOP_X + 12,
        y + 12,
        BUY_W,
        18,
        TEXT,
        false,
    );
    boost_button(&p, game, y, game.finger_cost());
}

unsafe fn side_panel(p: &Painter, game: &Game) {
    p.text("SECOND BAKE", SIDE_X, 18, SIDE_W, 18, FADED, false);
    let waiting = game.starter_waiting();
    let (top, height) = BAKE;
    p.fill(
        SIDE_X,
        top,
        SIDE_W,
        height,
        if waiting > 0 { PANEL_READY } else { PANEL },
    );
    let title = if waiting > 0 {
        format!("Bake again: +{waiting} starter")
    } else {
        "Not ready yet".into()
    };
    p.text(&title, SIDE_X + 12, top + 8, SIDE_W, 18, TEXT, false);
    let next = (game.next_starter_at() - game.lifetime).max(0.0).ceil();
    p.text(
        &format!("Next starter in {}", pretty(next)),
        SIDE_X + 12,
        top + 38,
        SIDE_W,
        14,
        FADED,
        false,
    );
    let have = format!(
        "Starter {}  ·  {} to spend",
        game.starter,
        game.starter_free()
    );
    p.text(&have, SIDE_X + 12, top + 62, SIDE_W, 14, FADED, false);

    for (i, perk) in PERKS.iter().enumerate() {
        let y = PERK_Y + PERK_H * i as i32;
        let ready = !game.perks[i] && game.starter_free() >= perk.cost;
        p.fill(
            SIDE_X,
            y,
            SIDE_W,
            PERK_H - 6,
            if ready { PANEL_READY } else { PANEL },
        );
        let price = if game.perks[i] {
            "owned".into()
        } else {
            format!("{} starter", perk.cost)
        };
        p.text(
            &format!("{}  ·  {price}", perk.name),
            SIDE_X + 12,
            y + 5,
            SIDE_W,
            16,
            TEXT,
            false,
        );
        p.text(perk.about, SIDE_X + 12, y + 30, SIDE_W, 14, FADED, false);
    }

    p.fill(SIDE_X, EXPORT_Y - 36, SIDE_W, 30, PANEL);
    p.text("Export save", SIDE_X, EXPORT_Y - 31, SIDE_W, 15, TEXT, true);
    p.text(
        "Drop a save file here to import",
        SIDE_X,
        EXPORT_Y + 2,
        SIDE_W,
        13,
        FADED,
        true,
    );
}

unsafe fn boost_button(p: &Painter, game: &Game, y: i32, cost: Option<f64>) {
    let ready = cost.is_some_and(|c| game.crumbs >= c);
    p.fill(
        BOOST_X,
        y,
        BOOST_W,
        ROW_H - 6,
        if ready { PANEL_READY } else { PANEL },
    );
    p.text("×2", BOOST_X, y + 3, BOOST_W, 18, TEXT, true);
    let label = cost.map_or_else(|| "maxed".into(), pretty);
    p.text(
        &label,
        BOOST_X,
        y + 25,
        BOOST_W,
        15,
        if ready { TEXT } else { FADED },
        true,
    );
}

/// Handle a click at a position given in unscaled pixels.
fn click_at(app: &mut App, x: i32, y: i32) -> Option<Ask> {
    let (cx, cy, r) = COOKIE;
    if (x - cx).pow(2) + (y - cy).pow(2) <= r * r {
        app.game.click();
        app.pressed = true;
        app.notice.clear();
        return None;
    }
    if (SIDE_X..SIDE_X + SIDE_W).contains(&x) {
        if (TOGGLE_Y..TOGGLE_Y + TOGGLE_H).contains(&y) {
            if x < SIDE_X + SIDE_W / 2 {
                app.effects = !app.effects;
            } else {
                app.music = !app.music;
                let _ = app.audio.send(Command::Music(app.music));
            }
            save_sound(app.effects, app.music);
        }
        if (BAKE.0..BAKE.0 + BAKE.1).contains(&y) {
            return Some(Ask::SecondBake);
        }
        if (EXPORT_Y - 36..EXPORT_Y - 6).contains(&y) {
            return Some(Ask::Export);
        }
        if y >= PERK_Y && (y - PERK_Y) % PERK_H < PERK_H - 6 {
            let perk = ((y - PERK_Y) / PERK_H) as usize;
            if perk < PERKS.len() {
                app.game.buy_perk(perk);
            }
        }
        return None;
    }
    if y < ROW_Y || (y - ROW_Y) % ROW_H >= ROW_H - 6 {
        return None;
    }
    let row = ((y - ROW_Y) / ROW_H) as usize;
    if (SHOP_X..SHOP_X + BUY_W).contains(&x) && row < BAKERS.len() {
        app.game.buy_baker(row);
    } else if (BOOST_X..BOOST_X + BOOST_W).contains(&x) {
        if row < BAKERS.len() {
            app.game.buy_boost(row);
        } else if row == BAKERS.len() {
            app.game.buy_finger();
        }
    }
    None
}

/// Draw off screen, then copy across, so nothing flickers. The buffer is
/// freed straight away to keep memory low.
unsafe fn paint(hwnd: HWND) {
    let mut ps: PAINTSTRUCT = std::mem::zeroed();
    let screen = BeginPaint(hwnd, &mut ps);
    let mut area: RECT = std::mem::zeroed();
    GetClientRect(hwnd, &mut area);
    let dc = CreateCompatibleDC(screen);
    let bitmap = CreateCompatibleBitmap(screen, area.right, area.bottom);
    let old = SelectObject(dc, bitmap);
    with_app(|app| draw(dc, app));
    BitBlt(screen, 0, 0, area.right, area.bottom, dc, 0, 0, SRCCOPY);
    SelectObject(dc, old);
    DeleteObject(bitmap);
    DeleteDC(dc);
    EndPaint(hwnd, &ps);
}

unsafe extern "system" fn on_message(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match message {
        WM_PAINT => paint(hwnd),
        WM_ERASEBKGND => return 1,
        WM_LBUTTONDOWN => {
            let x = f64::from((lparam & 0xffff) as i16);
            let y = f64::from(((lparam >> 16) & 0xffff) as i16);
            let ask = with_app(|app| {
                let before = app.game.clone();
                let (x, y) = ((x / app.scale) as i32, (y / app.scale) as i32);
                let ask = click_at(app, x, y);
                // Work out which sound, if any, that click deserves.
                if app.pressed {
                    app.play(Effect::Click);
                } else if app.game.owned != before.owned {
                    app.play(Effect::Buy);
                } else if app.game != before {
                    app.play(Effect::Upgrade);
                }
                ask
            });
            InvalidateRect(hwnd, null(), 0);
            match ask.flatten() {
                Some(Ask::SecondBake) => second_bake(hwnd),
                Some(Ask::Export) => export(hwnd),
                None => {}
            }
        }
        WM_LBUTTONUP => {
            if with_app(|app| std::mem::replace(&mut app.pressed, false)) == Some(true) {
                InvalidateRect(hwnd, null(), 0);
            }
        }
        WM_TIMER => {
            let changed = with_app(|app| {
                let time = now();
                let gap = time.saturating_sub(app.last);
                app.last = time;
                if gap > AWAY_AFTER {
                    app.notice = welcome(&mut app.game, Some(time - gap));
                } else {
                    app.game.tick(gap as f64);
                }
                if time.abs_diff(app.saved) >= AUTOSAVE_SECONDS {
                    app.saved = time;
                    save(&app.game);
                }
                app.game.per_second() > 0.0
            });
            // Nothing to redraw if nothing is baking or nobody can see it.
            if changed == Some(true) && IsIconic(hwnd) == 0 {
                InvalidateRect(hwnd, null(), 0);
            }
        }
        WM_DROPFILES => import(hwnd, wparam as HDROP),
        WM_CLOSE | WM_ENDSESSION => {
            with_app(|app| save(&app.game));
            if message == WM_CLOSE {
                DestroyWindow(hwnd);
            }
        }
        WM_DESTROY => PostQuitMessage(0),
        _ => return DefWindowProcW(hwnd, message, wparam, lparam),
    }
    0
}

pub fn run() {
    // SAFETY: plain Win32 calls on the one UI thread; every string passed is
    // NUL-terminated and outlives the call.
    unsafe {
        SetProcessDPIAware();
        let screen = GetDC(null_mut());
        let scale = f64::from(GetDeviceCaps(screen, LOGPIXELSX as i32).max(96)) / 96.0;
        ReleaseDC(null_mut(), screen);

        let instance = GetModuleHandleW(null());
        let class = wide("Crumworks");
        // Two copies would overwrite each other's save, so show the first one.
        let other = FindWindowW(class.as_ptr(), null());
        if !other.is_null() {
            ShowWindow(other, SW_RESTORE);
            SetForegroundWindow(other);
            return;
        }

        let (game, notice) = load();
        let (effects, music) = load_sound();
        let audio = audio::start();
        if music {
            let _ = audio.send(Command::Music(true));
        }
        APP.with(|a| {
            *a.borrow_mut() = Some(App {
                game,
                last: now(),
                saved: now(),
                notice,
                pressed: false,
                scale,
                audio,
                effects,
                music,
            })
        });
        let mut wc: WNDCLASSW = std::mem::zeroed();
        wc.lpfnWndProc = Some(on_message);
        wc.hInstance = instance;
        wc.hCursor = LoadCursorW(null_mut(), IDC_ARROW);
        wc.hIcon = LoadIconW(null_mut(), IDI_APPLICATION);
        wc.lpszClassName = class.as_ptr();
        RegisterClassW(&wc);

        let style = WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX;
        let mut size = RECT {
            left: 0,
            top: 0,
            right: (f64::from(WIDTH) * scale) as i32,
            bottom: (f64::from(HEIGHT) * scale) as i32,
        };
        AdjustWindowRect(&mut size, style, 0);
        let hwnd = CreateWindowExW(
            0,
            class.as_ptr(),
            class.as_ptr(),
            style,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            size.right - size.left,
            size.bottom - size.top,
            null_mut(),
            null_mut(),
            instance,
            null(),
        );
        if hwnd.is_null() {
            return;
        }
        DragAcceptFiles(hwnd, 1);
        ShowWindow(hwnd, SW_SHOW);
        SetTimer(hwnd, 1, 1000, None);

        let mut message: MSG = std::mem::zeroed();
        while GetMessageW(&mut message, null_mut(), 0, 0) > 0 {
            DispatchMessageW(&message);
        }
    }
}
