//! The user's own web browser.

use crate::{
    application::ports::WebBrowser,
    error::{AppError, AppResult, ErrorCode},
};

pub struct SystemBrowser;

impl WebBrowser for SystemBrowser {
    fn open(&self, url: &str) -> AppResult<()> {
        // The address comes from a gateway, and this hands it to another program.
        let is_plain = |c: char| c.is_ascii_graphic() && !matches!(c, '"' | '\'' | '`' | '\\');
        if !url.starts_with("https://") || !url.chars().all(is_plain) {
            return Err(AppError::new(
                ErrorCode::VpnFailed,
                "The gateway's sign-in page isn't one that can be opened safely.",
            ));
        }
        if open(url) {
            return Ok(());
        }
        tracing::warn!("no web browser could be opened");
        Err(AppError::new(
            ErrorCode::VpnFailed,
            "Your web browser could not be opened.",
        ))
    }
}

#[cfg(windows)]
fn open(url: &str) -> bool {
    use std::ptr;
    use windows_sys::Win32::UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_SHOWNORMAL};
    let page: Vec<u16> = url.encode_utf16().chain([0]).collect();
    // SAFETY: `page` ends with a zero and lives through the call. The others may be null.
    let result = unsafe {
        ShellExecuteW(
            ptr::null_mut(),
            ptr::null(),
            page.as_ptr(),
            ptr::null(),
            ptr::null(),
            SW_SHOWNORMAL,
        )
    };
    // Windows documents values up to 32 as errors.
    result as usize > 32
}

#[cfg(not(windows))]
fn open(url: &str) -> bool {
    use std::process::{Command, Stdio};
    let program = if cfg!(target_os = "macos") {
        "open"
    } else {
        "xdg-open"
    };
    let started = Command::new(program)
        .arg(url)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
    match started {
        Ok(mut child) => {
            std::thread::spawn(move || child.wait());
            true
        }
        Err(_) => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_plain_pages_are_opened() {
        for url in [
            "http://vpn.example.com/",
            "file:///etc/passwd",
            "https://vpn.example.com/\" & calc",
            "--help",
        ] {
            assert!(SystemBrowser.open(url).is_err(), "{url}");
        }
    }
}
