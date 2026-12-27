//! `profile.language`: which feeds follow it and what overrides it.

use std::path::Path;

use chrono::Utc;
use sentri_app::{Config, Sentri};
use sentri_core::{
    Action, CanonicalUrl, Category, FeedQuery, FeedView, Flag, Language, Opportunity, SourceKind,
};
use sentri_storage::Store;

async fn app() -> Sentri {
    let config = Config::parse("[profile]\nlanguage = \"spanish\"\n", Path::new("t")).unwrap();
    let store = Store::in_memory().await.unwrap();
    for (i, title) in ["Aprende Rust desde cero", "How to learn Rust"]
        .into_iter()
        .enumerate()
    {
        let link = format!("https://example.com/{i}");
        let url = CanonicalUrl::parse(&link).unwrap();
        let mut o = Opportunity::new(SourceKind::Rss, "f", &link, &url, title, Utc::now());
        o.category = Category::Course;
        store.upsert_opportunity(&o).await.unwrap();
    }
    Sentri::with_store(config, store, true).unwrap()
}

async fn titles(app: &Sentri, query: &FeedQuery) -> Vec<String> {
    let page = app.feed_page(query).await.unwrap();
    assert_eq!(page.total, page.items.len());
    page.items
        .into_iter()
        .map(|r| r.item.opportunity.title)
        .collect()
}

#[tokio::test]
async fn feeds_and_counters_follow_the_language_of_the_profile() {
    let app = app().await;
    let discover = FeedQuery::view(FeedView::Discover);
    assert_eq!(titles(&app, &discover).await, ["Aprende Rust desde cero"]);
    let views = [FeedView::Courses, FeedView::Saved];
    assert_eq!(app.view_counts(&views).await.unwrap()[0].1, 1);

    let english = FeedQuery {
        language: Some(Language::English),
        ..discover.clone()
    };
    assert_eq!(titles(&app, &english).await, ["How to learn Rust"]);
    let any = FeedQuery {
        language: Some(Language::Any),
        ..discover
    };
    assert_eq!(titles(&app, &any).await.len(), 2);
}

#[tokio::test]
async fn what_you_saved_stays_whatever_its_language() {
    let app = app().await;
    let english = FeedQuery {
        language: Some(Language::English),
        ..FeedQuery::default()
    };
    let id = app.feed(&english).await.unwrap()[0].item.id;
    app.act(id, Action::Set(Flag::Saved)).await.unwrap();
    let saved = FeedQuery::view(FeedView::Saved);
    assert_eq!(titles(&app, &saved).await, ["How to learn Rust"]);
}
