// Thin drawing layer: GDI+ for shapes (anti-aliased), GDI for text (ClearType).
use crate::color::{parts, theme, Rgb};
use std::ffi::c_void;
use std::ptr::null_mut;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::UI::HiDpi::GetDpiForWindow;
use windows_sys::Win32::UI::WindowsAndMessaging::GetClientRect;

type Obj = *mut c_void;

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Pt(pub f32, pub f32);

#[repr(C)]
struct StartupInput {
	version: u32,
	callback: usize,
	no_thread: i32,
	no_codecs: i32,
}

#[link(name = "gdiplus")]
extern "system" {
	fn GdiplusStartup(token: *mut usize, input: *const StartupInput, output: *mut c_void) -> i32;
	fn GdipCreateFromHDC(hdc: HDC, g: *mut Obj) -> i32;
	fn GdipDeleteGraphics(g: Obj) -> i32;
	fn GdipSetSmoothingMode(g: Obj, mode: i32) -> i32;
	fn GdipFlush(g: Obj, intention: i32) -> i32;
	fn GdipSetClipPath(g: Obj, path: Obj, mode: i32) -> i32;
	fn GdipResetClip(g: Obj) -> i32;
	fn GdipCreateSolidFill(argb: u32, brush: *mut Obj) -> i32;
	fn GdipCreateLineBrush(a: *const Pt, b: *const Pt, c1: u32, c2: u32, wrap: i32, brush: *mut Obj) -> i32;
	fn GdipSetLinePresetBlend(brush: Obj, colors: *const u32, pos: *const f32, n: i32) -> i32;
	fn GdipDeleteBrush(brush: Obj) -> i32;
	fn GdipCreatePen1(argb: u32, width: f32, unit: i32, pen: *mut Obj) -> i32;
	fn GdipSetPenLineCap197819(pen: Obj, start: i32, end: i32, dash: i32) -> i32;
	fn GdipDeletePen(pen: Obj) -> i32;
	fn GdipCreatePath(fill: i32, path: *mut Obj) -> i32;
	fn GdipAddPathArc(path: Obj, x: f32, y: f32, w: f32, h: f32, start: f32, sweep: f32) -> i32;
	fn GdipClosePathFigure(path: Obj) -> i32;
	fn GdipDeletePath(path: Obj) -> i32;
	fn GdipFillPath(g: Obj, brush: Obj, path: Obj) -> i32;
	fn GdipDrawPath(g: Obj, pen: Obj, path: Obj) -> i32;
	fn GdipFillRectangle(g: Obj, brush: Obj, x: f32, y: f32, w: f32, h: f32) -> i32;
	fn GdipFillEllipse(g: Obj, brush: Obj, x: f32, y: f32, w: f32, h: f32) -> i32;
	fn GdipDrawEllipse(g: Obj, pen: Obj, x: f32, y: f32, w: f32, h: f32) -> i32;
	fn GdipDrawLine(g: Obj, pen: Obj, x1: f32, y1: f32, x2: f32, y2: f32) -> i32;
	fn GdipDrawArc(g: Obj, pen: Obj, x: f32, y: f32, w: f32, h: f32, start: f32, sweep: f32) -> i32;
	fn GdipFillPolygon(g: Obj, brush: Obj, pts: *const Pt, n: i32, fill: i32) -> i32;
	fn GdipDrawPolygon(g: Obj, pen: Obj, pts: *const Pt, n: i32) -> i32;
}

pub fn startup() {
	let input = StartupInput { version: 1, callback: 0, no_thread: 0, no_codecs: 0 };
	let mut token = 0;
	unsafe { GdiplusStartup(&mut token, &input, null_mut()) };
}

pub fn wide(s: &str) -> Vec<u16> {
	s.encode_utf16().chain([0]).collect()
}

pub fn colorref(c: Rgb) -> COLORREF {
	let (r, g, b) = parts(c);
	r | g << 8 | b << 16
}

fn argb(alpha: u32, c: Rgb) -> u32 {
	alpha << 24 | c
}

