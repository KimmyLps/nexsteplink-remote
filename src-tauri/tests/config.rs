#[allow(dead_code)]
#[path = "support/rancher.rs"]
mod rancher;
mod support;

use base64::{Engine, engine::general_purpose::STANDARD as BASE64};
use nex_remote_lib::{
    application::use_cases::rancher::RancherConnect,
    domain::{
        config::*,
        ids::{RancherId, ReleaseAppId, TrackId},
        rancher::{WorkloadKey, WorkloadKind},
        release::*,
        secret::Secret,
        server::Environment,
    },
    error::ErrorDetails,
};
use rancher::{FakeRancher, TOKEN};
use serde_json::json;
use support::*;

fn target(rancher_id: RancherId, namespace: &str) -> DeployTarget {
    DeployTarget {
        workload: WorkloadKey {
            rancher_id,
            cluster: "local".into(),
            namespace: namespace.into(),
            kind: WorkloadKind::Deployment,
            name: "app".into(),
        },
        container: None,
    }
}

/// One setup that goes to UAT and then to Production, and what both are given.
async fn start() -> (TestApp, FakeRancher, ReleaseAppId, [DeployTarget; 2]) {
    let app = TestApp::start().await;
    let image = "registry.example.com/booking:1.0.0";
    let rancher = FakeRancher::start(&[("uat/app", image), ("prod/app", image)]).await;
    let request = |trust| RancherConnect {
        id: None,
        address: rancher.address.clone(),
        token: Secret::new(TOKEN.to_owned()),
        trust,
        vpn_id: None,
    };
    let service = &app.state.rancher;
    let error = service.connect(request(None)).await.unwrap_err();
    let Some(ErrorDetails::Certificate { fingerprint, .. }) = error.details.as_deref() else {
        panic!("{error:?}");
    };
    let trusted = request(Some(fingerprint.clone()));
    let id = service.connect(trusted).await.unwrap().id;
    for (namespace, environment) in [
        ("uat", Environment::Staging),
        ("prod", Environment::Production),
    ] {
        let names = vec![namespace.to_owned()];
        service
            .mark(id, "local".into(), names, environment)
            .await
            .unwrap();
    }
    for (namespace, pool, password) in [("uat", "10", "uat-password"), ("prod", "40", "shared-one")]
    {
        let workload = json!({ "spec": { "template": { "spec": { "containers": [{
            "name": "app",
            "envFrom": [{ "configMapRef": { "name": "config" } }, { "secretRef": { "name": "secret" } }],
            "env": [{ "name": "DB_PASSWORD", "valueFrom":
                { "secretKeyRef": { "name": "secret", "key": "password" } } }],
        }] } } } });
        let mut config = json!({ "POOL": pool, "TZ": "Asia/Bangkok" });
        if namespace == "uat" {
            config["QUOTE_TIMEOUT_MS"] = json!("3000");
        }
        let secret =
            json!({ "password": BASE64.encode(password), "JWT": BASE64.encode("the-same") });
        let base = "/k8s/clusters/local";
        let mut world = rancher.world.lock().unwrap();
        let answers = [
            (
                format!("apis/apps/v1/namespaces/{namespace}/deployments/app"),
                workload,
            ),
            (
                format!("api/v1/namespaces/{namespace}/configmaps/config"),
                json!({ "data": config }),
            ),
            (
                format!("api/v1/namespaces/{namespace}/secrets/secret"),
                json!({ "data": secret }),
            ),
        ];
        for (path, answer) in answers {
            world
                .answers
                .insert(format!("{base}/{path}"), (200, answer));
        }
    }
    let targets = [target(id, "uat"), target(id, "prod")];
    let steps = targets.iter().map(|target| Step::Deploy {
        targets: vec![target.clone()],
        auto: false,
        image: None,
        watch: None,
    });
    let input = ReleaseAppInput {
        name: "booking".into(),
        server_id: None,
        run_as: None,
        tracks: vec![TrackInput {
            id: TrackId::new(),
            name: String::new(),
            folder: "~/booking".into(),
            branch: "main".into(),
            image: "registry.example.com/booking".into(),
            tag_rule: TagRule::Next,
            compare_with: CompareWith::Before,
            steps: steps.collect(),
        }],
        share_id: None,
    };
    let saved = app.state.releases.save(None, input).await.unwrap();
    (app, rancher, saved.id, targets)
}

fn row<'a>(found: &'a ConfigComparison, name: &str) -> &'a ConfigRow {
    found.rows.iter().find(|row| row.name == name).expect(name)
}

#[tokio::test(flavor = "multi_thread")]
async fn compares_two_environments_without_letting_a_secret_out() {
    let (app, rancher, id, [uat, prod]) = start().await;
    let configs = &app.state.configs;
    let compare = || configs.compare(id, uat.clone(), prod.clone());
    let found = compare().await.unwrap();
    assert_eq!(
        row(&found, "QUOTE_TIMEOUT_MS").finding,
        ConfigFinding::Missing
    );
    assert_eq!(row(&found, "JWT").warning, Some(ConfigWarning::SameSecret));
    let text = serde_json::to_string(&found).unwrap();
    for secret in ["uat-password", "shared-one", "the-same"] {
        assert!(!text.contains(secret) && !text.contains(&BASE64.encode(secret)));
    }
    assert!(found.unreadable.is_empty());

    // What was accepted stays accepted, also the other way around, until a value changes.
    let pool = row(&found, "POOL").clone();
    assert!(pool.needs_look);
    configs
        .keep(id, &uat, &prod, pool.id.clone(), Some(pool.mark))
        .await
        .unwrap();
    assert!(row(&compare().await.unwrap(), "POOL").is_kept);
    let turned = configs.compare(id, prod.clone(), uat.clone()).await;
    assert!(row(&turned.unwrap(), "POOL").is_kept);
    let map = "/k8s/clusters/local/api/v1/namespaces/prod/configmaps/config";
    let change = |pool: &str| {
        let answer = json!({ "data": { "POOL": pool } });
        let mut world = rancher.world.lock().unwrap();
        world.answers.insert(map.to_owned(), (200, answer));
    };
    change("400");
    assert!(row(&compare().await.unwrap(), "POOL").needs_look);
    change("40");
    assert!(!row(&compare().await.unwrap(), "POOL").needs_look);
    configs.keep(id, &uat, &prod, pool.id, None).await.unwrap();
    assert!(row(&compare().await.unwrap(), "POOL").needs_look);
}

#[tokio::test(flavor = "multi_thread")]
async fn says_when_secrets_may_not_be_read() {
    let (app, rancher, id, [uat, prod]) = start().await;
    rancher.world.lock().unwrap().answers.insert(
        "/k8s/clusters/local/api/v1/namespaces/prod/secrets/secret".into(),
        (403, json!({ "message": "forbidden" })),
    );
    let found = app.state.configs.compare(id, uat, prod).await.unwrap();
    assert_eq!(found.unreadable, ["prod"]);
    let password = row(&found, "DB_PASSWORD");
    assert_eq!(password.finding, ConfigFinding::Unknown);
    assert!(!password.needs_look);
    // Nobody knows whether the whole Secret holds this one.
    let token = row(&found, "JWT");
    assert_eq!(token.finding, ConfigFinding::Unknown);
}
