//! The window, drawn with plain Win32 GDI: no engine, no browser, no GPU code.

use std::cell::RefCell;
use std::f64::consts::TAU;
use std::path::PathBuf;
use std::ptr::{null, null_mut};
use std::time::Instant;

use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

use crate::game::{pretty, Game, BAKERS};

// Layout, in pixels at 100% display scaling.
const WIDTH: i32 = 760;
const HEIGHT: i32 = 460;
const COOKIE: (i32, i32, i32) = (170, 260, 120); // centre x, centre y, radius
const SHOP_X: i32 = 340;
const ROW_Y: i32 = 60;
const ROW_H: i32 = 64;
const BUY_W: i32 = 270;
const BOOST_X: i32 = SHOP_X + BUY_W + 8;
const BOOST_W: i32 = 130;

const AUTOSAVE_SECONDS: u32 = 30;

struct App {
    game: Game,
    last: Instant,
    since_save: u32,
    pressed: bool,
    scale: f64,
}

thread_local! {
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
}

fn with_app<T>(f: impl FnOnce(&mut App) -> T) -> Option<T> {
    APP.with(|a| a.try_borrow_mut().ok()?.as_mut().map(f))
}

fn save_path() -> Option<PathBuf> {
    Some(
        PathBuf::from(std::env::var_os("APPDATA")?)
            .join("Crumworks")
            .join("save.txt"),
    )
}

fn load() -> Game {
    let Some(path) = save_path() else {
        return Game::default();
    };
    let Ok(text) = std::fs::read_to_string(&path) else {
        return Game::default();
    };
    Game::load_text(&text).unwrap_or_else(|| {
        // Keep a damaged save around rather than overwriting it.
        let _ = std::fs::rename(&path, path.with_extension("bad"));
        Game::default()
    })
}

fn save(game: &Game) {
    let Some(path) = save_path() else { return };
    let Some(dir) = path.parent() else { return };
    let temp = path.with_extension("tmp");
    // Write then rename, so a crash mid-write can't destroy the old save.
    if std::fs::create_dir_all(dir).is_ok() && std::fs::write(&temp, game.save_text()).is_ok() {
        let _ = std::fs::rename(&temp, &path);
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

    p.text("BAKERY", SHOP_X, 24, BUY_W, 18, FADED, false);
    p.text("DOUBLE IT", BOOST_X, 24, BOOST_W, 18, FADED, true);

    for (i, kind) in BAKERS.iter().enumerate() {
        let y = ROW_Y + ROW_H * i as i32;
        let cost = game.baker_cost(i);
        let ready = game.crumbs >= cost;
        p.fill(
            SHOP_X,
            y,
            BUY_W,
            ROW_H - 8,
            if ready { PANEL_READY } else { PANEL },
        );
        p.text(
            &format!("{}  ×{}", kind.name, game.owned[i]),
            SHOP_X + 12,
            y + 6,
            BUY_W,
            18,
            TEXT,
            false,
        );
        p.text(
            &format!("{} crumbs", pretty(cost)),
            SHOP_X + 12,
            y + 31,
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
        y + 16,
        BUY_W,
        18,
        TEXT,
        false,
    );
    boost_button(&p, game, y, game.finger_cost());
}

unsafe fn boost_button(p: &Painter, game: &Game, y: i32, cost: Option<f64>) {
    let ready = cost.is_some_and(|c| game.crumbs >= c);
    p.fill(
        BOOST_X,
        y,
        BOOST_W,
        ROW_H - 8,
        if ready { PANEL_READY } else { PANEL },
    );
    p.text("×2", BOOST_X, y + 6, BOOST_W, 18, TEXT, true);
    let label = cost.map_or_else(|| "maxed".into(), pretty);
    p.text(
        &label,
        BOOST_X,
        y + 31,
        BOOST_W,
        15,
        if ready { TEXT } else { FADED },
        true,
    );
}

/// Handle a click at a position given in unscaled pixels.
fn click_at(app: &mut App, x: i32, y: i32) {
    let (cx, cy, r) = COOKIE;
    if (x - cx).pow(2) + (y - cy).pow(2) <= r * r {
        app.game.click();
        app.pressed = true;
        return;
    }
    if y < ROW_Y || (y - ROW_Y) % ROW_H >= ROW_H - 8 {
        return;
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
            with_app(|app| click_at(app, (x / app.scale) as i32, (y / app.scale) as i32));
            InvalidateRect(hwnd, null(), 0);
        }
        WM_LBUTTONUP => {
            if with_app(|app| std::mem::replace(&mut app.pressed, false)) == Some(true) {
                InvalidateRect(hwnd, null(), 0);
            }
        }
        WM_TIMER => {
            let changed = with_app(|app| {
                let now = Instant::now();
                app.game
                    .tick(now.duration_since(app.last).as_secs_f64().min(60.0));
                app.last = now;
                app.since_save += 1;
                if app.since_save >= AUTOSAVE_SECONDS {
                    app.since_save = 0;
                    save(&app.game);
                }
                app.game.per_second() > 0.0
            });
            // Nothing to redraw if nothing is baking or nobody can see it.
            if changed == Some(true) && IsIconic(hwnd) == 0 {
                InvalidateRect(hwnd, null(), 0);
            }
        }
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

        APP.with(|a| {
            *a.borrow_mut() = Some(App {
                game: load(),
                last: Instant::now(),
                since_save: 0,
                pressed: false,
                scale,
            })
        });

        let instance = GetModuleHandleW(null());
        let class = wide("Crumworks");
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
        ShowWindow(hwnd, SW_SHOW);
        SetTimer(hwnd, 1, 1000, None);

        let mut message: MSG = std::mem::zeroed();
        while GetMessageW(&mut message, null_mut(), 0, 0) > 0 {
            DispatchMessageW(&message);
        }
    }
}
