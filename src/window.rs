use raw_window_handle::{WaylandDisplayHandle, WaylandWindowHandle};
use std::{
    ffi::{CStr, c_char, c_void},
    ptr::NonNull,
};

#[repr(C)]
#[derive(Default)]
struct RawEvent {
    kind: i32,
    a: i32,
    b: i32,
    x: f32,
    y: f32,
    scan: u32,
    shifted: u32,
    text: *const c_char,
}

unsafe extern "C" {
    fn mt_open(transparent: bool, app_id: *const c_char, title: *const c_char) -> *mut c_void;
    fn mt_set_blur(window: *mut c_void, enabled: bool) -> bool;
    fn mt_drop_clipboard() -> bool;
    fn mt_close(window: *mut c_void);
    fn mt_native(window: *mut c_void, display: i32) -> *mut c_void;
    fn mt_event_next(event: *mut RawEvent, timeout: i32) -> i32;
    fn mt_measure_start(window: *mut c_void) -> i32;
    fn mt_measure_frame(window: *mut c_void, serial: u64);
    fn mt_wake();
    fn mt_fullscreen(window: *mut c_void) -> bool;
    fn mt_frame_pending() -> i32;
    fn mt_request_frame(window: *mut c_void);
    fn mt_theme_wake();
    fn SDL_SetWindowTitle(window: *mut c_void, title: *const c_char) -> bool;
    fn SDL_GetError() -> *const c_char;
    fn SDL_GetWindowSizeInPixels(window: *mut c_void, w: *mut i32, h: *mut i32) -> bool;
    fn SDL_GetWindowDisplayScale(window: *mut c_void) -> f32;
    fn SDL_GetClipboardText() -> *mut c_char;
    fn SDL_SetClipboardText(value: *const c_char) -> bool;
    fn SDL_free(ptr: *mut c_void);
}

pub enum Event {
    Quit,
    Resize,
    Paint,
    Text(Vec<u8>),
    Drop(Vec<u8>, bool),
    Clipboard(Vec<u8>),
    Key(u32, u32, u32, u32),
    Pointer(crate::model::Pointer, f32, f32, u32),
    Focus(bool),
    Theme,
    Other,
}
pub struct Window(NonNull<c_void>);
impl Window {
    pub fn open(transparent: bool, app_id: &str, title: &str) -> Result<Self, String> {
        let app_id = std::ffi::CString::new(app_id).map_err(|e| e.to_string())?;
        let title = std::ffi::CString::new(title).map_err(|e| e.to_string())?;
        NonNull::new(unsafe { mt_open(transparent, app_id.as_ptr(), title.as_ptr()) })
            .map(Self)
            .ok_or_else(|| {
                unsafe { CStr::from_ptr(SDL_GetError()) }
                    .to_string_lossy()
                    .into_owned()
            })
    }
    pub fn set_title(&self, title: &str) {
        if let Ok(s) = std::ffi::CString::new(title) {
            unsafe {
                SDL_SetWindowTitle(self.0.as_ptr(), s.as_ptr());
            }
        }
    }
    pub fn set_blur(&self, enabled: bool) -> bool {
        unsafe { mt_set_blur(self.0.as_ptr(), enabled) }
    }
    pub fn target(&self) -> Result<wgpu::SurfaceTargetUnsafe, String> {
        let display =
            NonNull::new(unsafe { mt_native(self.0.as_ptr(), 1) }).ok_or("wl_display ausente")?;
        let surface =
            NonNull::new(unsafe { mt_native(self.0.as_ptr(), 0) }).ok_or("wl_surface ausente")?;
        Ok(wgpu::SurfaceTargetUnsafe::RawHandle {
            raw_window_handle: WaylandWindowHandle::new(surface).into(),
            raw_display_handle: Some(WaylandDisplayHandle::new(display).into()),
        })
    }
    pub fn size(&self) -> (u32, u32) {
        let (mut w, mut h) = (0, 0);
        unsafe {
            SDL_GetWindowSizeInPixels(self.0.as_ptr(), &mut w, &mut h);
        }
        (w.max(0) as u32, h.max(0) as u32)
    }
    pub fn scale(&self) -> f32 {
        unsafe { SDL_GetWindowDisplayScale(self.0.as_ptr()) }.max(1.0)
    }
    pub fn measure(&self) -> bool {
        unsafe { mt_measure_start(self.0.as_ptr()) != 0 }
    }
    pub fn fullscreen(&self) -> bool {
        unsafe { mt_fullscreen(self.0.as_ptr()) }
    }
    pub fn awaiting_frame(&self) -> bool {
        unsafe { mt_frame_pending() != 0 }
    }
    pub fn request_frame(&self) {
        unsafe { mt_request_frame(self.0.as_ptr()) }
    }

    pub fn feedback(&self, seq: u64) {
        unsafe { mt_measure_frame(self.0.as_ptr(), seq) }
    }
    pub fn event(&self, timeout: i32) -> Option<Event> {
        let mut raw = RawEvent::default();
        if unsafe { mt_event_next(&mut raw, timeout) } == 0 {
            return None;
        }
        Some(match raw.kind {
            1 => Event::Quit,
            2 => Event::Resize,
            3 => Event::Paint,
            4 if !raw.text.is_null() => {
                Event::Text(unsafe { CStr::from_ptr(raw.text) }.to_bytes().to_vec())
            }
            5 => Event::Key(raw.a as u32, raw.b as u32, raw.scan, raw.shifted),
            7 => Event::Focus(raw.a != 0),
            k @ (6 | 8..=10) => {
                use crate::model::Pointer::*;
                let action = match k {
                    6 => Wheel(raw.a),
                    8 => Down(raw.a as u8),
                    9 => Up(raw.a as u8),
                    _ => Move,
                };
                Event::Pointer(action, raw.x, raw.y, raw.b as u32)
            }
            11 => Event::Theme,
            12..=14 if raw.a > 0 && !raw.text.is_null() => {
                let data =
                    unsafe { std::slice::from_raw_parts(raw.text.cast::<u8>(), raw.a as usize) }
                        .to_vec();
                if raw.kind == 14 {
                    Event::Clipboard(data)
                } else {
                    Event::Drop(data, raw.kind == 13)
                }
            }
            _ => Event::Other,
        })
    }
}
impl Drop for Window {
    fn drop(&mut self) {
        unsafe { mt_close(self.0.as_ptr()) }
    }
}
pub fn wake() {
    unsafe { mt_wake() }
}
pub fn theme_wake() {
    unsafe { mt_theme_wake() }
}
pub fn clipboard() -> Vec<u8> {
    if unsafe { mt_drop_clipboard() } {
        return Vec::new();
    }
    let ptr = unsafe { SDL_GetClipboardText() };
    if ptr.is_null() {
        return vec![];
    }
    let bytes = unsafe { CStr::from_ptr(ptr) }.to_bytes().to_vec();
    unsafe { SDL_free(ptr.cast()) }
    bytes
}

pub fn copy(text: &str) {
    if let Ok(s) = std::ffi::CString::new(text) {
        unsafe {
            SDL_SetClipboardText(s.as_ptr());
        }
    }
}
