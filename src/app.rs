// Main window: layout, status card, tray icon, and the actions the controls trigger.
use crate::color::{lerp, parts, rgb, theme, Rgb};
use crate::controls::{self, Id};
use crate::ds4::{Battery, Conn};
use crate::gfx::{self, bold, px, ui, wide, Canvas, Fill, Pt, Rect};
use crate::settings;
use crate::{acc, picker, state, system};
use std::cell::{Cell, OnceCell, RefCell};
use std::ptr::{null, null_mut};
use std::sync::atomic::Ordering::Relaxed;
use windows_sys::core::{w, PCWSTR};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Dwm::DwmSetWindowAttribute;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::Storage::FileSystem::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::SystemInformation::GetLocalTime;
use windows_sys::Win32::System::Threading::*;
use windows_sys::Win32::UI::HiDpi::AdjustWindowRectExForDpi;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{SetFocus, VK_TAB};
use windows_sys::Win32::UI::Shell::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

const CLASS: PCWSTR = w!("LumenLock.Main");
const CLIENT: (i32, i32) = (380, 704);
const STYLE: u32 = WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX | WS_CLIPCHILDREN;
const EX_STYLE: u32 = WS_EX_CONTROLPARENT | WS_EX_APPWINDOW;
const HERO: (i32, i32, i32, i32) = (20, 80, 340, 156);

const WM_TICK: u32 = WM_APP + 1; // from the controller loop
const WM_TRAY: u32 = WM_APP + 2;
const WM_SHOW_ME: u32 = WM_APP + 3; // a second copy was started
const WM_FILE_CHANGED: u32 = WM_APP + 4;
const RELOAD: usize = 1;

const MENU_OPEN: usize = 1;
const MENU_POWER: usize = 2;
const MENU_LOCK: usize = 3;
const MENU_RAINBOW: usize = 4;
const MENU_SETTINGS: usize = 5;
const MENU_EXIT: usize = 6;

// Everything the window thread knows. Cells, because window messages can arrive while handling another.
pub struct App {
	pub hwnd: Cell<HWND>,
	ctls: [Cell<HWND>; 6],
	pub knob: [Cell<f32>; 6], // toggle position, 0 = off, 1 = on
	pub hover: Cell<HWND>,
	pub last_focus: Cell<HWND>,
	pub focus_cues: Cell<bool>, // only after Tab was used
	pub startup: Cell<bool>,
	pub picker: picker::Picker,
	conn: Cell<Conn>,
	battery: Cell<Option<Battery>>,
	shown: Cell<Rgb>, // current rainbow hue
	applied: Cell<u32>,
	detail: RefCell<String>,
	tip: RefCell<String>,
	file_text: RefCell<String>, // settings file as we last wrote or read it
	hint_shown: Cell<bool>,
	taskbar_created: Cell<u32>,
}

impl App {
	pub fn ctl(&self, id: Id) -> HWND {
		self.ctls[id as usize].get()
	}
}

thread_local!(static APP: OnceCell<&'static App> = const { OnceCell::new() });

pub fn app() -> &'static App {
	APP.with(|a| {
		*a.get_or_init(|| {
			Box::leak(Box::new(App {
				hwnd: Cell::new(null_mut()),
				ctls: std::array::from_fn(|_| Cell::new(null_mut())),
				knob: Default::default(),
				hover: Cell::new(null_mut()),
				last_focus: Cell::new(null_mut()),
				focus_cues: Cell::new(false),
				startup: Cell::new(system::is_startup()),
				picker: Default::default(),
				conn: Cell::new(Conn::None),
				battery: Cell::new(None),
				shown: Cell::new(0),
				applied: Cell::new(0),
				detail: Default::default(),
				tip: Default::default(),
				file_text: Default::default(),
				hint_shown: Cell::new(false),
				taskbar_created: Cell::new(0),
			}))
		})
	})
}

pub fn instance() -> HINSTANCE {
	unsafe { GetModuleHandleW(null()) }
}

