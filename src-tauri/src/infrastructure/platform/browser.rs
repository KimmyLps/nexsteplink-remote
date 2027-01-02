//! The user's own web browser.

use crate::{
    application::ports::{BrowserWindows, WebBrowser, WindowRequest},
    domain::destination::BrowserKind,
    error::{AppError, AppResult, ErrorCode},
};
use async_trait::async_trait;
use futures_util::future::BoxFuture;
use std::{
    ffi::OsString,
    path::{Path, PathBuf},
    process::{Command, Stdio},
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

/// Windows that keep to themselves: another folder for sign-ins, and a proxy of this app that
/// everything goes through.
pub struct OwnWindows {
    /// One folder inside for every profile, and one in that for each browser.
    folder: PathBuf,
}

impl OwnWindows {
    pub fn new(data_dir: &Path) -> Self {
        Self {
            folder: data_dir.join("browser"),
        }
    }

    fn start(&self, request: &WindowRequest) -> std::io::Result<Option<std::process::Child>> {
        let found = match request.browser {
            Some(kind) => program(kind).map(|path| (kind, path)),
            None => BrowserKind::ALL
                .into_iter()
                .find_map(|kind| program(kind).map(|path| (kind, path))),
        };
        let Some((kind, path)) = found else {
            return Ok(None);
        };
        let profile = self.folder.join(&request.profile).join(kind.slug());
        std::fs::create_dir_all(&profile)?;
        // A packaged app may be shown another folder than the one that is really written to.
        let profile = plain(profile.canonicalize()?);
        if kind == BrowserKind::Firefox {
            std::fs::write(profile.join("user.js"), preferences(request.proxy_port))?;
        }
        let child = Command::new(path)
            .args(arguments(kind, &profile, request))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()?;
        Ok(Some(child))
    }
}

#[async_trait]
impl BrowserWindows for OwnWindows {
    fn installed(&self) -> Vec<BrowserKind> {
        let all = BrowserKind::ALL.into_iter();
        all.filter(|kind| program(*kind).is_some()).collect()
    }

    fn open(&self, request: &WindowRequest) -> AppResult<BoxFuture<'static, ()>> {
        let missing = |text| AppError::new(ErrorCode::BrowserMissing, text);
        let started = self.start(request).map_err(|error| {
            tracing::warn!(kind = ?error.kind(), "the browser did not start");
            missing("The browser could not be opened.")
        })?;
        let mut child = started.ok_or_else(|| missing("That browser isn't on this computer."))?;
        let (closed, wait) = tokio::sync::oneshot::channel();
        std::thread::spawn(move || {
            let _ = child.wait();
            let _ = closed.send(());
        });
        Ok(Box::pin(async move {
            let _ = wait.await;
        }))
    }

    async fn keep_only(&self, profiles: Vec<String>) {
        let folder = self.folder.clone();
        let _ = tokio::task::spawn_blocking(move || {
            for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
                let name = entry.file_name();
                // Everything in here was made by this app, one folder for the id of each VPN.
                let is_ours = uuid::Uuid::parse_str(&name.to_string_lossy()).is_ok();
                if is_ours && !profiles.iter().any(|profile| name == profile.as_str()) {
                    let _ = std::fs::remove_dir_all(entry.path());
                }
            }
        })
        .await;
    }
}

/// Browsers don't all take the long form that Windows gives.
fn plain(path: PathBuf) -> PathBuf {
    let text = path.to_string_lossy();
    match text.strip_prefix(r"\\?\") {
        Some(short) if !short.starts_with("UNC") => PathBuf::from(short),
        _ => path,
    }
}

fn arguments(kind: BrowserKind, profile: &Path, request: &WindowRequest) -> Vec<OsString> {
    if kind == BrowserKind::Firefox {
        let mut all: Vec<OsString> = vec!["-profile".into(), profile.into()];
        if cfg!(windows) {
            // Or its first process ends at once.
            all.push("-wait-for-browser".into());
        }
        all.extend(["-new-window".into(), (&request.url).into()]);
        return all;
    }
    let mut folder = OsString::from("--user-data-dir=");
    folder.push(profile);
    vec![
        folder,
        // Names are looked up by the proxy, so they don't reach this computer's name servers.
        format!("--proxy-server=socks5://127.0.0.1:{}", request.proxy_port).into(),
        "--no-first-run".into(),
        "--no-default-browser-check".into(),
        // Once its windows are closed, nothing of it keeps running.
        "--disable-background-mode".into(),
        "--new-window".into(),
        (&request.url).into(),
    ]
}