pub fn dpi_scale(hwnd: HWND) -> f32 {
	#[cfg(debug_assertions)] // lets a debug build show how the window looks on a scaled display
	if let Some(s) = std::env::var("LUMEN_SCALE").ok().and_then(|s| s.parse().ok()) {
		return s;
	}
	unsafe { GetDpiForWindow(hwnd) as f32 / 96.0 }
}

pub fn px(v: i32, s: f32) -> i32 {
	(v as f32 * s).round() as i32
}

#[derive(Clone, Copy)]
pub struct Rect {
	pub x: f32,
	pub y: f32,
	pub w: f32,
	pub h: f32,
}

impl Rect {
	pub fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
		Rect { x, y, w, h }
	}
	pub fn inflate(self, d: f32) -> Self {
		Rect { x: self.x - d, y: self.y - d, w: self.w + 2.0 * d, h: self.h + 2.0 * d }
	}
	pub fn right(self) -> f32 {
		self.x + self.w
	}
	pub fn bottom(self) -> f32 {
		self.y + self.h
	}
}

#[derive(Clone, Copy)]
pub struct Font {
	pub face: &'static str,
	pub pt: f32,
	pub bold: bool,
}

pub const fn ui(pt: f32) -> Font {
	Font { face: "Segoe UI", pt, bold: false }
}

pub const fn bold(pt: f32) -> Font {
	Font { face: "Segoe UI", pt, bold: true }
}

pub fn make_font(f: Font, s: f32) -> HFONT {
	let height = -(f.pt * s * 96.0 / 72.0 - 0.01).ceil() as i32; // rounds up, as GDI+ fonts do
	let weight = if f.bold { 700 } else { 400 };
	unsafe { CreateFontW(height, 0, 0, 0, weight, 0, 0, 0, DEFAULT_CHARSET as u32, 0, 0, 0, 0, wide(f.face).as_ptr()) }
}

pub enum Fill<'a> {
	Solid(Rgb),
	Alpha(u32, Rgb),
	Gradient { from: Pt, to: Pt, a: (u32, Rgb), b: (u32, Rgb) },
	Stops { from: Pt, to: Pt, colors: &'a [Rgb] },
}

impl Fill<'_> {
	// Creates the GDI+ brush, runs `f` with it, then frees it.
	fn with(&self, f: impl FnOnce(Obj)) {
		let mut b = null_mut();
		unsafe {
			match *self {
				Fill::Solid(c) => GdipCreateSolidFill(argb(255, c), &mut b),
				Fill::Alpha(a, c) => GdipCreateSolidFill(argb(a, c), &mut b),
				Fill::Gradient { from, to, a, b: end } => {
					GdipCreateLineBrush(&from, &to, argb(a.0, a.1), argb(end.0, end.1), 3, &mut b)
				}
				Fill::Stops { from, to, colors } => {
					GdipCreateLineBrush(&from, &to, 0, 0, 3, &mut b);
					let argbs: Vec<u32> = colors.iter().map(|c| argb(255, *c)).collect();
					let pos: Vec<f32> = (0..colors.len()).map(|i| i as f32 / (colors.len() - 1) as f32).collect();
					GdipSetLinePresetBlend(b, argbs.as_ptr(), pos.as_ptr(), colors.len() as i32)
				}
			};
			f(b);
			GdipDeleteBrush(b);
		}
	}
}

fn with_pen(c: Rgb, width: f32, f: impl FnOnce(Obj)) {
	let mut p = null_mut();
	unsafe {
		GdipCreatePen1(argb(255, c), width, 0, &mut p);
		f(p);
		GdipDeletePen(p);
	}
}

fn with_round(r: Rect, rad: f32, f: impl FnOnce(Obj)) {
	let d = (rad * 2.0).min(r.w.min(r.h));
	let mut p = null_mut();
	unsafe {
		GdipCreatePath(0, &mut p);
		GdipAddPathArc(p, r.x, r.y, d, d, 180.0, 90.0);
		GdipAddPathArc(p, r.right() - d, r.y, d, d, 270.0, 90.0);
		GdipAddPathArc(p, r.right() - d, r.bottom() - d, d, d, 0.0, 90.0);
		GdipAddPathArc(p, r.x, r.bottom() - d, d, d, 90.0, 90.0);
		GdipClosePathFigure(p);
		f(p);
		GdipDeletePath(p);
	}
}