pub fn run(visible: bool) {
	load();
	state::init_wake();
	unsafe {
		register(CLASS, main_proc, IDC_ARROW);
		register(controls::CLASS, controls::proc, IDC_HAND);
		register(picker::CLASS, picker::proc, IDC_ARROW);
		app().taskbar_created.set(RegisterWindowMessageW(w!("TaskbarCreated")));

		let inst = instance();
		let title = w!("Lumen Lock");
		let hwnd =
			CreateWindowExW(EX_STYLE, CLASS, title, STYLE, CW_USEDEFAULT, 0, 100, 100, null_mut(), null_mut(), inst, null());
		app().hwnd.set(hwnd);
		let dark = 1i32;
		let caption = gfx::colorref(theme::BG);
		DwmSetWindowAttribute(hwnd, 20, (&raw const dark).cast(), 4); // dark title bar
		DwmSetWindowAttribute(hwnd, 35, (&raw const caption).cast(), 4); // caption colour (Win 11)

		for (i, c) in controls::ALL.iter().enumerate() {
			let style = WS_CHILD | WS_VISIBLE | WS_TABSTOP;
			let name = wide(c.name);
			let h = CreateWindowExW(0, controls::CLASS, name.as_ptr(), style, 0, 0, 1, 1, hwnd, i as _, inst, null());
			app().ctls[i].set(h);
			acc::role(h, c.role);
			controls::settle(c.id);
		}
		center(hwnd);
		layout(hwnd);
		refresh_all();
		tray(NIM_ADD, None);

		let target = hwnd as isize;
		std::thread::spawn(move || {
			state::led_loop(|st, shown| {
				let batt = st.battery.map_or(0, |b| 1 << 8 | (b.charging as usize) << 9 | (b.level as usize) << 16);
				let flags = st.conn as usize | (st.wrote as usize) << 4 | batt;
				PostMessageW(target as HWND, WM_TICK, flags, shown as LPARAM);
			})
		});
		std::thread::spawn(move || {
			let ev = CreateEventW(null(), 0, 0, w!("LumenLock.Show"));
			while WaitForSingleObject(ev, INFINITE) == WAIT_OBJECT_0 {
				PostMessageW(target as HWND, WM_SHOW_ME, 0, 0);
			}
		});
		std::thread::spawn(move || watch_settings(target));

		if visible {
			show();
		}

		let mut m: MSG = std::mem::zeroed();
		while GetMessageW(&mut m, null_mut(), 0, 0) > 0 {
			if picker::wants_close(&m) {
				picker::close();
				continue;
			}
			if m.message == WM_KEYDOWN && m.wParam as u16 == VK_TAB {
				app().focus_cues.set(true);
			}
			let pick = app().picker.hwnd.get();
			if !pick.is_null() && IsDialogMessageW(pick, &m) != 0 || IsDialogMessageW(hwnd, &m) != 0 {
				continue;
			}
			TranslateMessage(&m);
			DispatchMessageW(&m);
		}
	}
}

unsafe fn register(name: PCWSTR, proc: unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT, cursor: PCWSTR) {
	let wc = WNDCLASSW {
		lpfnWndProc: Some(proc),
		hInstance: instance(),
		lpszClassName: name,
		hCursor: LoadCursorW(null_mut(), cursor),
		..std::mem::zeroed()
	};
	RegisterClassW(&wc);
}

unsafe fn icon(scale: f32, base: i32) -> HICON {
	let n = px(base, scale);
	LoadImageW(instance(), 1 as PCWSTR, IMAGE_ICON, n, n, LR_SHARED) as HICON
}

unsafe fn outer_size(s: f32) -> (i32, i32) {
	let mut r = RECT { left: 0, top: 0, right: px(CLIENT.0, s), bottom: px(CLIENT.1, s) };
	AdjustWindowRectExForDpi(&mut r, STYLE, 0, EX_STYLE, (s * 96.0) as u32);
	(r.right - r.left, r.bottom - r.top)
}