/// Firefox takes its proxy from the profile, and reads this each time it starts.
fn preferences(proxy_port: u16) -> String {
    format!(
        r#"// Written by Nex Remote. This profile goes through one of its VPNs.
user_pref("network.proxy.type", 1);
user_pref("network.proxy.socks", "127.0.0.1");
user_pref("network.proxy.socks_port", {proxy_port});
user_pref("network.proxy.socks_version", 5);
user_pref("network.proxy.socks_remote_dns", true);
user_pref("network.proxy.socks5_remote_dns", true);
user_pref("network.proxy.http", "");
user_pref("network.proxy.ssl", "");
user_pref("network.proxy.no_proxies_on", "");
user_pref("network.proxy.failover_direct", false);
user_pref("network.trr.mode", 5);
user_pref("security.enterprise_roots.enabled", true);
user_pref("browser.shell.checkDefaultBrowser", false);
user_pref("browser.aboutwelcome.enabled", false);
"#
    )
}

fn program(kind: BrowserKind) -> Option<PathBuf> {
    programs(kind).into_iter().find(|path| path.is_file())
}

/// Where a browser can be, the likeliest first.
#[cfg(windows)]
fn programs(kind: BrowserKind) -> Vec<PathBuf> {
    let (place, name) = match kind {
        BrowserKind::Edge => (r"Microsoft\Edge\Application", "msedge.exe"),
        BrowserKind::Chrome => (r"Google\Chrome\Application", "chrome.exe"),
        BrowserKind::Brave => (r"BraveSoftware\Brave-Browser\Application", "brave.exe"),
        BrowserKind::Vivaldi => (r"Vivaldi\Application", "vivaldi.exe"),
        BrowserKind::Opera => (r"Opera", "opera.exe"),
        BrowserKind::OperaGx => (r"Opera GX", "opera.exe"),
        BrowserKind::Firefox => (r"Mozilla Firefox", "firefox.exe"),
        BrowserKind::Chromium => (r"Chromium\Application", "chrome.exe"),
    };
    let folders = ["ProgramFiles", "ProgramFiles(x86)", "LOCALAPPDATA"];
    let folders = folders.into_iter().filter_map(std::env::var_os);
    let mut all: Vec<_> = folders
        .flat_map(|one| {
            let one = PathBuf::from(one);
            [one.join("Programs").join(place), one.join(place)]
        })
        .map(|folder| folder.join(name))
        .collect();
    // Installed on another drive. Programs that share a file name can't be told apart there.
    let is_only = !matches!(
        kind,
        BrowserKind::Opera | BrowserKind::OperaGx | BrowserKind::Chromium
    );
    if is_only {
        all.extend(registered(name));
    }
    all
}

/// Where Windows has written down that a program is.
#[cfg(windows)]
fn registered(name: &str) -> Vec<PathBuf> {
    use std::{os::windows::ffi::OsStringExt, ptr};
    use windows_sys::Win32::System::Registry::{
        HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RegGetValueW,
    };
    let key = format!(r"SOFTWARE\Microsoft\Windows\CurrentVersion\App Paths\{name}");
    let key: Vec<u16> = key.encode_utf16().chain([0]).collect();
    let read = |root| {
        let mut text = [0_u16; 1024];
        let mut bytes = size_of_val(&text) as u32;
        // SAFETY: `key` ends with a zero, and `bytes` is the size of `text`. Both live through
        // the call.
        let result = unsafe {
            RegGetValueW(
                root,
                key.as_ptr(),
                ptr::null(),
                RRF_RT_REG_SZ,
                ptr::null_mut(),
                text.as_mut_ptr().cast(),
                &mut bytes,
            )
        };
        let end = text.iter().position(|unit| *unit == 0)?;
        let path = OsString::from_wide(&text[..end]);
        let path = path.to_string_lossy();
        (result == 0).then(|| PathBuf::from(path.trim_matches('"')))
    };
    let roots = [HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE];
    roots.into_iter().filter_map(read).collect()
}