pub struct Canvas {
	hdc: HDC,
	g: Obj,
	pub s: f32, // DPI scale, 1.0 = 96 dpi
	pub w: f32,
	pub h: f32,
	dirty: RECT,
}

impl Canvas {
	// False when nothing in `r` needs repainting.
	pub fn needs(&self, r: Rect) -> bool {
		let d = &self.dirty;
		r.x < d.right as f32 && r.right() > d.left as f32 && r.y < d.bottom as f32 && r.bottom() > d.top as f32
	}
	pub fn fill_round(&self, r: Rect, rad: f32, fill: Fill) {
		with_round(r, rad, |p| fill.with(|b| unsafe { _ = GdipFillPath(self.g, b, p) }));
	}
	pub fn stroke_round(&self, r: Rect, rad: f32, c: Rgb, width: f32) {
		with_round(r, rad, |p| with_pen(c, width, |pen| unsafe { _ = GdipDrawPath(self.g, pen, p) }));
	}
	pub fn rect(&self, r: Rect, fill: Fill) {
		fill.with(|b| unsafe { _ = GdipFillRectangle(self.g, b, r.x, r.y, r.w, r.h) });
	}
	pub fn disc(&self, r: Rect, c: Rgb) {
		Fill::Solid(c).with(|b| unsafe { _ = GdipFillEllipse(self.g, b, r.x, r.y, r.w, r.h) });
	}
	pub fn ring(&self, r: Rect, c: Rgb, width: f32) {
		with_pen(c, width, |p| unsafe { _ = GdipDrawEllipse(self.g, p, r.x, r.y, r.w, r.h) });
	}
	pub fn line(&self, a: Pt, b: Pt, c: Rgb, width: f32, round_caps: bool) {
		with_pen(c, width, |p| unsafe {
			if round_caps {
				GdipSetPenLineCap197819(p, 2, 2, 0);
			}
			GdipDrawLine(self.g, p, a.0, a.1, b.0, b.1);
		});
	}
	pub fn arc(&self, r: Rect, start: f32, sweep: f32, c: Rgb, width: f32) {
		with_pen(c, width, |p| unsafe {
			GdipSetPenLineCap197819(p, 2, 2, 0);
			GdipDrawArc(self.g, p, r.x, r.y, r.w, r.h, start, sweep);
		});
	}
	pub fn polygon(&self, pts: &[Pt], fill: Rgb, outline: Rgb, width: f32) {
		let n = pts.len() as i32;
		with_pen(outline, width, |p| unsafe { _ = GdipDrawPolygon(self.g, p, pts.as_ptr(), n) });
		Fill::Solid(fill).with(|b| unsafe { _ = GdipFillPolygon(self.g, b, pts.as_ptr(), n, 0) });
	}
	pub fn clipped(&self, r: Rect, rad: f32, f: impl FnOnce()) {
		with_round(r, rad, |p| unsafe {
			GdipSetClipPath(self.g, p, 0);
			f();
			GdipResetClip(self.g);
		});
	}