unsafe fn center(hwnd: HWND) {
	let mut pt = POINT::default();
	GetCursorPos(&mut pt);
	let mut mi = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
	GetMonitorInfoW(MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST), &mut mi);
	let r = mi.rcWork;
	// Move to that monitor first: its scale decides the window size.
	SetWindowPos(hwnd, null_mut(), r.left, r.top, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
	let (w, h) = outer_size(gfx::dpi_scale(hwnd));
	let x = r.left + (r.right - r.left - w) / 2;
	let y = r.top + ((r.bottom - r.top - h) / 2).max(0);
	SetWindowPos(hwnd, null_mut(), x, y, w, h, SWP_NOZORDER | SWP_NOACTIVATE);
}

unsafe fn layout(hwnd: HWND) {
	let s = gfx::dpi_scale(hwnd);
	for c in &controls::ALL {
		let (x, y, w, h) = c.at;
		SetWindowPos(app().ctl(c.id), null_mut(), px(x, s), px(y, s), px(w, s), px(h, s), SWP_NOZORDER | SWP_NOACTIVATE);
	}
	SendMessageW(hwnd, WM_SETICON, ICON_SMALL as usize, icon(s, 16) as LPARAM);
	SendMessageW(hwnd, WM_SETICON, ICON_BIG as usize, icon(s, 32) as LPARAM);
	InvalidateRect(hwnd, null(), 0);
}

unsafe extern "system" fn main_proc(hwnd: HWND, msg: u32, wp: WPARAM, l: LPARAM) -> LRESULT {
	let a = app();
	match msg {
		WM_PAINT => gfx::paint(hwnd, theme::BG, draw),
		WM_ERASEBKGND => return 1,
		WM_TICK => on_tick(wp, l as Rgb),
		WM_SHOW_ME => show(),
		WM_TRAY => match l as u32 {
			WM_LBUTTONUP => show(),
			WM_RBUTTONUP => tray_menu(hwnd),
			_ => {}
		},
		// Editors write in several steps; wait until the file settles.
		WM_FILE_CHANGED => _ = SetTimer(hwnd, RELOAD, 150, None),
		WM_TIMER if wp == RELOAD => {
			KillTimer(hwnd, RELOAD);
			if load() {
				refresh_all();
				state::wake();
			}
		}
		WM_SETFOCUS => {
			let last = a.last_focus.get();
			SetFocus(if last.is_null() { a.ctl(Id::Power) } else { last });
		}
		WM_DPICHANGED => {
			let r = &*(l as *const RECT);
			let (w, h) = outer_size((wp & 0xFFFF) as f32 / 96.0);
			SetWindowPos(hwnd, null_mut(), r.left, r.top, w, h, SWP_NOZORDER | SWP_NOACTIVATE);
			layout(hwnd);
			refresh_all();
		}
		WM_CLOSE => {
			ShowWindow(hwnd, SW_HIDE);
			if !a.hint_shown.replace(true) {
				tray(NIM_MODIFY, Some(("Lumen Lock is still running", "Right-click the tray icon to exit.")));
			}
		}
		WM_DESTROY => {
			tray(NIM_DELETE, None);
			PostQuitMessage(0);
		}
		// Explorer restarted: the tray is empty again.
		m if m == a.taskbar_created.get() && m != 0 => tray(NIM_ADD, None),
		_ => return DefWindowProcW(hwnd, msg, wp, l),
	}
	0
}

pub fn show() {
	let hwnd = app().hwnd.get();
	unsafe {
		ShowWindow(hwnd, if IsIconic(hwnd) != 0 { SW_RESTORE } else { SW_SHOW });
		SetForegroundWindow(hwnd);
	}
}

// ---- actions ----

pub fn power_text() -> &'static str {
	if state::color() == 0 {
		"Turn light on"
	} else {
		"Turn light off"
	}
}

