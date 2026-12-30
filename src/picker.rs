// Colour picker popup: shade box, hue bar, quick colours and a hex box.
use crate::app::{self, app};
use crate::color::{from_hsv, theme, to_hsv, Rgb};
use crate::controls::Id;
use crate::gfx::{self, bold, px, Canvas, Fill, Font, Pt, Rect};
use crate::state;
use std::cell::Cell;
use std::ptr::{null, null_mut};
use std::time::{Duration, Instant};
use windows_sys::core::{w, PCWSTR};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Dwm::DwmSetWindowAttribute;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::UI::Controls::EM_LIMITTEXT;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

pub const CLASS: PCWSTR = w!("LumenLock.Picker");
const SIZE: (i32, i32) = (260, 276);
const PRESETS: [Rgb; 10] =
	[0xFF0000, 0xFF5A00, 0xFFC800, 0x78FF00, 0x00FF00, 0x00FFC8, 0x0000FF, 0x8C00FF, 0xFF008C, 0xFFFFFF];

#[derive(Clone, Copy, PartialEq)]
enum Zone {
	None,
	Shade,
	Hue,
	Presets,
	Done,
}

// x, y, width, height at 96 dpi
const ZONES: [(Zone, (i32, i32, i32, i32)); 4] = [
	(Zone::Shade, (16, 16, 228, 140)),
	(Zone::Hue, (16, 168, 228, 16)),
	(Zone::Presets, (14, 196, 232, 26)),
	(Zone::Done, (174, 235, 70, 26)),
];

pub struct Picker {
	pub hwnd: Cell<HWND>,
	edit: Cell<HWND>,
	font: Cell<HFONT>,
	brush: Cell<HBRUSH>,
	hsv: Cell<(f32, f32, f32)>,
	drag: Cell<Zone>,
	syncing: Cell<bool>,
	closed: Cell<Option<Instant>>,
}

impl Default for Picker {
	fn default() -> Self {
		Picker {
			hwnd: Cell::new(null_mut()),
			edit: Cell::new(null_mut()),
			font: Cell::new(null_mut()),
			brush: Cell::new(null_mut()),
			hsv: Cell::new((0.0, 0.0, 0.0)),
			drag: Cell::new(Zone::None),
			syncing: Cell::new(false),
			closed: Cell::new(None),
		}
	}
}

fn area(z: Zone, s: f32) -> Rect {
	let (x, y, w, h) = ZONES.iter().find(|a| a.0 == z).map_or((0, 0, 0, 0), |a| a.1);
	Rect::new(px(x, s) as f32, px(y, s) as f32, px(w, s) as f32, px(h, s) as f32)
}

fn hit(x: f32, y: f32, s: f32) -> Zone {
	let inside = |r: Rect| x >= r.x && x < r.right() && y >= r.y && y < r.bottom();
	ZONES.iter().map(|z| z.0).find(|z| inside(area(*z, s))).unwrap_or(Zone::None)
}

pub fn open() {
	let p = &app().picker;
	// The click on the swatch may be the one that just closed it.
	if !p.hwnd.get().is_null() || p.closed.get().is_some_and(|t| t.elapsed() < Duration::from_millis(250)) {
		return;
	}
	unsafe {
		let owner = app().hwnd.get();
		let sw = app().ctl(Id::Color);
		let s = gfx::dpi_scale(sw);
		let mut at = RECT::default();
		GetWindowRect(sw, &mut at);
		let mut mi = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
		GetMonitorInfoW(MonitorFromWindow(owner, MONITOR_DEFAULTTONEAREST), &mut mi);
		let (width, height, work) = (px(SIZE.0, s), px(SIZE.1, s), mi.rcWork);
		let x = (at.right - width).min(work.right - width).max(work.left);
		let y = (at.bottom + px(6, s)).min(work.bottom - height).max(work.top);

		let inst = app::instance();
		let style = WS_POPUP | WS_CLIPCHILDREN;
		let hwnd = CreateWindowExW(
			WS_EX_CONTROLPARENT,
			CLASS,
			w!("Light colour"),
			style,
			x,
			y,
			width,
			height,
			owner,
			null_mut(),
			inst,
			null(),
		);
		if hwnd.is_null() {
			return;
		}
		p.hwnd.set(hwnd);
		p.drag.set(Zone::None);
		let (round, dark) = (2i32, 1i32);
		DwmSetWindowAttribute(hwnd, 33, (&raw const round).cast(), 4); // rounded corners (Win 11)
		DwmSetWindowAttribute(hwnd, 20, (&raw const dark).cast(), 4);

		p.brush.set(CreateSolidBrush(gfx::colorref(theme::BG)));
		p.font.set(gfx::make_font(Font { face: "Consolas", pt: 10.5, bold: false }, s));
		let style = WS_CHILD | WS_VISIBLE | WS_TABSTOP | WS_BORDER | (ES_UPPERCASE | ES_AUTOHSCROLL) as u32;
		let (ex, ey, ew, eh) = (px(32, s), px(236, s), px(90, s), px(24, s));
		let edit = CreateWindowExW(0, w!("EDIT"), null(), style, ex, ey, ew, eh, hwnd, 1 as _, inst, null());
		SendMessageW(edit, WM_SETFONT, p.font.get() as usize, 0);
		SendMessageW(edit, EM_LIMITTEXT, 6, 0);
		p.edit.set(edit);

		set_color(state::color(), true);
		ShowWindow(hwnd, SW_SHOW);
		SetFocus(hwnd);
	}
}

