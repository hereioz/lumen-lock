// The six interactive controls. Each is a real child window, so Tab, focus and screen readers work.
use crate::app::{self, app};
use crate::color::{lerp, theme};
use crate::gfx::{self, bold, Canvas, Fill, Pt, Rect};
use crate::{acc, state, system};
use std::ptr::null_mut;
use windows_sys::core::{w, PCWSTR};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::UI::Controls::WM_MOUSELEAVE;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

pub const CLASS: PCWSTR = w!("LumenLock.Control");
const ANIM: usize = 1;

#[derive(Clone, Copy, PartialEq)]
pub enum Id {
	Power,
	Lock,
	Color,
	Rainbow,
	Brightness,
	Startup,
}

pub struct Spec {
	pub id: Id,
	pub name: &'static str,
	pub at: (i32, i32, i32, i32), // x, y, width, height at 96 dpi
	pub role: i32,
}

const fn spec(id: Id, name: &'static str, at: (i32, i32, i32, i32), role: i32) -> Spec {
	Spec { id, name, at, role }
}

// In tab order; index = the enum value.
pub const ALL: [Spec; 6] = [
	spec(Id::Power, "Turn light off", (20, 248, 340, 44), acc::ROLE_BUTTON),
	spec(Id::Lock, "Lock light", (300, 324, 44, 24), acc::ROLE_CHECK),
	spec(Id::Color, "Light colour", (288, 395, 56, 30), acc::ROLE_BUTTON),
	spec(Id::Rainbow, "Rainbow", (300, 472, 44, 24), acc::ROLE_CHECK),
	spec(Id::Brightness, "Brightness", (194, 546, 150, 24), acc::ROLE_SLIDER),
	spec(Id::Startup, "Start with Windows", (300, 620, 44, 24), acc::ROLE_CHECK),
];

pub fn id_of(hwnd: HWND) -> Id {
	ALL[(unsafe { GetDlgCtrlID(hwnd) } as usize).min(ALL.len() - 1)].id
}

fn is_on(id: Id) -> bool {
	match id {
		Id::Lock => state::guard(),
		Id::Rainbow => state::rainbow(),
		Id::Startup => app().startup.get(),
		_ => false,
	}
}

fn is_toggle(id: Id) -> bool {
	matches!(id, Id::Lock | Id::Rainbow | Id::Startup)
}

// Call after the state behind a control changed.
pub fn refresh(id: Id) {
	let hwnd = app().ctl(id);
	unsafe {
		if is_toggle(id) {
			acc::checked(hwnd, is_on(id), GetFocus() == hwnd);
			if app().knob[id as usize].get() != is_on(id) as u8 as f32 {
				SetTimer(hwnd, ANIM, 15, None);
			}
		} else if id == Id::Brightness {
			acc::value(hwnd, &format!("{}%", state::brightness()));
		}
		InvalidateRect(hwnd, null_mut(), 0);
	}
}

// Puts the knob straight at its place, without sliding.
pub fn settle(id: Id) {
	app().knob[id as usize].set(is_on(id) as u8 as f32);
	refresh(id);
}

fn activate(id: Id) {
	match id {
		Id::Power => app::toggle_off(),
		Id::Lock => app::set_guard(!state::guard()),
		Id::Color => crate::picker::open(),
		Id::Rainbow => app::set_rainbow(!state::rainbow()),
		Id::Startup => {
			system::set_startup(!app().startup.get());
			app().startup.set(system::is_startup());
			refresh(id);
		}
		Id::Brightness => {}
	}
}

fn slide_to_mouse(hwnd: HWND, l: LPARAM) {
	let s = gfx::dpi_scale(hwnd);
	let mut rc = RECT::default();
	unsafe { GetClientRect(hwnd, &mut rc) };
	let (x, w) = track(rc.right as f32, s);
	app::set_brightness((((l as i16) as f32 - x) / w * 100.0).round() as i32);
}

