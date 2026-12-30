//! The page draws the title bar. Windows shows its snap layouts only for a window that says "this is the
//! maximize button", which a page can't do, so a window that draws nothing lies over the page's button.

use serde::Deserialize;

/// Where the page's maximize button is, in device pixels of the window.
#[derive(Clone, Copy, Debug, Deserialize)]
pub struct ButtonArea {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

/// What the pointer does over the button, which the page no longer sees by itself.
#[cfg_attr(
    not(windows),
    allow(dead_code, reason = "only Windows covers the button")
)]
#[derive(Clone, Copy, Debug, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ButtonState {
    Idle,
    Hover,
    Down,
}

#[cfg(windows)]
pub use cover::place;

#[cfg(windows)]
mod cover {
    use super::{ButtonArea, ButtonState};
    use std::{
        ptr,
        sync::{
            OnceLock,
            atomic::{AtomicBool, AtomicPtr, Ordering::Relaxed},
        },
    };
    use windows_sys::{
        Win32::{
            Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM},
            Graphics::Gdi::ValidateRect,
            System::LibraryLoader::GetModuleHandleW,
            UI::{
                Input::KeyboardAndMouse::{
                    TME_LEAVE, TME_NONCLIENT, TRACKMOUSEEVENT, TrackMouseEvent,
                },
                WindowsAndMessaging::{
                    CreateWindowExW, DefWindowProcW, GetParent, GetSystemMetrics, GetWindowRect,
                    HTMAXBUTTON, HTTRANSPARENT, HWND_TOP, IsZoomed, PostMessageW, RegisterClassW,
                    SC_MAXIMIZE, SC_RESTORE, SM_CYFRAME, SWP_NOACTIVATE, SWP_SHOWWINDOW,
                    SetWindowPos, WM_ERASEBKGND, WM_NCHITTEST, WM_NCLBUTTONDBLCLK,
                    WM_NCLBUTTONDOWN, WM_NCLBUTTONUP, WM_NCMOUSELEAVE, WM_NCMOUSEMOVE, WM_PAINT,
                    WM_SYSCOMMAND, WNDCLASSW, WS_CHILD, WS_CLIPSIBLINGS,
                },
            },
        },
        w,
    };

    type Tell = Box<dyn Fn(ButtonState) + Send + Sync>;

    // The app has one window, so it has one cover.
    static COVER: AtomicPtr<core::ffi::c_void> = AtomicPtr::new(ptr::null_mut());
    static TELL: OnceLock<Tell> = OnceLock::new();
    static IS_OVER: AtomicBool = AtomicBool::new(false);
    static IS_DOWN: AtomicBool = AtomicBool::new(false);

    /// Lays the cover over the button. Must run on the thread that owns `owner`.
    pub fn place(
        owner: HWND,
        area: ButtonArea,
        tell: impl Fn(ButtonState) + Send + Sync + 'static,
    ) {
        TELL.get_or_init(|| Box::new(tell));
        let mut cover = COVER.load(Relaxed);
        if cover.is_null() {
            cover = create(owner);
            COVER.store(cover, Relaxed);
        }
        if cover.is_null() {
            tracing::warn!("snap layouts are not available");
            return;
        }
        let ButtonArea {
            x,
            y,
            width,
            height,
        } = area;
        // SAFETY: `cover` was created below on this thread and lives as long as its owner.
        unsafe {
            SetWindowPos(
                cover,
                HWND_TOP,
                x,
                y,
                width,
                height,
                SWP_NOACTIVATE | SWP_SHOWWINDOW,
            )
        };
    }

    fn create(owner: HWND) -> HWND {
        let name = w!("NexRemoteMaximizeButton");
        // SAFETY: the class name is static, the procedure has the right signature and `owner` is a live
        // window of this thread.
        unsafe {
            let instance = GetModuleHandleW(ptr::null());
            let class = WNDCLASSW {
                lpfnWndProc: Some(on_message),
                hInstance: instance,
                lpszClassName: name,
                ..std::mem::zeroed()
            };
            RegisterClassW(&raw const class);
            CreateWindowExW(
                0,
                name,
                ptr::null(),
                WS_CHILD | WS_CLIPSIBLINGS,
                0,
                0,
                0,
                0,
                owner,
                ptr::null_mut(),
                instance,
                ptr::null(),
            )
        }
    }

    fn tell(state: ButtonState) {
        if let Some(tell) = TELL.get() {
            tell(state);
        }
    }

    unsafe extern "system" fn on_message(
        cover: HWND,
        message: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        // SAFETY: Windows calls this with a live window, and every pointer below is to a local.
        unsafe {
            match message {
                WM_NCHITTEST => {
                    // The very top edge still resizes the window, as over the rest of the bar.
                    let mut area: RECT = std::mem::zeroed();
                    GetWindowRect(cover, &raw mut area);
                    let y = i32::from((lparam >> 16) as i16);
                    if IsZoomed(GetParent(cover)) == 0
                        && y < area.top + GetSystemMetrics(SM_CYFRAME)
                    {
                        HTTRANSPARENT as LRESULT
                    } else {
                        HTMAXBUTTON as LRESULT
                    }
                }
                WM_NCMOUSEMOVE => {
                    if !IS_OVER.swap(true, Relaxed) {
                        let mut track = TRACKMOUSEEVENT {
                            cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                            dwFlags: TME_LEAVE | TME_NONCLIENT,
                            hwndTrack: cover,
                            dwHoverTime: 0,
                        };
                        TrackMouseEvent(&raw mut track);
                        tell(ButtonState::Hover);
                    }
                    0
                }
                WM_NCMOUSELEAVE => {
                    IS_OVER.store(false, Relaxed);
                    IS_DOWN.store(false, Relaxed);
                    tell(ButtonState::Idle);
                    0
                }
                WM_NCLBUTTONDOWN | WM_NCLBUTTONDBLCLK => {
                    IS_DOWN.store(true, Relaxed);
                    tell(ButtonState::Down);
                    0
                }
                WM_NCLBUTTONUP => {
                    if IS_DOWN.swap(false, Relaxed) {
                        tell(ButtonState::Hover);
                        let owner = GetParent(cover);
                        let command = if IsZoomed(owner) == 0 {
                            SC_MAXIMIZE
                        } else {
                            SC_RESTORE
                        };
                        PostMessageW(owner, WM_SYSCOMMAND, command as WPARAM, 0);
                    }
                    0
                }
                WM_ERASEBKGND => 1,
                WM_PAINT => {
                    ValidateRect(cover, ptr::null());
                    0
                }
                _ => DefWindowProcW(cover, message, wparam, lparam),
            }
        }
    }
}