// Everything on screen follows the state; call after any change.
fn refresh_all() {
	unsafe {
		SetWindowTextW(app().ctl(Id::Power), wide(power_text()).as_ptr());
	}
	for c in &controls::ALL {
		controls::refresh(c.id);
	}
	update_status();
}

fn changed(save_now: bool) {
	refresh_all();
	if save_now {
		save();
	}
	state::wake();
}

pub fn set_guard(on: bool) {
	state::GUARD.store(on, Relaxed);
	if !on {
		state::restore_light();
	}
	changed(true);
}

pub fn toggle_off() {
	apply_color(if state::color() == 0 { state::LAST_COLOR.load(Relaxed) } else { 0 }, true);
}

// Choosing a colour also locks the light, otherwise nothing would happen.
pub fn apply_color(c: Rgb, save_now: bool) {
	state::COLOR.store(c, Relaxed);
	if c != 0 {
		state::LAST_COLOR.store(c, Relaxed);
	}
	let was_locked = state::GUARD.swap(true, Relaxed);
	changed(save_now || !was_locked);
}

// Rainbow only runs while the light is on; switching it on lights the bar if it was off.
pub fn set_rainbow(on: bool) {
	state::RAINBOW.store(on, Relaxed);
	if on && state::color() == 0 {
		state::COLOR.store(state::LAST_COLOR.load(Relaxed), Relaxed);
	}
	state::GUARD.store(true, Relaxed);
	changed(true);
}

pub fn set_brightness(pct: i32) {
	let pct = pct.clamp(0, 100) as u32;
	if state::BRIGHTNESS.swap(pct, Relaxed) != pct {
		controls::refresh(Id::Brightness);
		update_status();
		save();
		state::wake();
	}
}

// ---- settings file ----

pub fn save() {
	let text = state::snapshot().to_text();
	if *app().file_text.borrow() != text && std::fs::write(settings::path(), &text).is_ok() {
		*app().file_text.borrow_mut() = text;
	}
}

// False when the file holds what we already know (usually our own write).
fn load() -> bool {
	let Ok(text) = std::fs::read_to_string(settings::path()) else { return false };
	if *app().file_text.borrow() == text {
		return false;
	}
	let mut s = state::snapshot();
	s.merge(&text);
	state::apply(&s);
	*app().file_text.borrow_mut() = text;
	true
}

fn watch_settings(target: isize) {
	let path = settings::path();
	let Some(dir) = path.parent() else { return };
	unsafe {
		let filter = FILE_NOTIFY_CHANGE_LAST_WRITE | FILE_NOTIFY_CHANGE_SIZE | FILE_NOTIFY_CHANGE_FILE_NAME;
		let h = FindFirstChangeNotificationW(wide(&dir.to_string_lossy()).as_ptr(), 0, filter);
		if h == INVALID_HANDLE_VALUE {
			return;
		}
		while WaitForSingleObject(h, INFINITE) == WAIT_OBJECT_0 {
			PostMessageW(target as HWND, WM_FILE_CHANGED, 0, 0);
			if FindNextChangeNotification(h) == 0 {
				break;
			}
		}
	}
}

// ---- status ----

unsafe fn on_tick(flags: usize, shown: Rgb) {
	let a = app();
	a.conn.set(match flags & 15 {
		1 => Conn::Usb,
		2 => Conn::Bluetooth,
		_ => Conn::None,
	});
	let known = flags >> 8 & 1 != 0;
	a.battery.set(known.then_some(Battery { level: (flags >> 16) as u8, charging: flags >> 9 & 1 != 0 }));
	a.shown.set(shown);
	let wrote = flags >> 4 & 1 != 0;
	if wrote && !state::cycling() {
		a.applied.set(a.applied.get() + 1);
		let mut t = std::mem::zeroed();
		GetLocalTime(&mut t);
		let time = format!("{:02}:{:02}:{:02}", t.wHour, t.wMinute, t.wSecond);
		*a.detail.borrow_mut() = format!("Applied {} times · last {time}", thousands(a.applied.get()));
	}
	update_status();
}