fn track(width: f32, s: f32) -> (f32, f32) {
	(44.0 * s, width - 52.0 * s)
}

pub unsafe extern "system" fn proc(hwnd: HWND, msg: u32, wp: WPARAM, l: LPARAM) -> LRESULT {
	let id = id_of(hwnd);
	let slider = id == Id::Brightness;
	let redraw = || {
		InvalidateRect(hwnd, null_mut(), 0);
	};
	match msg {
		WM_PAINT => {
			let bg = if id == Id::Power { theme::BG } else { theme::CARD };
			gfx::paint(hwnd, bg, |c| draw(c, id, hwnd));
		}
		WM_ERASEBKGND => return 1,
		WM_MOUSEMOVE => {
			if app().hover.replace(hwnd) != hwnd {
				let mut t =
					TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: hwnd, dwHoverTime: 0 };
				TrackMouseEvent(&mut t);
				redraw();
			}
			if slider && GetCapture() == hwnd {
				slide_to_mouse(hwnd, l);
			}
		}
		WM_MOUSELEAVE => {
			if app().hover.get() == hwnd {
				app().hover.set(null_mut());
			}
			redraw();
		}
		WM_LBUTTONDOWN => {
			app().focus_cues.set(false);
			SetFocus(hwnd);
			SetCapture(hwnd);
			if slider {
				slide_to_mouse(hwnd, l);
			}
			redraw();
		}
		WM_LBUTTONUP => {
			if GetCapture() == hwnd {
				ReleaseCapture();
				let mut rc = RECT::default();
				GetClientRect(hwnd, &mut rc);
				let p = POINT { x: (l as i16) as i32, y: ((l >> 16) as i16) as i32 };
				if PtInRect(&rc, p) != 0 {
					activate(id);
				}
			}
		}
		WM_CAPTURECHANGED => redraw(),
		WM_MOUSEWHEEL if slider => {
			let up = ((wp >> 16) as i16) > 0;
			app::set_brightness(state::brightness() as i32 + if up { 5 } else { -5 });
		}
		WM_KEYDOWN => {
			let key = wp as u16;
			let b = state::brightness() as i32;
			match key {
				VK_SPACE | VK_RETURN if !slider && l & (1 << 30) == 0 => activate(id),
				VK_LEFT | VK_DOWN if slider => app::set_brightness(b - 5),
				VK_RIGHT | VK_UP if slider => app::set_brightness(b + 5),
				VK_HOME if slider => app::set_brightness(0),
				VK_END if slider => app::set_brightness(100),
				_ => return DefWindowProcW(hwnd, msg, wp, l),
			}
		}
		WM_GETDLGCODE => {
			// Take arrows (slider) and Enter; leave Tab to the dialog handling.
			let m = l as *const MSG;
			let enter = !m.is_null() && (*m).wParam as u16 == VK_RETURN;
			return (if slider { DLGC_WANTARROWS } else { 0 } | if enter { DLGC_WANTMESSAGE } else { 0 }) as LRESULT;
		}
		WM_SETFOCUS | WM_KILLFOCUS => {
			if msg == WM_SETFOCUS {
				app().last_focus.set(hwnd);
			}
			if is_toggle(id) {
				acc::checked(hwnd, is_on(id), msg == WM_SETFOCUS);
			}
			redraw();
		}
		WM_TIMER if wp == ANIM => {
			let knob = &app().knob[id as usize];
			let to = is_on(id) as u8 as f32;
			let mut pos = knob.get() + (to - knob.get()) * 0.3;
			if (to - pos).abs() < 0.01 {
				pos = to;
				KillTimer(hwnd, ANIM);
			}
			knob.set(pos);
			redraw();
		}
		_ => return DefWindowProcW(hwnd, msg, wp, l),
	}
	0
}

