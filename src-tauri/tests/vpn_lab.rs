//! Connects to real VPN gateways. They need root and packages that most machines don't have, so
//! these tests only run when asked for:
//!
//! ```text
//! sudo tests/vpn-lab/up.sh
//! cargo test --test vpn_lab -- --ignored
//! ```

use async_trait::async_trait;
use nex_remote_lib::{
    application::ports::*,
    domain::{ids::VpnId, rancher::CertificateTrust, secret::Secret, vpn::*},
    error::{AppError, AppResult, ErrorCode},
    infrastructure::vpn::VpnClient,
};
use sha2::{Digest, Sha256};
use std::{
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

const BEHIND: (&str, u16) = ("10.10.0.10", 7000);

#[derive(Default)]
struct User {
    /// Kim when empty.
    name: &'static str,
    passwords: Vec<&'static str>,
    codes: Vec<&'static str>,
    log: Mutex<Vec<String>>,
}

impl User {
    fn say(&self, what: impl Into<String>) -> usize {
        let mut log = self.log.lock().unwrap();
        let what = what.into();
        let times = log.iter().filter(|line| **line == what).count();
        log.push(what);
        times
    }

    fn heard(&self, what: &str) -> usize {
        self.log
            .lock()
            .unwrap()
            .iter()
            .filter(|line| line.starts_with(what))
            .count()
    }
}

#[async_trait]
impl VpnObserver for User {
    fn step(&self, step: VpnStep) {
        self.say(format!("step {step:?}"));
    }

    fn note(&self, line: String) {
        println!("{line}");
        self.say(format!("note {line}"));
    }

    async fn certificate(&self, certificate: UnknownCertificate) -> AppResult<CertificateTrust> {
        self.say("certificate");
        Ok(certificate.trust)
    }

    async fn sign_in(&self, refused: bool) -> AppResult<SignIn> {
        let times = self.say("password");
        self.say(format!("password refused {refused}"));
        let password = self.passwords.get(times).ok_or_else(AppError::cancelled)?;
        Ok(SignIn {
            username: if self.name.is_empty() {
                "kim"
            } else {
                self.name
            }
            .into(),
            password: Secret::new((*password).into()),
        })
    }

    async fn code(&self, refused: bool, prompt: Option<String>) -> AppResult<Secret> {
        let times = self.say("code");
        self.say(format!("code refused {refused}"));
        self.say(format!("prompt {prompt:?}"));
        let code = self.codes.get(times).ok_or_else(AppError::cancelled)?;
        Ok(Secret::new((*code).into()))
    }

    #[allow(clippy::zombie_processes)]
    fn browser(&self, url: &str) -> AppResult<()> {
        self.say("browser");
        let url = url.to_owned();
        // Stands in for the user's browser, which follows redirects.
        std::process::Command::new("curl")
            .args([
                "-skL",
                "-o",
                "/dev/null",
                "--noproxy",
                "203.0.113.6,203.0.113.14,127.0.0.1",
                &url,
            ])
            .spawn()
            .unwrap();
        Ok(())
    }
}

fn lab(file: &str) -> String {
    let lab = std::env::var("LAB").unwrap_or_else(|_| "/tmp/vpn-lab".into());
    std::fs::read_to_string(format!("{lab}/{file}")).expect("run tests/vpn-lab/up.sh first")
}

fn from_file(kind: VpnKind, text: String) -> VpnRequest {
    let VpnProfile {
        gateway,
        port,
        auth,
        summary,
    } = read_profile(kind, &text).unwrap();
    VpnRequest {
        vpn: Vpn {
            id: VpnId::new(),
            content: VpnInput {
                name: "Lab".into(),
                kind,
                gateway,
                port,
                auth,
                username: None,
                joins_code: false,
                starts_with_app: false,
                ike: None,
            },
            summary,
            key_ref: None,
            password_ref: None,
            trust: None,
        },
        key: Some(Secret::new(text)),
    }
}

async fn ask(link: &dyn VpnLink, order: &str) -> String {
    let mut stream = link.open(BEHIND.0, BEHIND.1).await.unwrap();
    stream
        .write_all(format!("{order}\n").as_bytes())
        .await
        .unwrap();
    let mut answer = String::new();
    stream.read_to_string(&mut answer).await.unwrap();
    answer
}

/// Who is there, then data down and up, and both at once.
async fn use_it(link: &dyn VpnLink, office: &str) {
    assert_eq!(ask(link, "who").await.trim(), office);
    let size = 20_000_000;
    let down = async {
        let started = Instant::now();
        assert_eq!(ask(link, &format!("down {size}")).await.len(), size);
        started.elapsed()
    };
    let up = async {
        let started = Instant::now();
        let mut stream = link.open(BEHIND.0, BEHIND.1).await.unwrap();
        let data = vec![b'y'; size];
        stream
            .write_all(format!("up {size}\n").as_bytes())
            .await
            .unwrap();
        stream.write_all(&data).await.unwrap();
        let mut answer = String::new();
        stream.read_to_string(&mut answer).await.unwrap();
        let expected: String = Sha256::digest(&data)
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        assert_eq!(answer.trim(), expected);
        started.elapsed()
    };
    let whole = tokio::time::timeout(Duration::from_secs(40), async { tokio::join!(down, up) });
    let (down, up) = whole.await.expect("the data stalled");
    println!("{office}: {size} bytes down in {down:?}, up in {up:?}");
}

async fn connect(request: VpnRequest, user: &Arc<User>) -> AppResult<Arc<dyn VpnLink>> {
    VpnClient.connect(request, user.clone()).await
}

#[tokio::test(flavor = "multi_thread")]
#[ignore]
async fn wireguard() {
    let user = Arc::new(User::default());
    let link = connect(from_file(VpnKind::Wireguard, lab("wg.conf")), &user)
        .await
        .unwrap();
    use_it(&*link, "wg").await;
    let refused = link.open("10.10.0.10", 1).await.err().unwrap();
    println!("{refused:?}");
    assert!(link.open("10.20.0.1", 1).await.is_err());

    // A connection that is open carries on after the gateway is reached again.
    let mut stream = link.open(BEHIND.0, BEHIND.1).await.unwrap();
    link.resume(user.clone()).await.unwrap();
    stream.write_all(b"who\n").await.unwrap();
    let mut answer = String::new();
    stream.read_to_string(&mut answer).await.unwrap();
    assert_eq!(answer.trim(), "wg");
    let mut open = link.open(BEHIND.0, BEHIND.1).await.unwrap();
    link.close().await;
    let heard = tokio::time::timeout(Duration::from_secs(2), open.read_u8()).await;
    assert!(heard.unwrap().is_err());

    let wrong = lab("wg.conf").replace(&lab("wgp").trim()[..10], "AAAAAAAAAA");
    let error = connect(from_file(VpnKind::Wireguard, wrong), &user).await;
    println!("{:?}", error.err().unwrap());
}

#[tokio::test(flavor = "multi_thread")]
#[ignore]
async fn openvpn() {
    let user = Arc::new(User {
        passwords: vec!["wrong", "good", "good", "good"],
        ..User::default()
    });
    let file = lab("ovpn-new.ovpn");
    let link = connect(from_file(VpnKind::Openvpn, file.clone()), &user).await;
    let link = link.unwrap();
    assert_eq!(user.heard("password refused true"), 1);
    println!("{:?}", link.summary());
    use_it(&*link, "ovpn").await;

    // The gateway changes the keys every few seconds.
    let mut stream = link.open(BEHIND.0, BEHIND.1).await.unwrap();
    tokio::select! {
        () = link.lost() => panic!("new keys ended the connection"),
        () = tokio::time::sleep(Duration::from_secs(40)) => {}
    }
    use_it(&*link, "ovpn").await;
    // The gateway's own token does for the password.
    link.resume(user.clone()).await.unwrap();
    println!("{:?}", link.summary());
    // This gateway gives another address each time, so what was open has to end.
    assert!(stream.write_all(b"who\n").await.is_err());
    assert_eq!(ask(&*link, "who").await.trim(), "ovpn");
    link.close().await;

    let other = file.replace("remote-cert-tls server", "verify-x509-name somebody name");
    let error = connect(from_file(VpnKind::Openvpn, other), &user).await;
    assert_eq!(error.err().unwrap().code, ErrorCode::VpnCertificateName);
}

/// The whole subject of the gateway's certificate is in the file, which says nothing about codes.
#[tokio::test(flavor = "multi_thread")]
#[ignore]
async fn openvpn_from_a_router() {
    let file = lab("ovpn-router.ovpn");
    let sign_in = async |file: &str, auth, passwords, codes| {
        let user = Arc::new(User {
            passwords,
            codes,
            ..User::default()
        });
        let mut request = from_file(VpnKind::Openvpn, file.to_owned());
        assert_eq!(request.vpn.content.auth, VpnAuth::Password);
        request.vpn.content.auth = auth;
        (connect(request, &user).await, user)
    };
    // The code is asked for on its own, again after a wrong one.
    let passwords = vec!["good", "good"];
    let codes = vec!["654321", "123456"];
    let (link, user) = sign_in(&file, VpnAuth::Code, passwords, codes).await;
    let link = link.unwrap();
    assert_eq!(user.heard("prompt None"), 2);
    assert_eq!(user.heard("code refused true"), 1);
    use_it(&*link, "ovpn").await;
    link.close().await;
    // Typed the way other programs want it.
    let (link, _) = sign_in(&file, VpnAuth::Password, vec!["good123456"], vec![]).await;
    link.unwrap().close().await;

    for (from, to, code) in [
        (
            "CN=Cert-server",
            "CN=Cert-other",
            ErrorCode::VpnCertificateName,
        ),
        ("Example City", "Other City", ErrorCode::VpnCertificateName),
        (
            &*lab("router-ca.pem"),
            &*lab("ca.pem"),
            ErrorCode::VpnCertificateIssuer,
        ),
    ] {
        let other = file.replace(from.trim(), to.trim());
        assert_ne!(other, file);
        let (link, user) = sign_in(&other, VpnAuth::Password, vec!["good123456"], vec![]).await;
        assert_eq!(link.err().unwrap().code, code);
        // The password stays here.
        assert_eq!(user.heard("password"), 0);
    }
}

/// Nothing in the file tells this gateway from another user with a certificate of the same issuer.
#[tokio::test(flavor = "multi_thread")]
#[ignore]
async fn openvpn_asks_who_it_talks_to() {
    let file = lab("ovpn-doubtful.ovpn");
    let user = Arc::new(User {
        passwords: vec!["good", "good"],
        ..User::default()
    });
    let link = connect(from_file(VpnKind::Openvpn, file.clone()), &user).await;
    let link = link.unwrap();
    assert_eq!(user.heard("certificate"), 1);
    assert_eq!(*user.log.lock().unwrap().last().unwrap(), "step GetAddress");
    use_it(&*link, "ovpn").await;
    // What was accepted holds for the next time.
    link.resume(user.clone()).await.unwrap();
    use_it(&*link, "ovpn").await;
    link.close().await;
    assert_eq!(user.heard("certificate"), 1);

    let file = format!("{file}\nremote-cert-tls server\n");
    let error = connect(from_file(VpnKind::Openvpn, file), &user).await;
    assert_eq!(error.err().unwrap().code, ErrorCode::VpnCertificatePurpose);
}

#[tokio::test(flavor = "multi_thread")]
#[ignore]
async fn openvpn_with_old_settings() {
    let user = Arc::new(User::default());
    let link = connect(from_file(VpnKind::Openvpn, lab("ovpn-old.ovpn")), &user).await;
    let link = link.unwrap();
    use_it(&*link, "ovpn").await;
    link.close().await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore]
async fn openvpn_asks_for_more() {
    let sign_in = async |more: &str, passwords, codes| {
        let user = Arc::new(User {
            passwords,
            codes,
            ..User::default()
        });
        let file = lab("ovpn-v2.ovpn").replace("auth-user-pass", more);
        let link = connect(from_file(VpnKind::Openvpn, file), &user).await;
        assert_eq!(ask(&*link.unwrap(), "who").await.trim(), "ovpn");
        user
    };
    sign_in("auth-user-pass", vec!["good"], vec![]).await;
    let both = "auth-user-pass\nstatic-challenge \"Code?\" 1";
    let user = sign_in(both, vec!["good", "good"], vec!["123456"]).await;
    assert_eq!(user.heard("prompt Some(\"Code?\")"), 1);
    let user = sign_in("auth-user-pass", vec!["ask"], vec!["123456"]).await;
    assert_eq!(user.heard("prompt Some(\"Enter your PIN\")"), 1);
    let user = sign_in("auth-user-pass", vec!["page"], vec![]).await;
    assert_eq!(user.heard("browser"), 1);
}

fn forti(kind: VpnKind, gateway: &str, port: u16, auth: VpnAuth) -> VpnRequest {
    VpnRequest {
        vpn: Vpn {
            id: VpnId::new(),
            content: VpnInput {
                name: "Lab".into(),
                kind,
                gateway: gateway.into(),
                port,
                auth,
                username: Some("kim".into()),
                joins_code: false,
                starts_with_app: false,
                ike: None,
            },
            summary: VpnSummary::default(),
            key_ref: None,
            password_ref: None,
            trust: None,
        },
        key: None,
    }
}

const SSL: &str = "203.0.113.14";

fn tell_ssl(what: &str) -> String {
    let url = format!("https://{SSL}:10443/lab/{what}");
    let output = std::process::Command::new("curl")
        .args(["-sk", "--noproxy", SSL, &url])
        .output();
    String::from_utf8(output.unwrap().stdout).unwrap()
}

#[tokio::test(flavor = "multi_thread")]
#[ignore]
async fn fortigate_ssl_vpn() {
    let user = Arc::new(User {
        passwords: vec!["wrong", "good & well", "good & well"],
        codes: vec!["000000", "123456", "123456"],
        ..User::default()
    });
    let request = forti(VpnKind::FortiSsl, SSL, 10443, VpnAuth::Code);
    let link = connect(request, &user).await.unwrap();
    println!("{:?}", link.summary());
    assert_eq!(
        (user.heard("certificate"), user.heard("password refused")),
        (1, 2)
    );
    assert_eq!(user.heard("prompt Some(\"Enter code\")"), 2);
    use_it(&*link, "ssl").await;

    // The gateway still knows the user after a short drop, so nothing is asked.
    let mut stream = link.open(BEHIND.0, BEHIND.1).await.unwrap();
    assert_eq!(tell_ssl("cut"), "1");
    link.lost().await;
    link.resume(user.clone()).await.unwrap();
    assert_eq!(user.heard("password refused"), 2);
    stream.write_all(b"who\n").await.unwrap();
    let mut answer = String::new();
    stream.read_to_string(&mut answer).await.unwrap();
    assert_eq!(answer.trim(), "ssl");

    tell_ssl("forget");
    link.lost().await;
    link.resume(user.clone()).await.unwrap();
    assert_eq!(
        (user.heard("password refused"), user.heard("certificate")),
        (3, 1)
    );
    use_it(&*link, "ssl").await;
    link.close().await;
    assert_eq!(tell_ssl("cut"), "0", "the sign-in was left behind");

    let user = Arc::new(User::default());
    let request = forti(VpnKind::FortiSsl, SSL, 10443, VpnAuth::Sso);
    let link = connect(request, &user).await.unwrap();
    assert_eq!(user.heard("browser"), 1);
    assert_eq!(ask(&*link, "who").await.trim(), "ssl");
    link.close().await;
}

const IPSEC: &str = "203.0.113.10";

fn ipsec(ike: IkeSettings, key: &str) -> VpnRequest {
    let mut request = forti(VpnKind::FortiIpsec, IPSEC, 500, VpnAuth::Password);
    request.vpn.content.ike = Some(ike);
    request.key = Some(Secret::new(key.into()));
    request
}

fn kim() -> Arc<User> {
    Arc::new(User {
        passwords: vec!["good & well"; 3],
        ..User::default()
    })
}

const SHARED: &str = "shared & secret";

/// Keeps one connection busy for a while, so that keys change in the middle of it.
async fn keep_talking(link: &dyn VpnLink, seconds: u64) {
    let until = Instant::now() + Duration::from_secs(seconds);
    while Instant::now() < until {
        assert_eq!(ask(link, "who").await.trim(), "ipsec");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

#[tokio::test(flavor = "multi_thread")]
#[ignore]
async fn ipsec_the_old_way() {
    let settings = IkeSettings {
        version: IkeVersion::V1,
        peer_id: Some("staff".into()),
        ..IkeSettings::default()
    };
    let wrong = kim();
    let error = connect(ipsec(settings.clone(), "other"), &wrong)
        .await
        .err();
    assert_eq!(error.unwrap().code, ErrorCode::VpnSharedKey);

    let user = Arc::new(User {
        passwords: vec!["wrong", "good & well"],
        ..User::default()
    });
    let link = connect(ipsec(settings, SHARED), &user).await.unwrap();
    println!("{:?}", link.summary());
    assert_eq!(link.summary().networks, ["10.10.0.0/24"]);
    use_it(&*link, "ipsec").await;
    keep_talking(&*link, 20).await;
    link.close().await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore]
async fn ipsec_main_mode() {
    let settings = IkeSettings {
        version: IkeVersion::V1,
        mode: IkeMode::Main,
        ..IkeSettings::default()
    };
    let wrong = kim();
    let error = connect(ipsec(settings.clone(), "other"), &wrong)
        .await
        .err();
    assert_eq!(error.unwrap().code, ErrorCode::VpnSharedKey);
    let user = kim();
    let link = connect(ipsec(settings, SHARED), &user).await.unwrap();
    use_it(&*link, "ipsec").await;
    keep_talking(&*link, 8).await;
    link.close().await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore]
async fn ipsec_with_a_shared_key() {
    let settings = IkeSettings {
        peer_id: Some("staff".into()),
        ..IkeSettings::default()
    };
    let error = connect(ipsec(settings.clone(), "other"), &kim())
        .await
        .err();
    assert_eq!(error.unwrap().code, ErrorCode::VpnSharedKey);

    let user = Arc::new(User {
        passwords: vec!["wrong", "good & well"],
        ..User::default()
    });
    let link = connect(ipsec(settings, SHARED), &user).await.unwrap();
    println!("{:?}", link.summary());
    assert_eq!(user.heard("password refused true"), 1);
    use_it(&*link, "ipsec").await;
    // Long enough for new keys for packets three times, and for IKE itself once or twice.
    keep_talking(&*link, 32).await;
    link.close().await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore]
async fn ipsec_with_a_certificate() {
    let settings = IkeSettings {
        proof: IkeProof::Certificate,
        group: Some(31),
        ..IkeSettings::default()
    };
    let user = kim();
    let mut request = ipsec(settings, "");
    request.key = None;
    let link = connect(request, &user).await.unwrap();
    assert_eq!(user.heard("certificate"), 1);
    use_it(&*link, "ipsec").await;
    keep_talking(&*link, 8).await;
    link.close().await;
}

/// The stand-in for what only FortiGate does. No packets go through it.
fn with_codes(ike: IkeSettings, auth: VpnAuth) -> VpnRequest {
    let mut request = forti(VpnKind::FortiIpsec, SSL, 500, auth);
    request.vpn.content.ike = Some(ike);
    request.key = Some(Secret::new(SHARED.into()));
    request
}

#[tokio::test(flavor = "multi_thread")]
#[ignore]
async fn ipsec_with_codes() {
    let old = IkeSettings {
        version: IkeVersion::V1,
        mode: IkeMode::Main,
        ..IkeSettings::default()
    };
    for (settings, prompt) in [
        (old, "Please enter token code:"),
        (IkeSettings::default(), "Enter token code"),
    ] {
        let user = Arc::new(User {
            passwords: vec!["wrong", "good & well", "good & well"],
            codes: vec!["000000", "123456"],
            ..User::default()
        });
        let request = with_codes(settings, VpnAuth::Code);
        let link = connect(request, &user).await.unwrap();
        assert_eq!(link.summary().address.as_deref(), Some("10.97.0.9"));
        assert_eq!(user.heard("password refused true"), 2);
        assert_eq!(user.heard(&format!("prompt Some({prompt:?})")), 2);
        link.close().await;
    }
}

/// Both behind each other in one field, as some organisations set it up.
#[tokio::test(flavor = "multi_thread")]
#[ignore]
async fn a_code_right_behind_the_password() {
    let old = IkeSettings {
        version: IkeVersion::V1,
        mode: IkeMode::Main,
        ..IkeSettings::default()
    };
    let new = IkeSettings::default();
    let user = |passwords, codes| {
        Arc::new(User {
            name: "joined",
            passwords,
            codes,
            ..User::default()
        })
    };
    let right = "good & well";
    for settings in [Some(old.clone()), Some(new), None] {
        let mut request = match settings {
            Some(settings) => with_codes(settings, VpnAuth::Code),
            None => forti(VpnKind::FortiSsl, SSL, 10443, VpnAuth::Code),
        };
        request.vpn.content.joins_code = true;
        let user = user(vec![right; 2], vec!["000000", "123456"]);
        let link = connect(request, &user).await.unwrap();
        // One question for each try, and the password is never called wrong.
        assert_eq!(user.heard("code refused false"), 1);
        assert_eq!(user.heard("code refused true"), 1);
        assert_eq!(user.heard("password refused true"), 0);
        link.close().await;
    }

    // The user types both into the one field for the password.
    let both = user(vec!["good & well000000", "good & well123456"], vec![]);
    let link = connect(with_codes(old.clone(), VpnAuth::Password), &both).await;
    link.unwrap().close().await;
    assert_eq!(
        (both.heard("password refused true"), both.heard("code")),
        (1, 0)
    );

    // Set to be asked for the code alone, the user hears that it doesn't work.
    let apart = user(vec![right], vec!["123456"]);
    let error = connect(with_codes(old, VpnAuth::Code), &apart).await.err();
    assert_eq!(error.unwrap().code, ErrorCode::Cancelled);
    // The code alone is tried once, and then it is the sign-in that is wrong.
    assert_eq!(
        (
            apart.heard("code refused"),
            apart.heard("password refused true")
        ),
        (1, 1)
    );
    // What people copy to ask for help holds nothing that is theirs.
    for user in [both, apart] {
        let log = user.log.lock().unwrap().join("\n");
        let notes: Vec<_> = log
            .lines()
            .filter(|line| line.starts_with("note "))
            .collect();
        assert!(
            notes
                .iter()
                .any(|line| line.contains("the sign-in was refused"))
        );
        for secret in [right, "123456", "joined", SHARED, SSL] {
            assert!(notes.iter().all(|line| !line.contains(secret)), "{secret}");
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
#[ignore]
async fn ipsec_with_sso() {
    let settings = IkeSettings {
        sso_port: Some(10443),
        ..IkeSettings::default()
    };
    let user = Arc::new(User::default());
    let link = connect(with_codes(settings, VpnAuth::Sso), &user)
        .await
        .unwrap();
    assert_eq!((user.heard("browser"), user.heard("password")), (1, 0));
    assert_eq!(link.summary().networks, ["10.10.0.0/24"]);
    link.close().await;
}
