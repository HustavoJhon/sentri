//! Feed filters kept between sessions.

use std::path::Path;

use sentri_app::{Config, Sentri};
use sentri_core::{FeedQuery, FeedView, ItemStatus, Modality, SortOrder};
use sentri_storage::Store;

fn query() -> FeedQuery {
    FeedQuery {
        view: FeedView::Jobs,
        text: Some("rust intern".into()),
        technologies: vec!["Rust".into()],
        worldwide: true,
        modalities: vec![Modality::Online],
        statuses: vec![ItemStatus::Saved],
        countries: vec!["PE".into()],
        sort: SortOrder::Technology,
        limit: Some(500),
        home_country: Some("PE".into()),
        utc_offset: -18_000,
        ..FeedQuery::default()
    }
}

#[tokio::test]
async fn filters_and_sort_survive_a_restart_but_not_the_search() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("sentri.db");
    let config = Config::parse("", Path::new("test")).unwrap();
    {
        let store = Store::open(&db).await.unwrap();
        let app = Sentri::with_store(config.clone(), store, true).unwrap();
        assert_eq!(app.saved_feed_filters().await, None, "nothing saved yet");
        app.save_feed_filters(&query()).await.unwrap();
        // Saving the same thing again changes nothing.
        app.save_feed_filters(&query()).await.unwrap();
    }
    let store = Store::open(&db).await.unwrap();
    let app = Sentri::with_store(config, store, true).unwrap();
    let saved = app.saved_feed_filters().await.unwrap();
    assert_eq!(saved.technologies, ["Rust"]);
    assert!(saved.worldwide);
    assert_eq!(saved.modalities, [Modality::Online]);
    assert_eq!(saved.statuses, [ItemStatus::Saved]);
    assert_eq!(saved.countries, ["PE"]);
    assert_eq!(saved.sort, SortOrder::Technology);
    assert_eq!(saved.text, None, "the search is not remembered");
    assert_eq!(saved.view, FeedView::default(), "nor the section");
    assert_eq!(
        (saved.limit, saved.home_country, saved.utc_offset),
        (None, None, 0)
    );
}

#[tokio::test]
async fn turning_it_off_forgets_and_bad_values_are_ignored() {
    let store = Store::in_memory().await.unwrap();
    let on = Config::parse("", Path::new("test")).unwrap();
    let app = Sentri::with_store(on.clone(), store.clone(), true).unwrap();
    app.save_feed_filters(&query()).await.unwrap();

    let off = Config::parse("[ui]\nremember_filters = false", Path::new("test")).unwrap();
    let app = Sentri::with_store(off, store.clone(), true).unwrap();
    assert_eq!(app.saved_feed_filters().await, None);
    app.save_feed_filters(&query()).await.unwrap();
    assert_eq!(store.meta("feed_filters").await.unwrap(), None, "forgotten");

    // An older or damaged value: ignored, and unknown fields are fine.
    let app = Sentri::with_store(on, store.clone(), true).unwrap();
    store.set_meta("feed_filters", "{not json").await.unwrap();
    assert_eq!(app.saved_feed_filters().await, None);
    store
        .set_meta("feed_filters", r#"{"sort":"newest","from_the_future":1}"#)
        .await
        .unwrap();
    assert_eq!(
        app.saved_feed_filters().await.unwrap().sort,
        SortOrder::Newest
    );
}
