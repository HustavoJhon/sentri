//! GitHub Intelligence › opportunity matching: a mocked My Projects sync
//! builds the technology profile, the feed ranks with it, the explanation
//! agrees with the feed and exclusions reach the profile and Open Source.
//! No real account or network is used.

use std::path::Path;

use chrono::Utc;
use sentri_app::{Config, Sentri, SyncMode};
use sentri_core::github::Tier;
use sentri_core::{
    CanonicalUrl, Category, FeedQuery, FeedView, Modality, Opportunity, OpportunityId, SourceKind,
};
use sentri_sources::GitHubApi;
use sentri_storage::{ExclusionKind, Store};
use wiremock::matchers::path;
use wiremock::{Mock, MockServer, ResponseTemplate};

const LISTING: &str = r#"[
  {"id": 10, "name": "shop-web", "full_name": "me/shop-web", "owner": {"login": "me"},
   "description": "A small shop on PostgreSQL",
   "html_url": "https://github.com/me/shop-web", "default_branch": "main",
   "language": "TypeScript", "topics": ["shop"], "stargazers_count": 3,
   "created_at": "2026-01-01T00:00:00Z", "pushed_at": "2026-12-10T00:00:00Z"},
  {"id": 11, "name": "fork", "full_name": "me/fork", "owner": {"login": "me"}, "fork": true,
   "html_url": "https://github.com/me/fork", "default_branch": "main", "language": "Go",
   "pushed_at": "2026-12-09T00:00:00Z"}
]"#;

fn json(body: &str) -> ResponseTemplate {
    ResponseTemplate::new(200)
        .set_body_raw(body.as_bytes().to_vec(), "application/json")
        .insert_header("x-ratelimit-limit", "60")
        .insert_header("x-ratelimit-remaining", "50")
        .insert_header("x-ratelimit-reset", "1900000000")
}

async fn synced() -> (Sentri, Store) {
    let server = MockServer::start().await;
    let routes = [
        ("/users/me/repos", LISTING),
        (
            "/repos/me/shop-web/git/trees/main",
            r#"{"tree": [{"path": "package.json", "type": "blob"},
                {"path": "Dockerfile", "type": "blob"}], "truncated": false}"#,
        ),
        (
            "/repos/me/shop-web/languages",
            r#"{"TypeScript": 9000, "CSS": 1000}"#,
        ),
        ("/repos/me/shop-web/releases", "[]"),
        ("/repos/me/shop-web/pulls", "[]"),
        (
            "/repos/me/shop-web/stats/participation",
            r#"{"all": [1, 2]}"#,
        ),
    ];
    for (route, body) in routes {
        Mock::given(path(route))
            .respond_with(json(body))
            .mount(&server)
            .await;
    }
    Mock::given(path("/raw/me/shop-web/main/package.json"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_raw(r#"{"dependencies": {"react": "19"}}"#, "text/plain"),
        )
        .mount(&server)
        .await;
    let mut config = Config::parse(
        "[github]\nusername = \"me\"\nauto_sync = false\n",
        Path::new("test"),
    )
    .unwrap();
    config.ui.cache_dir = Some(tempfile::tempdir().unwrap().keep().join("images"));
    let store = Store::in_memory().await.unwrap();
    let app = Sentri::with_store(config, store.clone(), true).unwrap();
    let base = format!("{}/", server.uri());
    let api =
        GitHubApi::with_bases(app.http().clone(), &base, &format!("{base}raw/"), None).unwrap();
    app.sync_github_with(&api, SyncMode::Full).await.unwrap();
    (app, store)
}

async fn opportunity(store: &Store, n: u32, title: &str, modality: Modality) -> OpportunityId {
    let url = CanonicalUrl::parse(&format!("https://example.com/{n}")).unwrap();
    let mut o = Opportunity::new(
        SourceKind::Manual,
        "m",
        url.as_str(),
        &url,
        title,
        Utc::now(),
    );
    o.category = Category::Hackathon;
    o.modality = modality;
    store.upsert_opportunity(&o).await.unwrap().id()
}

#[tokio::test]
async fn the_feed_ranks_with_your_stack_and_explains_it_the_same_way() {
    let (app, store) = synced().await;
    let profile = app.match_profile().await.unwrap().unwrap();
    let tier = |id: &str| profile.tech(id).map(|t| t.tier);
    assert_eq!(
        tier("typescript"),
        Some(Tier::Predominant),
        "90 % of the code"
    );
    assert_eq!(tier("react"), Some(Tier::Detected));
    assert_eq!(
        tier("postgresql"),
        Some(Tier::Mentioned),
        "from the description"
    );
    assert_eq!(tier("go"), None, "forks do not count");

    let ts = opportunity(
        &store,
        1,
        "TypeScript and React hackathon",
        Modality::Online,
    )
    .await;
    let other = opportunity(&store, 2, "Pottery hackathon", Modality::Online).await;
    let feed = app
        .feed(&FeedQuery::view(FeedView::Discover))
        .await
        .unwrap();
    assert_eq!(feed[0].item.id, ts, "your stack ranks it first");
    let top = &feed[0].relevance;
    assert!(top.reasons.iter().any(|r| {
        r.text
            .starts_with("Matches your projects: TypeScript (predominant")
    }));
    assert!(
        top.summary()
            .unwrap()
            .starts_with("Match: TypeScript + React")
    );
    let recommended = app
        .feed(&FeedQuery::view(FeedView::Recommended))
        .await
        .unwrap();
    let ids: Vec<OpportunityId> = recommended.iter().map(|r| r.item.id).collect();
    assert_eq!(ids, [ts], "only what matches you");
    let counts = app
        .view_counts(&[FeedView::Discover, FeedView::Recommended])
        .await
        .unwrap();
    assert_eq!(
        counts,
        [(FeedView::Discover, 2), (FeedView::Recommended, 1)]
    );
    let explained = app.explain(ts).await.unwrap();
    assert_eq!(explained.relevance, *top, "detail and feed agree");
    assert!(
        app.explain(other)
            .await
            .unwrap()
            .relevance
            .summary()
            .is_none()
    );

    // A wrong detection, excluded: gone from the profile and the score.
    assert!(
        app.set_github_exclusion(ExclusionKind::Tech, "React", true)
            .await
            .unwrap()
    );
    let profile = app.match_profile().await.unwrap().unwrap();
    assert!(profile.tech("react").is_none());
    let after = app.explain(ts).await.unwrap().relevance;
    assert!(after.score < top.score);
    let view = app.github_projects().await.unwrap();
    assert!(view.stack.tech("react").is_none(), "Stack honors it too");
    assert!(view.exclusions.excludes_tech("react"));

    // The whole repository excluded: no profile, still listed.
    app.set_github_exclusion(ExclusionKind::Repo, "me/shop-web", true)
        .await
        .unwrap();
    assert_eq!(app.match_profile().await.unwrap(), None);
    let view = app.github_projects().await.unwrap();
    assert_eq!(view.projects.len(), 2, "excluded repositories stay listed");
    assert_eq!(view.stack.repos, 0);
    let oss = app.open_source().await.unwrap();
    assert!(
        oss.profile.languages.is_empty(),
        "Open Source uses the same exclusions"
    );
    // And back.
    app.set_github_exclusion(ExclusionKind::Repo, "me/shop-web", false)
        .await
        .unwrap();
    assert!(app.match_profile().await.unwrap().is_some());
}