pub fn close() {
	let hwnd = app().picker.hwnd.get();
	if !hwnd.is_null() {
		unsafe { PostMessageW(hwnd, WM_CLOSE, 0, 0) };
	}
}

fn set_color(c: Rgb, update_hex: bool) {
	let p = &app().picker;
	let (h, s, v) = to_hsv(c);
	// Keep the hue when picking greys or black.
	p.hsv.set((if s > 0.0 && v > 0.0 { h } else { p.hsv.get().0 }, s, v));
	emit(c, update_hex);
}

fn set_hsv(h: f32, s: f32, v: f32) {
	app().picker.hsv.set((h, s, v));
	emit(from_hsv(h, s, v), true);
}

fn emit(c: Rgb, update_hex: bool) {
	let p = &app().picker;
	unsafe {
		if update_hex {
			p.syncing.set(true);
			SetWindowTextW(p.edit.get(), gfx::wide(&format!("{c:06X}")).as_ptr());
			p.syncing.set(false);
		}
		InvalidateRect(p.hwnd.get(), null(), 0);
	}
	if c != state::color() {
		app::apply_color(c, false); // saved when the picker closes
	}
}

fn drag(x: f32, y: f32, s: f32) {
	let (h, sat, v) = app().picker.hsv.get();
	let zone = app().picker.drag.get();
	let r = area(zone, s);
	let fx = ((x - r.x) / (r.w - 1.0)).clamp(0.0, 1.0);
	match zone {
		Zone::Shade => set_hsv(h, fx, 1.0 - ((y - r.y) / (r.h - 1.0)).clamp(0.0, 1.0)),
		// Dragging the hue on black or grey should give a visible colour.
		Zone::Hue => {
			set_hsv(fx.min(0.999) * 360.0, if sat < 0.05 { 1.0 } else { sat }, if v < 0.05 { 1.0 } else { v })
		}
		_ => {}
	}
}

fn hex_typed() {
	let p = &app().picker;
	if p.syncing.get() {
		return;
	}
	let mut buf = [0u16; 8];
	let n = unsafe { GetWindowTextW(p.edit.get(), buf.as_mut_ptr(), 8) } as usize;
	let text = String::from_utf16_lossy(&buf[..n]);
	if text.len() == 6 && text.bytes().all(|b| b.is_ascii_hexdigit()) {
		set_color(u32::from_str_radix(&text, 16).unwrap_or(0), false);
	}
}

pub unsafe extern "system" fn proc(hwnd: HWND, msg: u32, wp: WPARAM, l: LPARAM) -> LRESULT {
	let p = &app().picker;
	let mouse = || ((l as i16) as f32, ((l >> 16) as i16) as f32, gfx::dpi_scale(hwnd));
	match msg {
		WM_PAINT => gfx::paint(hwnd, theme::CARD, draw),
		WM_ERASEBKGND => return 1,
		WM_LBUTTONDOWN => {
			let (x, y, s) = mouse();
			let zone = hit(x, y, s);
			SetFocus(hwnd);
			match zone {
				Zone::Shade | Zone::Hue => {
					p.drag.set(zone);
					SetCapture(hwnd);
					drag(x, y, s);
				}
				Zone::Presets => {
					let r = area(zone, s);
					let i = ((x - r.x) / r.w * PRESETS.len() as f32) as usize;
					set_color(PRESETS[i.min(PRESETS.len() - 1)], true);
				}
				Zone::Done => close(),
				Zone::None => {}
			}
		}
		WM_MOUSEMOVE if GetCapture() == hwnd => {
			let (x, y, s) = mouse();
			drag(x, y, s);
		}
		WM_LBUTTONUP => {
			ReleaseCapture();
		}
		WM_CAPTURECHANGED => p.drag.set(Zone::None),
		WM_SETCURSOR if wp as HWND == hwnd => {
			let mut pt = POINT::default();
			GetCursorPos(&mut pt);
			ScreenToClient(hwnd, &mut pt);
			let cur = match hit(pt.x as f32, pt.y as f32, gfx::dpi_scale(hwnd)) {
				Zone::None => IDC_ARROW,
				Zone::Shade => IDC_CROSS,
				_ => IDC_HAND,
			};
			SetCursor(LoadCursorW(null_mut(), cur));
			return 1;
		}
		WM_COMMAND if (wp >> 16) as u32 == EN_CHANGE => hex_typed(),
		WM_CTLCOLOREDIT => {
			SetTextColor(wp as HDC, gfx::colorref(theme::TEXT));
			SetBkColor(wp as HDC, gfx::colorref(theme::BG));
			return p.brush.get() as LRESULT;
		}
		WM_ACTIVATE if wp & 0xFFFF == WA_INACTIVE as usize => close(),
		WM_DESTROY => {
			p.hwnd.set(null_mut());
			p.closed.set(Some(Instant::now()));
			app::save();
		}
		WM_NCDESTROY => {
			DeleteObject(p.font.get());
			DeleteObject(p.brush.get());
		}
		_ => return DefWindowProcW(hwnd, msg, wp, l),
	}
	0
}