	// Text with the font's natural side margins when `pad` is set (what WinForms labels do).
	// Returns the text's size including those margins. DT_CALCRECT in `flags` only measures.
	fn text_raw(&self, t: &str, r: RECT, f: Font, c: Rgb, flags: u32, pad: bool) -> (f32, f32) {
		unsafe {
			GdipFlush(self.g, 1);
			let font = make_font(f, self.s);
			let old = SelectObject(self.hdc, font);
			let mut params = DRAWTEXTPARAMS { cbSize: size_of::<DRAWTEXTPARAMS>() as u32, ..std::mem::zeroed() };
			if pad {
				let mut tm: TEXTMETRICW = std::mem::zeroed();
				GetTextMetricsW(self.hdc, &mut tm);
				params.iLeftMargin = (tm.tmHeight as f32 / 6.0).ceil() as i32;
				params.iRightMargin = (tm.tmHeight as f32 / 4.0).ceil() as i32;
			}
			SetTextColor(self.hdc, colorref(c));
			let mut buf = wide(t);
			let mut r = r;
			DrawTextExW(self.hdc, buf.as_mut_ptr(), buf.len() as i32 - 1, &mut r, flags | DT_NOPREFIX, &params);
			SelectObject(self.hdc, old);
			DeleteObject(font);
			((r.right - r.left) as f32, (r.bottom - r.top) as f32)
		}
	}
	pub fn measure(&self, t: &str, f: Font, pad: bool) -> (f32, f32) {
		self.text_raw(t, RECT { left: 0, top: 0, right: 0, bottom: 0 }, f, 0, DT_CALCRECT | DT_SINGLELINE, pad)
	}
	pub fn text(&self, t: &str, x: f32, y: f32, f: Font, c: Rgb, pad: bool) {
		let r = RECT { left: x as i32, top: y as i32, right: i32::MAX / 4, bottom: i32::MAX / 4 };
		self.text_raw(t, r, f, c, DT_SINGLELINE | DT_NOCLIP, pad);
	}
	pub fn text_in(&self, t: &str, r: Rect, f: Font, c: Rgb, flags: u32, pad: bool) {
		let left = r.x as i32;
		let mut top = r.y as i32;
		if flags & DT_VCENTER != 0 {
			// GDI rounds the centre down; round up so text sits optically centred.
			top += ((r.h - self.measure(t, f, pad).1) / 2.0).ceil() as i32;
		}
		let flags = flags & !DT_VCENTER | DT_NOCLIP;
		let r = RECT { left, top, right: left + r.w as i32, bottom: top + r.h as i32 };
		self.text_raw(t, r, f, c, DT_SINGLELINE | flags, pad);
	}
}

// Handles WM_PAINT through an off-screen bitmap, so nothing flickers.
pub fn paint(hwnd: HWND, bg: Rgb, draw: impl FnOnce(&Canvas)) {
	unsafe {
		let mut ps: PAINTSTRUCT = std::mem::zeroed();
		let dc = BeginPaint(hwnd, &mut ps);
		let mut rc: RECT = std::mem::zeroed();
		GetClientRect(hwnd, &mut rc);
		let d = ps.rcPaint;
		if d.right > d.left && d.bottom > d.top {
			let mem = CreateCompatibleDC(dc);
			let bmp = CreateCompatibleBitmap(dc, rc.right, rc.bottom);
			let old = SelectObject(mem, bmp);
			IntersectClipRect(mem, d.left, d.top, d.right, d.bottom);
			let brush = CreateSolidBrush(colorref(bg));
			FillRect(mem, &d, brush);
			DeleteObject(brush);
			SetBkMode(mem, TRANSPARENT as _);

			let mut g = null_mut();
			GdipCreateFromHDC(mem, &mut g);
			GdipSetSmoothingMode(g, 4); // anti-alias
			let canvas = Canvas { hdc: mem, g, s: dpi_scale(hwnd), w: rc.right as f32, h: rc.bottom as f32, dirty: d };
			draw(&canvas);
			GdipFlush(g, 1);
			GdipDeleteGraphics(g);

			BitBlt(dc, d.left, d.top, d.right - d.left, d.bottom - d.top, mem, d.left, d.top, SRCCOPY);
			SelectObject(mem, old);
			DeleteObject(bmp);
			DeleteDC(mem);
		}
		EndPaint(hwnd, &ps);
	}
}

// Colour swatch; black shows as "off" with a slash.
pub fn swatch(c: &Canvas, r: Rect, color: Rgb, rad: f32, selected: bool) {
	c.fill_round(r, rad, Fill::Solid(if color == 0 { theme::BG } else { color }));
	if selected {
		c.stroke_round(r, rad, theme::WHITE, 2.0);
	} else {
		c.stroke_round(r, rad, theme::BORDER, 1.0);
	}
	if color == 0 {
		let a = Pt(r.x + r.w * 0.25, r.bottom() - r.h * 0.25);
		let b = Pt(r.right() - r.w * 0.25, r.y + r.h * 0.25);
		c.line(a, b, theme::SLASH, 2.0, false);
	}
}