fn draw(c: &Canvas, id: Id, hwnd: HWND) {
	let hover = app().hover.get() == hwnd;
	let held = unsafe { GetCapture() } == hwnd;
	let focus = app().focus_cues.get() && unsafe { GetFocus() } == hwnd;
	match id {
		Id::Power => draw_power(c, hover, held && hover, focus),
		Id::Color => {
			gfx::swatch(c, Rect::new(1.0, 1.0, c.w - 3.0, c.h - 3.0), state::color(), 8.0 * c.s, focus);
		}
		Id::Brightness => draw_slider(c, hover || held, focus),
		_ => draw_toggle(c, app().knob[id as usize].get(), focus),
	}
}

fn draw_toggle(c: &Canvas, pos: f32, focus: bool) {
	let r = Rect::new(1.0, 1.0, c.w - 2.0, c.h - 2.0);
	c.fill_round(r, r.h / 2.0, Fill::Solid(lerp(theme::TRACK, theme::ACCENT, pos)));
	if focus {
		c.stroke_round(r.inflate(-0.5), r.h / 2.0, theme::WHITE, 1.5 * c.s);
	}
	let pad = r.h * 0.14;
	let d = r.h - pad * 2.0;
	c.disc(Rect::new(r.x + pad + (r.w - pad * 2.0 - d) * pos, r.y + pad, d, d), theme::WHITE);
}

fn draw_slider(c: &Canvas, big: bool, focus: bool) {
	let s = c.s;
	let value = state::brightness();
	let label = Rect::new(0.0, 0.0, (40.0 * s).floor(), c.h);
	c.text_in(&format!("{value}%"), label, bold(9.5), theme::TEXT, DT_LEFT | DT_VCENTER, false);

	let (x, w) = track(c.w, s);
	let h = 6.0 * s;
	let y = c.h / 2.0 - h / 2.0;
	c.fill_round(Rect::new(x, y, w, h), h / 2.0, Fill::Solid(theme::TRACK));
	let fill = w * value as f32 / 100.0;
	if fill > 0.0 {
		c.fill_round(Rect::new(x, y, fill.max(h), h), h / 2.0, Fill::Solid(theme::ACCENT));
	}
	let d = if big { 16.0 } else { 14.0 } * s;
	let knob = Rect::new(x + fill - d / 2.0, c.h / 2.0 - d / 2.0, d, d);
	c.disc(knob, theme::WHITE);
	if focus {
		c.ring(knob.inflate(2.0 * s), theme::ACCENT, 2.0 * s);
	}
}

// Power glyph and label, centred together. Accent fill when it turns the light on.
fn draw_power(c: &Canvas, hover: bool, down: bool, focus: bool) {
	let off = state::color() == 0;
	let mut fill = if off { theme::ACCENT } else { theme::CARD };
	if hover {
		fill = lerp(fill, theme::WHITE, if off { 0.12 } else { 0.05 });
	}
	if down {
		fill = lerp(fill, theme::BLACK, 0.15);
	}
	let r = Rect::new(0.5, 0.5, c.w - 1.5, c.h - 1.5);
	c.fill_round(r, 12.0 * c.s, Fill::Solid(fill));
	c.stroke_round(r, 12.0 * c.s, if off { fill } else { theme::BORDER }, 1.0);
	if focus {
		c.stroke_round(r.inflate(-2.0 * c.s), 10.0 * c.s, theme::WHITE, 1.5 * c.s);
	}

	let text = app::power_text();
	let font = bold(10.5);
	let (tw, th) = c.measure(text, font, true);
	let (ic, gap) = (th * 0.8, th * 0.45);
	let (x, cy) = ((c.w - (ic + gap + tw)) / 2.0, c.h / 2.0);
	let fg = if off { theme::WHITE } else { theme::TEXT };
	let pen = (ic / 9.0).max(1.6);
	c.arc(Rect::new(x, cy - ic / 2.0, ic, ic), -50.0, 280.0, fg, pen);
	c.line(Pt(x + ic / 2.0, cy - ic / 2.0 - 1.0), Pt(x + ic / 2.0, cy), fg, pen, true);
	c.text(text, x + ic + gap, cy - th / 2.0, font, fg, true);
}
