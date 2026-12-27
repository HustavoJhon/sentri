mod common;

use common::{now, opp};
use sentri_core::{Category, FeedQuery, FeedView, Language, SortOrder};
use sentri_storage::Store;

#[tokio::test]
async fn lists_and_counts_agree_on_the_language() {
    let store = Store::in_memory().await.unwrap();
    for (i, (title, category)) in [
        ("Aprende Rust desde cero", Category::Course),
        ("How to learn Rust", Category::Course),
        ("Cursos gratis hasta el domingo", Category::Course),
        ("The state of the job market", Category::Job),
        ("GDG Cusco", Category::Community),
    ]
    .into_iter()
    .enumerate()
    {
        let o = opp(&format!("https://example.com/{i}"), title, category);
        store.upsert_opportunity(&o).await.unwrap();
    }
    let query = |view, language| FeedQuery {
        language,
        sort: SortOrder::Newest,
        ..FeedQuery::view(view)
    };
    let queries = [
        query(FeedView::Discover, Some(Language::Spanish)),
        query(FeedView::Discover, Some(Language::Any)),
        query(FeedView::Courses, Some(Language::Spanish)),
        query(FeedView::Discover, Some(Language::English)),
        query(FeedView::Discover, None),
        FeedQuery {
            countries: vec!["PE".into()],
            ..query(FeedView::Discover, Some(Language::Spanish))
        },
    ];
    let counts = store.count_each(&queries, now()).await.unwrap();
    assert_eq!(
        counts,
        [3, 5, 2, 3, 5, 0],
        "unknown language counts in both"
    );
    for (query, count) in queries.iter().zip(counts) {
        assert_eq!(store.list(query, now()).await.unwrap().len(), count);
    }
    // The limit applies to what is left after the language.
    let one = FeedQuery {
        limit: Some(2),
        ..queries[2].clone()
    };
    assert_eq!(store.list(&one, now()).await.unwrap().len(), 2);
}