fn thousands(n: u32) -> String {
	let digits = n.to_string();
	let mut out = String::new();
	for (i, d) in digits.chars().enumerate() {
		if i > 0 && (digits.len() - i) % 3 == 0 {
			out.push(',');
		}
		out.push(d);
	}
	out
}

fn detail() -> String {
	let pct = state::brightness();
	if !state::guard() {
		return String::new();
	}
	if state::cycling() {
		return format!("Cycling colours · {pct}% brightness");
	}
	let mut t = app().detail.borrow().clone();
	if !t.is_empty() && pct < 100 && state::color() != 0 {
		t += &format!(" · {pct}%");
	}
	t
}

fn update_status() {
	let a = app();
	let mut tip = "Lumen Lock · ".to_string();
	tip += &match (a.conn.get(), state::guard(), state::color()) {
		(Conn::None, ..) => "no controller".to_string(),
		(_, false, _) => "paused".into(),
		(_, _, 0) => "light off".into(),
		_ if state::rainbow() => "rainbow".into(),
		(_, _, c) => format!("#{c:06X}"),
	};
	if let Some(b) = a.battery.get() {
		tip += &format!(" · battery {}%{}", b.level, if b.charging { " (charging)" } else { "" });
	}
	unsafe {
		if *a.tip.borrow() != tip {
			*a.tip.borrow_mut() = tip;
			tray(NIM_MODIFY, None);
		}
		let hwnd = a.hwnd.get();
		let s = gfx::dpi_scale(hwnd);
		let (x, y, w, h) = HERO;
		let r = RECT { left: px(x, s), top: px(y, s), right: px(x + w, s), bottom: px(y + h, s) };
		InvalidateRect(hwnd, &r, 0);
	}
}

// ---- tray ----

fn copy_text(to: &mut [u16], text: &str) {
	let max = to.len() - 1;
	for (d, c) in to[..max].iter_mut().zip(text.encode_utf16()) {
		*d = c;
	}
}

unsafe fn tray(action: u32, balloon: Option<(&str, &str)>) {
	let hwnd = app().hwnd.get();
	let mut n: NOTIFYICONDATAW = std::mem::zeroed();
	n.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
	n.hWnd = hwnd;
	n.uID = 1;
	n.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
	n.uCallbackMessage = WM_TRAY;
	n.hIcon = icon(gfx::dpi_scale(hwnd), 16);
	copy_text(&mut n.szTip, &app().tip.borrow());
	if let Some((title, text)) = balloon {
		n.uFlags |= NIF_INFO;
		copy_text(&mut n.szInfoTitle, title);
		copy_text(&mut n.szInfo, text);
	}
	Shell_NotifyIconW(action, &n);
}

unsafe fn tray_menu(hwnd: HWND) {
	let menu = CreatePopupMenu();
	let add = |id: usize, text: &str, on: bool| {
		AppendMenuW(menu, MF_STRING | if on { MF_CHECKED } else { 0 }, id, wide(text).as_ptr());
	};
	let line = || AppendMenuW(menu, MF_SEPARATOR, 0, null());
	add(MENU_OPEN, "Open Lumen Lock", false);
	add(MENU_POWER, power_text(), false);
	add(MENU_LOCK, "Lock light", state::guard());
	add(MENU_RAINBOW, "Rainbow", state::rainbow());
	line();
	add(MENU_SETTINGS, "Advanced settings file…", false);
	line();
	add(MENU_EXIT, "Exit", false);

	let mut pt = POINT::default();
	GetCursorPos(&mut pt);
	SetForegroundWindow(hwnd); // otherwise the menu stays open when clicking elsewhere
	let pick = TrackPopupMenu(menu, TPM_RETURNCMD | TPM_RIGHTBUTTON, pt.x, pt.y, 0, hwnd, null());
	PostMessageW(hwnd, WM_NULL, 0, 0);
	DestroyMenu(menu);
	match pick as usize {
		MENU_OPEN => show(),
		MENU_POWER => toggle_off(),
		MENU_LOCK => set_guard(!state::guard()),
		MENU_RAINBOW => set_rainbow(!state::rainbow()),
		MENU_SETTINGS => {
			save();
			_ = std::process::Command::new("notepad.exe").arg(settings::path()).spawn();
		}
		MENU_EXIT => _ = DestroyWindow(hwnd),
		_ => {}
	}
}

