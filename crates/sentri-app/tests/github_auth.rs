//! Where the GitHub token comes from: `token_env` first, then the secret
//! store; never printed. The real keyring is never touched (memory or
//! disabled stores only).

use std::path::Path;

use sentri_app::secrets::{Secrets, Token, TokenSource};
use sentri_app::{Config, Sentri};
use sentri_storage::Store;

async fn app(config: &str, secrets: Secrets) -> Sentri {
    let mut config = Config::parse(config, Path::new("test")).unwrap();
    config.ui.cache_dir = Some(tempfile::tempdir().unwrap().keep().join("images"));
    Sentri::with_store(config, Store::in_memory().await.unwrap(), true)
        .unwrap()
        .with_secrets(secrets)
}

#[tokio::test]
async fn keyring_token_is_used_when_no_variable_is_set() {
    let secrets = Secrets::memory();
    secrets
        .set("me", &Token::new("ghp_fromkeyring").unwrap())
        .await
        .unwrap();
    let app = app("[github]\nusername = \"Me\"\n", secrets).await;
    let resolved = app.github_token(false).await;
    assert_eq!(resolved.token.unwrap().expose(), "ghp_fromkeyring");
    assert_eq!(resolved.status.source, Some(TokenSource::Keyring));
    assert!(app.github_api().await.has_token());
}

#[tokio::test]
async fn the_environment_variable_wins_over_the_keyring() {
    // `cargo test` sets CARGO_PKG_NAME for the test process; it stands in
    // for a token variable without unsafe `set_var`.
    let Ok(value) = std::env::var("CARGO_PKG_NAME") else {
        return;
    };
    let secrets = Secrets::memory();
    secrets
        .set("me", &Token::new("ghp_fromkeyring").unwrap())
        .await
        .unwrap();
    let app = app(
        "[github]\nusername = \"me\"\ntoken_env = \"CARGO_PKG_NAME\"\n",
        secrets,
    )
    .await;
    let resolved = app.github_token(false).await;
    assert_eq!(resolved.token.unwrap().expose(), value);
    assert_eq!(
        resolved.status.source,
        Some(TokenSource::Env("CARGO_PKG_NAME".into()))
    );
}

#[tokio::test]
async fn without_any_token_sentri_works_anonymously_and_says_why() {
    let app = app("[github]\nusername = \"me\"\n", Secrets::disabled()).await;
    let resolved = app.github_token(false).await;
    assert!(resolved.token.is_none());
    assert!(!resolved.status.present());
    assert!(
        resolved.status.keyring_problem.is_some(),
        "store unavailable"
    );
    assert!(!app.github_api().await.has_token());
    // The offline view still loads.
    let view = app.github_projects().await.unwrap();
    assert!(!view.token.present());
}

#[tokio::test]
async fn debug_output_of_everything_token_related_is_redacted() {
    let secrets = Secrets::memory();
    secrets
        .set("me", &Token::new("ghp_supersecretvalue").unwrap())
        .await
        .unwrap();
    let app = app("[github]\nusername = \"me\"\n", secrets).await;
    let resolved = app.github_token(false).await;
    let dumps = [
        format!("{resolved:?}"),
        format!("{:?}", app.github_api().await),
        format!("{app:?}"),
    ];
    for dump in dumps {
        assert!(!dump.contains("supersecret"), "{dump}");
    }
}