// Escape and Enter close the picker, also while typing in the hex box.
pub fn wants_close(m: &MSG) -> bool {
	let p = app().picker.hwnd.get();
	!p.is_null()
		&& m.message == WM_KEYDOWN
		&& matches!(m.wParam as u16, VK_ESCAPE | VK_RETURN)
		&& (m.hwnd == p || m.hwnd == app().picker.edit.get())
}

fn draw(c: &Canvas) {
	let s = c.s;
	let (h, sat, v) = app().picker.hsv.get();
	let pure = from_hsv(h, 1.0, 1.0);

	let r = area(Zone::Shade, s);
	c.clipped(Rect::new(r.x, r.y, r.w - 1.0, r.h - 1.0), 8.0 * s, || {
		let g = r.inflate(1.0); // avoids wrapping the gradient's first pixel
		let across = (Pt(g.x, 0.0), Pt(g.right(), 0.0));
		let down = (Pt(0.0, g.y), Pt(0.0, g.bottom()));
		c.rect(r, Fill::Gradient { from: across.0, to: across.1, a: (255, theme::WHITE), b: (255, pure) });
		c.rect(r, Fill::Gradient { from: down.0, to: down.1, a: (0, 0), b: (255, 0) });
	});
	let (x, y, rad) = (r.x + sat * (r.w - 1.0), r.y + (1.0 - v) * (r.h - 1.0), 7.0 * s);
	let ring = if v > 0.5 && sat < 0.5 { theme::BLACK } else { theme::WHITE };
	c.ring(Rect::new(x - rad, y - rad, rad * 2.0, rad * 2.0), ring, 2.0);

	let r = area(Zone::Hue, s);
	let bar = Rect::new(r.x, r.y + 2.0, r.w - 1.0, r.h - 5.0);
	let wheel: [Rgb; 7] = std::array::from_fn(|i| from_hsv(i as f32 * 60.0, 1.0, 1.0));
	c.fill_round(bar, bar.h / 2.0, Fill::Stops { from: Pt(r.x, 0.0), to: Pt(r.right(), 0.0), colors: &wheel });
	let rad = (r.h - 2.0) / 2.0;
	let x = r.x + (h / 360.0 * (r.w - 1.0)).clamp(rad, r.w - 1.0 - rad);
	let knob = Rect::new(x - rad, r.y + 1.0, rad * 2.0, rad * 2.0);
	c.disc(knob, pure);
	c.ring(knob, theme::WHITE, 2.0);

	let r = area(Zone::Presets, s);
	let w = r.w / PRESETS.len() as f32;
	let d = w.min(r.h) - 4.0;
	for (i, &col) in PRESETS.iter().enumerate() {
		let at = Rect::new(r.x + i as f32 * w + (w - d) / 2.0, r.y + (r.h - d) / 2.0, d, d);
		gfx::swatch(c, at, col, d / 2.0, col == state::color());
	}

	c.text("#", px(16, s) as f32, px(238, s) as f32, bold(10.0), theme::SUB, true);
	let r = area(Zone::Done, s);
	c.rect(Rect::new(r.x - 0.5, r.y - 0.5, r.w, r.h), Fill::Solid(theme::ACCENT));
	c.text_in("Done", r, bold(9.0), theme::WHITE, DT_CENTER | DT_VCENTER, true);
}