// ---- drawing ----

fn draw(c: &Canvas) {
	let s = c.s;
	let at = |v: i32| px(v, s) as f32;
	if c.needs(Rect::new(0.0, 0.0, c.w, at(HERO.1))) {
		c.text("Lumen Lock", at(18), at(16), bold(16.0), theme::TEXT, true);
		c.text("Controls your PS4 controller's light bar", at(21), at(50), ui(9.0), theme::SUB, true);
	}
	let (x, y, w, h) = HERO;
	let hero = Rect::new(at(x), at(y), at(w), at(h));
	if c.needs(hero) {
		draw_hero(c, hero);
	}
	let cards = [
		(304, "Lock light", "Re-applies it if anything changes it"),
		(378, "Light colour", "Pick any colour for the light bar"),
		(452, "Rainbow", "Cycles smoothly through every colour"),
		(526, "Brightness", "Dims the light bar"),
		(600, "Start with Windows", "Opens hidden in the tray"),
	];
	for (y, title, sub) in cards {
		let r = Rect::new(at(20), at(y), at(340), at(64));
		if c.needs(r) {
			card(c, r, 12.0);
			c.text(title, r.x + at(16), r.y + at(12), bold(10.5), theme::TEXT, true);
			c.text(sub, r.x + at(16), r.y + at(35), ui(8.5), theme::SUB, true);
		}
	}
	let foot = Rect::new(at(20), at(674), at(340), at(20));
	if c.needs(foot) {
		let text = "Close the window to keep it running in the tray";
		c.text_in(text, foot, ui(8.0), theme::FAINT, DT_CENTER | DT_VCENTER, true);
	}
}

fn card(c: &Canvas, r: Rect, rad: f32) {
	let r = Rect::new(r.x + 0.5, r.y + 0.5, r.w - 1.5, r.h - 1.5);
	c.fill_round(r, rad * c.s, Fill::Solid(theme::CARD));
	c.stroke_round(r, rad * c.s, theme::BORDER, 1.0);
}