#[cfg(target_os = "macos")]
fn programs(kind: BrowserKind) -> Vec<PathBuf> {
    let place = match kind {
        BrowserKind::Edge => "Microsoft Edge.app/Contents/MacOS/Microsoft Edge",
        BrowserKind::Chrome => "Google Chrome.app/Contents/MacOS/Google Chrome",
        BrowserKind::Brave => "Brave Browser.app/Contents/MacOS/Brave Browser",
        BrowserKind::Vivaldi => "Vivaldi.app/Contents/MacOS/Vivaldi",
        BrowserKind::Opera => "Opera.app/Contents/MacOS/Opera",
        BrowserKind::OperaGx => "Opera GX.app/Contents/MacOS/Opera",
        BrowserKind::Firefox => "Firefox.app/Contents/MacOS/firefox",
        BrowserKind::Chromium => "Chromium.app/Contents/MacOS/Chromium",
    };
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let folders = [Some(PathBuf::from("/")), home];
    let folders = folders.into_iter().flatten();
    folders
        .map(|folder| folder.join("Applications").join(place))
        .collect()
}

#[cfg(not(any(windows, target_os = "macos")))]
fn programs(kind: BrowserKind) -> Vec<PathBuf> {
    let names: &[&str] = match kind {
        BrowserKind::Edge => &["microsoft-edge", "microsoft-edge-stable"],
        BrowserKind::Chrome => &["google-chrome", "google-chrome-stable"],
        BrowserKind::Brave => &["brave-browser", "brave-browser-stable", "brave"],
        BrowserKind::Vivaldi => &["vivaldi", "vivaldi-stable"],
        BrowserKind::Opera => &["opera"],
        BrowserKind::OperaGx => &["opera-gx"],
        BrowserKind::Firefox => &["firefox", "firefox-esr"],
        BrowserKind::Chromium => &["chromium", "chromium-browser"],
    };
    let path = std::env::var_os("PATH").unwrap_or_default();
    let folders: Vec<_> = std::env::split_paths(&path)
        .filter(|folder| folder.is_absolute())
        .collect();
    let at = |name| folders.iter().map(move |folder| folder.join(name));
    names.iter().flat_map(at).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request() -> WindowRequest {
        WindowRequest {
            browser: None,
            profile: "a1".into(),
            proxy_port: 28100,
            url: "https://rancher.example.com/?a=1&b=2".into(),
        }
    }

    #[test]
    fn a_window_keeps_to_itself() {
        let request = request();
        for kind in BrowserKind::ALL {
            let arguments = arguments(kind, Path::new("/data/a1"), &request);
            let text: Vec<_> = arguments.iter().map(|one| one.to_string_lossy()).collect();
            // The page comes last, in one piece.
            assert_eq!(text.last().unwrap(), &request.url);
            if kind == BrowserKind::Firefox {
                assert_eq!(text[..2], ["-profile", "/data/a1"]);
            } else {
                assert_eq!(text[0], "--user-data-dir=/data/a1");
                assert!(text.contains(&"--proxy-server=socks5://127.0.0.1:28100".into()));
            }
        }
        let preferences = preferences(28100);
        assert!(preferences.contains(r#""network.proxy.socks_port", 28100)"#));
        assert!(preferences.contains(r#""network.proxy.failover_direct", false)"#));
    }

    #[test]
    fn long_paths_of_windows_are_made_plain() {
        let plain = |path: &str| super::plain(path.into()).to_string_lossy().into_owned();
        assert_eq!(plain(r"\\?\C:\data\a1"), r"C:\data\a1");
        assert_eq!(plain(r"\\?\UNC\home\a1"), r"\\?\UNC\home\a1");
        assert_eq!(plain("/data/a1"), "/data/a1");
    }

    #[tokio::test]
    async fn only_profiles_of_vpns_that_are_gone_are_deleted() {
        let dir = tempfile::tempdir().unwrap();
        let windows = OwnWindows::new(dir.path());
        let (kept, gone) = (uuid::Uuid::new_v4(), uuid::Uuid::new_v4());
        let at = |name: String| dir.path().join("browser").join(name);
        for name in [kept.to_string(), gone.to_string(), "other".into()] {
            std::fs::create_dir_all(at(name)).unwrap();
        }
        windows.keep_only(vec![kept.to_string()]).await;
        assert!(at(kept.to_string()).exists() && at("other".into()).exists());
        assert!(!at(gone.to_string()).exists());
    }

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
