//! Signing in on the organisation's own page before IKE version 2 begins. The gateway then knows
//! this attempt by a number, and the browser brings back what proves it.

use super::super::{
    ANSWER,
    crypto::random,
    failed,
    gateway::{Gateway, Return, encode},
    no_answer,
};
use crate::{
    application::ports::{SignIn, VpnObserver},
    domain::secret::Secret,
    error::{AppError, AppResult, ErrorCode},
};
use regex::Regex;

const LIMIT: usize = 256 * 1024;

pub(super) async fn sign_in(gateway: &Gateway, observer: &dyn VpnObserver) -> AppResult<SignIn> {
    let back = Return::listen().await?;
    let number: String = random::<16>()
        .iter()
        .map(|byte| format!("{byte:02X}"))
        .collect();
    let mut http = gateway.connect(observer).await?;
    let form = encode(&[("UID", &number), ("REDIRECT_PORT", "8020")]);
    let headers = [("Content-Type", "application/x-www-form-urlencoded")];
    let exchange = async {
        http.send("POST", "/saml_login?", &headers, Some(form.as_bytes()))
            .await?;
        http.answer(LIMIT).await
    };
    let answer = tokio::time::timeout(ANSWER * 3, exchange)
        .await
        .map_err(|_| no_answer())?
        .map_err(|_| no_answer())?;
    let moved = answer.headers.iter().find(|(name, _)| name == "location");
    let page = moved
        .map(|(_, url)| url.clone())
        .or_else(|| page(&answer.text()))
        .and_then(|url| whole(&url, &gateway.authority()))
        .ok_or_else(|| failed("no sign-in page on the SSO port"))?;
    observer.browser(&page)?;
    let query = back.query("tokenid").await?;
    let token = query.into_iter().find(|(name, _)| name == "tokenid");
    let token = token
        .map(|(_, token)| token)
        .filter(|token| !token.is_empty());
    Ok(SignIn {
        username: number,
        password: Secret::new(token.ok_or_else(|| {
            AppError::new(
                ErrorCode::VpnRefused,
                "The organisation's page didn't let the user in.",
            )
        })?),
    })
}

/// Where the gateway's answer sends a browser.
fn page(html: &str) -> Option<String> {
    let script = Regex::new(r#"location(?:\.href)?\s*=\s*["']([^"']+)["']"#).ok()?;
    Some(script.captures(html)?[1].replace("&amp;", "&"))
}

/// The browser must not be made to open anything but a web page.
fn whole(url: &str, authority: &str) -> Option<String> {
    let url = match url.strip_prefix('/') {
        Some(path) if !path.starts_with('/') => format!("https://{authority}/{path}"),
        _ => url.to_owned(),
    };
    let is_clean = url.chars().all(|c| c.is_ascii_graphic());
    (url.starts_with("https://") && is_clean).then_some(url)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pages_to_sign_in_on() {
        let html = "<script>window.location=\"/saml?id=1&amp;x=2\";</script>";
        let url = whole(&page(html).unwrap(), "vpn.example.com:10443");
        assert_eq!(
            url.as_deref(),
            Some("https://vpn.example.com:10443/saml?id=1&x=2")
        );
        let full = page("top.location.href = 'https://login.example.com/x'").unwrap();
        assert_eq!(
            whole(&full, "a").as_deref(),
            Some("https://login.example.com/x")
        );
        for bad in [
            "http://login.example.com",
            "file:///etc/passwd",
            "//x",
            "https://a b",
            "calc.exe",
        ] {
            assert_eq!(whole(bad, "a"), None, "{bad}");
        }
        assert_eq!(page("<h1>It works</h1>"), None);
    }
}