// Big status card: a drawn light bar plus connection and battery.
fn draw_hero(c: &Canvas, r: Rect) {
	let s = c.s;
	let a = app();
	let conn = a.conn.get();
	let guard = state::guard();
	card(c, r, 14.0);
	if let Some(b) = a.battery.get() {
		draw_battery(c, r, b);
	}

	let light = if state::cycling() { a.shown.get() } else { state::color() };
	let shown = if guard { light } else { rgb(0, 0, 64) };
	let lit = conn != Conn::None && shown != 0;
	let bar = Rect::new(r.x + r.w / 2.0 - 100.0 * s, r.y + 34.0 * s, 200.0 * s, 14.0 * s);
	let (mut fill, mut edge) = (theme::UNLIT, theme::BORDER);
	if lit {
		// Scale dim colours up so the preview stays visible, like the real LED.
		let (cr, cg, cb) = parts(shown);
		let peak = cr.max(cg).max(cb);
		fill = rgb(cr * 255 / peak, cg * 255 / peak, cb * 255 / peak);
		// Brightness dims the preview too, but never below what stays readable on screen.
		if guard {
			fill = lerp(theme::CARD, fill, 0.35 + 0.65 * state::brightness() as f32 / 100.0);
		}
		edge = lerp(fill, theme::WHITE, 0.4);
		for i in (1..=6).rev() {
			let g = bar.inflate(i as f32 * 3.0 * s);
			c.fill_round(g, g.h / 2.0, Fill::Alpha(14, fill));
		}
	}
	c.fill_round(bar, bar.h / 2.0, Fill::Solid(fill));
	c.stroke_round(bar, bar.h / 2.0, edge, 1.0);

	let head = match conn {
		Conn::None if guard => "Waiting for controller".to_string(),
		Conn::None => "No controller".into(),
		_ if !guard => "Not locked".into(),
		_ if light == 0 => "Light off".into(),
		_ if state::rainbow() => "Rainbow".into(),
		_ => format!("#{light:06X}"),
	};
	let row = |y: f32, h: f32| Rect::new(r.x, r.y + (y * s).floor(), r.w, (h * s).floor());
	c.text_in(&head, row(64.0, 36.0), bold(17.0), theme::TEXT, DT_CENTER | DT_VCENTER, true);

	let (line, dot) = match conn {
		Conn::Usb => ("DualShock 4 connected over USB", theme::GREEN),
		Conn::Bluetooth => ("DualShock 4 connected over Bluetooth", theme::GREEN),
		Conn::None => ("Connect your PS4 controller by USB or Bluetooth", theme::SUB),
	};
	let (tw, th) = c.measure(line, ui(9.0), true);
	let x = r.x + (r.w - (tw + 14.0 * s)) / 2.0;
	let y = r.y + 108.0 * s;
	c.disc(Rect::new(x, y + th / 2.0 - 4.0 * s, 8.0 * s, 8.0 * s), dot);
	c.text(line, x + 14.0 * s, y, ui(9.0), theme::SUB, true);

	c.text_in(&detail(), row(128.0, 18.0), ui(8.0), theme::FAINT, DT_CENTER, true);
}

// Top-right badge: "85%" and a small battery that fills to the level, with a bolt while charging.
fn draw_battery(c: &Canvas, card: Rect, b: Battery) {
	let s = c.s;
	let col = match b.level {
		_ if b.charging => theme::GREEN,
		0..=20 => theme::RED,
		21..=40 => theme::AMBER,
		_ => theme::TEXT,
	};
	let (bw, bh) = (22.0 * s, 11.0 * s);
	let top = card.y + 12.0 * s;
	let body = Rect::new(card.right() - 14.0 * s - bw - 2.0 * s, top, bw, bh);
	c.stroke_round(body, 2.5 * s, theme::SUB, 1.2 * s);
	c.rect(Rect::new(body.right() + 0.5 * s, top + bh * 0.3, 1.8 * s, bh * 0.4), Fill::Solid(theme::SUB));
	let inner = body.inflate(-2.2 * s);
	let w = (inner.w * b.level as f32 / 100.0).max(1.5 * s);
	c.fill_round(Rect::new(inner.x, inner.y, w, inner.h), 1.2 * s, Fill::Solid(col));
	if b.charging {
		let (cx, cy) = (body.x + body.w / 2.0, body.y + body.h / 2.0);
		let bolt = [(1.2, -5.0), (-3.0, 0.8), (-0.2, 0.8), (-1.2, 5.0), (3.0, -0.8), (0.2, -0.8)];
		c.polygon(&bolt.map(|(x, y)| Pt(cx + x * s, cy + y * s)), theme::WHITE, theme::CARD, 1.6 * s);
	}
	let text = format!("{}%", b.level);
	let (tw, th) = c.measure(&text, bold(9.0), false);
	c.text(&text, body.x - 6.0 * s - tw, top + bh / 2.0 - th / 2.0, bold(9.0), col, false);
}

#[cfg(test)]
mod tests {
	#[test]
	fn thousands_separators() {
		assert_eq!(super::thousands(7), "7");
		assert_eq!(super::thousands(1234), "1,234");
		assert_eq!(super::thousands(1234567), "1,234,567");
	}
}
