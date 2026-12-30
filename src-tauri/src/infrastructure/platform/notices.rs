//! Notifications of the operating system, through its own service.

use crate::application::ports::DesktopNotices;

type Open = Box<dyn Fn() + Send + Sync>;

pub struct SystemNotices {
    /// How the system knows the app, unless it was installed as a package.
    pub app_id: String,
    pub is_away: Box<dyn Fn() -> bool + Send + Sync>,
    /// Puts the window in front.
    pub come_forward: std::sync::Arc<dyn Fn() + Send + Sync>,
}

impl DesktopNotices for SystemNotices {
    fn is_away(&self) -> bool {
        (self.is_away)()
    }

    fn show(&self, title: &str, detail: &str, open: Open) {
        let forward = self.come_forward.clone();
        let pressed: Open = Box::new(move || {
            forward();
            open();
        });
        if let Err(error) = system::show(&self.app_id, title, detail, pressed) {
            // Turned off in the system's settings, or a desktop without such a service.
            tracing::warn!(%error, "a notification could not be shown");
        }
    }
}

#[cfg(windows)]
mod system {
    use super::Open;
    use crate::infrastructure::platform::package;
    use std::sync::Mutex;
    use windows::{
        Data::Xml::Dom::XmlDocument,
        Foundation::TypedEventHandler,
        UI::Notifications::{ToastNotification, ToastNotificationManager, ToastTemplateType},
        core::{HSTRING, IInspectable, Result},
    };

    /// Windows calls back only while the notification is still held here.
    static SHOWN: Mutex<Vec<ToastNotification>> = Mutex::new(Vec::new());
    const MOST_HELD: usize = 20;

    pub fn show(app_id: &str, title: &str, detail: &str, open: Open) -> Result<()> {
        // The nodes take plain text, so a name can't become markup.
        let xml: XmlDocument =
            ToastNotificationManager::GetTemplateContent(ToastTemplateType::ToastText02)?;
        let lines = xml.GetElementsByTagName(&HSTRING::from("text"))?;
        for (index, text) in [title, detail].into_iter().enumerate() {
            let node = xml.CreateTextNode(&HSTRING::from(text))?;
            lines.Item(index as u32)?.AppendChild(&node)?;
        }
        let toast = ToastNotification::CreateToastNotification(&xml)?;
        toast.Activated(&TypedEventHandler::<ToastNotification, IInspectable>::new(
            move |_, _| {
                open();
                Ok(())
            },
        ))?;
        let notifier = if package::is_packaged() {
            ToastNotificationManager::CreateToastNotifier()?
        } else {
            ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(app_id))?
        };
        notifier.Show(&toast)?;
        let mut shown = SHOWN
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if shown.len() >= MOST_HELD {
            shown.remove(0);
        }
        shown.push(toast);
        Ok(())
    }
}

#[cfg(not(windows))]
mod system {
    use super::Open;
    use notify_rust::Notification;

    #[derive(Debug, thiserror::Error)]
    pub enum Never {}

    /// The service may take its time, and on Linux the same connection waits for the press.
    pub fn show(_app_id: &str, title: &str, detail: &str, open: Open) -> Result<(), Never> {
        let mut notice = Notification::new();
        notice.appname("Nex Remote").summary(title);
        #[cfg(target_os = "linux")]
        notice.body(&plain(detail)).action("default", "Nex Remote");
        #[cfg(not(target_os = "linux"))]
        notice.body(detail);
        std::thread::spawn(move || match notice.show() {
            #[cfg(target_os = "linux")]
            Ok(shown) => shown.wait_for_action(|action| {
                if action == "default" {
                    open();
                }
            }),
            // macOS brings the app forward by itself.
            #[cfg(not(target_os = "linux"))]
            Ok(_) => drop(open),
            Err(error) => tracing::warn!(%error, "a notification could not be shown"),
        });
        Ok(())
    }

    /// The body may hold markup on Linux.
    #[cfg(target_os = "linux")]
    fn plain(text: &str) -> String {
        text.replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;")
    }
}
