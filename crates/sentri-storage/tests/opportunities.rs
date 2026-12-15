mod common;

use chrono::Duration;
use common::{now, opp};
use sentri_core::{
    Category, Cost, FeedQuery, FeedView, Modality, OpportunityId, PriceFilter, SortOrder,
    SourceKind,
};
use sentri_storage::{StorageError, Store, Upsert};

#[tokio::test]
async fn round_trips_every_field() {
    let store = Store::in_memory().await.unwrap();
    let mut o = opp("https://example.com/a", "Rust Course", Category::Course);
    o.summary = Some("Learn Rust".into());
    o.tags = vec!["rust".into(), "backend".into()];
    o.modality = Modality::Online;
    o.cost = Cost::Paid(Some("USD 20".into()));
    o.perks.certificate = Some(true);
    o.perks.travel_covered = Some(false);
    o.dates.deadline = Some(now() + Duration::days(3));
    o.external_id = Some("guid-1".into());
    o.author = sentri_core::Author {
        name: Some("Ana".into()),
        handle: Some("@ana".into()),
        profile_url: Some("https://social.example/@ana".into()),
        avatar_url: Some("https://social.example/ana.png".into()),
    };
    o.content = sentri_core::ContentKind::News;
    o.stance = Some(sentri_core::Stance::Opinion);
    o.work_from = vec!["LATAM".into(), "Canada".into()];
    o.salary = Some(sentri_core::Salary {
        min: Some(57_000),
        max: Some(67_000),
        currency: Some("USD".into()),
        period: Some(sentri_core::SalaryPeriod::Year),
    });

    let id = store.upsert_opportunity(&o).await.unwrap();
    assert!(id.is_new());
    let item = store.get(id.id()).await.unwrap();
    let mut stored = item.opportunity;
    stored.tags.sort();
    o.tags.sort();
    assert_eq!(stored, o);
    assert!(!item.state.liked);
}

#[tokio::test]
async fn deduplicates_by_canonical_url_across_sources() {
    let store = Store::in_memory().await.unwrap();
    let first = opp(
        "https://example.com/hack?utm_source=x",
        "Hack",
        Category::Other,
    );
    let a = store.upsert_opportunity(&first).await.unwrap();

    let mut second = opp(
        "http://www.example.com/hack/",
        "Hack (copy)",
        Category::Hackathon,
    );
    second.source = SourceKind::Manual;
    second.source_name = "manual".into();
    second.location = Some("Cusco".into());
    let b = store.upsert_opportunity(&second).await.unwrap();

    assert_eq!(b, Upsert::Merged(a.id()));
    assert_eq!(store.count().await.unwrap(), 1);
    let merged = store.get(a.id()).await.unwrap().opportunity;
    // Unknown fields are completed, known ones are kept.
    assert_eq!(merged.title, "Hack");
    assert_eq!(merged.category, Category::Hackathon);
    assert_eq!(merged.location.as_deref(), Some("Cusco"));
}

#[tokio::test]
async fn deduplicates_by_source_external_id() {
    let store = Store::in_memory().await.unwrap();
    let mut a = opp("https://example.com/v1", "Item", Category::Event);
    a.external_id = Some("42".into());
    let mut b = opp("https://example.com/v2", "Item moved", Category::Event);
    b.external_id = Some("42".into());
    let first = store.upsert_opportunity(&a).await.unwrap();
    assert_eq!(
        store.upsert_opportunity(&b).await.unwrap(),
        Upsert::Merged(first.id())
    );
}

#[tokio::test]
async fn update_replaces_editable_fields() {
    let store = Store::in_memory().await.unwrap();
    let o = opp("https://example.com/x", "Draft", Category::Other);
    let id = store.upsert_opportunity(&o).await.unwrap().id();
    let mut edited = o.clone();
    edited.title = "Final".into();
    edited.category = Category::Scholarship;
    edited.tags = vec!["travel".into()];
    store.update_opportunity(id, &edited).await.unwrap();
    let stored = store.get(id).await.unwrap().opportunity;
    assert_eq!(stored.title, "Final");
    assert_eq!(stored.tags, vec!["travel"]);

    assert!(matches!(
        store.update_opportunity(OpportunityId(999), &edited).await,
        Err(StorageError::NotFound(999))
    ));
}

async fn seeded() -> Store {
    let store = Store::in_memory().await.unwrap();
    let mut job = opp("https://jobs.example/1", "Backend Developer", Category::Job);
    job.modality = Modality::Online;
    job.dates.deadline = Some(now() + Duration::days(10));
    let mut course = opp("https://learn.example/rust", "Rust 100%", Category::Course);
    course.cost = Cost::Free;
    course.perks.certificate = Some(true);
    course.tags = vec!["rust".into()];
    let mut fellowship = opp(
        "https://fellow.example/",
        "Global Fellowship",
        Category::Fellowship,
    );
    fellowship.perks.travel_covered = Some(true);
    fellowship.location = Some("Berlin, Germany".into());
    fellowship.dates.deadline = Some(now() - Duration::days(1));
    for o in [job, course, fellowship] {
        store.upsert_opportunity(&o).await.unwrap();
    }
    store
}

async fn titles(store: &Store, q: FeedQuery) -> Vec<String> {
    store
        .list(&q, now())
        .await
        .unwrap()
        .into_iter()
        .map(|i| i.opportunity.title)
        .collect()
}

#[tokio::test]
async fn filters_by_view_and_attributes() {
    let store = seeded().await;
    assert_eq!(
        titles(&store, FeedQuery::view(FeedView::Jobs)).await,
        ["Backend Developer"]
    );
    assert_eq!(
        titles(&store, FeedQuery::view(FeedView::Travel)).await,
        ["Global Fellowship"]
    );

    let free = FeedQuery {
        price: Some(PriceFilter::Free),
        with_certificate: true,
        ..FeedQuery::default()
    };
    assert_eq!(titles(&store, free).await, ["Rust 100%"]);

    let upcoming = FeedQuery {
        only_upcoming: true,
        ..FeedQuery::default()
    };
    assert_eq!(titles(&store, upcoming).await.len(), 2);

    let germany = FeedQuery {
        location: Some("germany".into()),
        ..FeedQuery::default()
    };
    assert_eq!(titles(&store, germany).await, ["Global Fellowship"]);
}

#[tokio::test]
async fn counts_match_the_listed_items() {
    let store = seeded().await;
    let course = store
        .list(&FeedQuery::view(FeedView::Courses), now())
        .await
        .unwrap()[0]
        .id;
    store
        .apply_action(
            course,
            sentri_core::Action::Set(sentri_core::Flag::Dismissed),
            now(),
        )
        .await
        .unwrap();
    let mut queries: Vec<FeedQuery> = [
        FeedView::Discover,
        FeedView::All,
        FeedView::News,
        FeedView::Jobs,
        FeedView::Courses,
        FeedView::Travel,
        FeedView::Dismissed,
        FeedView::History,
    ]
    .into_iter()
    .map(FeedQuery::view)
    .collect();
    queries.push(FeedQuery {
        text: Some("rust".into()),
        view: FeedView::All,
        ..FeedQuery::default()
    });
    queries.push(FeedQuery {
        only_upcoming: true,
        ..FeedQuery::default()
    });
    queries.push(FeedQuery {
        regions: vec![sentri_core::Region::Europe],
        limit: Some(0),
        ..FeedQuery::default()
    });
    let each = store.count_each(&queries, now()).await.unwrap();
    assert_eq!(each.len(), queries.len());
    for (q, counted) in queries.into_iter().zip(each) {
        let listed = store
            .list(
                &FeedQuery {
                    limit: None,
                    ..q.clone()
                },
                now(),
            )
            .await
            .unwrap()
            .len();
        assert_eq!(counted, listed, "{q:?}");
        assert_eq!(
            store.count_matching(&q, now()).await.unwrap(),
            listed,
            "{q:?}"
        );
    }
}

#[tokio::test]
async fn searches_words_prefixes_fields_and_ignores_punctuation() {
    let store = seeded().await;
    let search = |text: &str| FeedQuery {
        text: Some(text.into()),
        ..FeedQuery::default()
    };
    assert_eq!(
        titles(&store, search("backend")).await,
        ["Backend Developer"]
    );
    assert_eq!(titles(&store, search("RUST")).await, ["Rust 100%"]);
    assert_eq!(titles(&store, search("100%")).await, ["Rust 100%"]);
    assert_eq!(titles(&store, search("devel")).await, ["Backend Developer"]);
    assert_eq!(
        titles(&store, search("berlín")).await,
        ["Global Fellowship"]
    );
    assert_eq!(titles(&store, search("tag:rust")).await, ["Rust 100%"]);
    assert_eq!(
        titles(&store, search("category:fellowship")).await,
        ["Global Fellowship"]
    );
    assert_eq!(titles(&store, search("title:berlin")).await, NONE);
    assert_eq!(titles(&store, search("backend rust")).await, NONE);
    // Punctuation alone is not searchable: it filters nothing out.
    assert_eq!(titles(&store, search("% \" _")).await.len(), 3);
}

const NONE: [&str; 0] = [];

#[tokio::test]
async fn upcoming_and_past_filters_use_event_dates_without_a_deadline() {
    let store = Store::in_memory().await.unwrap();
    let mut future = opp("https://events.example/future", "Futuro", Category::Event);
    future.dates.starts_at = Some(now() + Duration::days(3));
    let mut past = opp("https://events.example/past", "Pasado", Category::Event);
    past.dates.starts_at = Some(now() - Duration::days(3));
    let undated = opp(
        "https://events.example/undated",
        "Sin fecha",
        Category::Event,
    );
    for o in [future, past, undated] {
        store.upsert_opportunity(&o).await.unwrap();
    }

    let titles_of = |items: Vec<sentri_core::FeedItem>| {
        let mut out: Vec<String> = items.into_iter().map(|i| i.opportunity.title).collect();
        out.sort();
        out
    };
    let upcoming = FeedQuery {
        only_upcoming: true,
        ..FeedQuery::default()
    };
    assert_eq!(
        titles_of(store.list(&upcoming, now()).await.unwrap()),
        ["Futuro", "Sin fecha"]
    );
    let past = FeedQuery {
        only_past: true,
        ..FeedQuery::default()
    };
    assert_eq!(
        titles_of(store.list(&past, now()).await.unwrap()),
        ["Pasado"]
    );
}

#[tokio::test]
async fn sorts_by_deadline_with_unknowns_last() {
    let store = seeded().await;
    let q = FeedQuery {
        sort: SortOrder::Deadline,
        ..FeedQuery::default()
    };
    assert_eq!(
        titles(&store, q).await,
        ["Global Fellowship", "Backend Developer", "Rust 100%"]
    );
}

#[tokio::test]
async fn merges_the_same_story_from_different_feeds() {
    let store = Store::in_memory().await.unwrap();
    let news = |url: &str, title: &str, source: SourceKind, hours: i64| {
        let mut o = opp(url, title, Category::Other);
        o.source = source;
        o.content = sentri_core::ContentKind::News;
        o.dates.published_at = Some(now() - Duration::hours(hours));
        o
    };
    let first = store
        .upsert_opportunity(&news(
            "https://reuters.example/nvidia-ceo",
            "Jensen Huang steps down as NVIDIA CEO",
            SourceKind::Rss,
            2,
        ))
        .await
        .unwrap();
    let google = store
        .upsert_opportunity(&news(
            "https://news.google.com/rss/articles/abc",
            "Jensen Huang steps down as NVIDIA CEO - Reuters",
            SourceKind::GoogleNews,
            1,
        ))
        .await
        .unwrap();
    assert_eq!(google, Upsert::Merged(first.id()));
    // Same generic headline a week later is a different story.
    let later = store
        .upsert_opportunity(&news(
            "https://reuters.example/nvidia-ceo-2",
            "Jensen Huang steps down as NVIDIA CEO",
            SourceKind::Rss,
            24 * 8,
        ))
        .await
        .unwrap();
    assert!(later.is_new());
}

#[tokio::test]
async fn the_same_event_from_two_directories_is_stored_once() {
    let store = Store::in_memory().await.unwrap();
    let day = chrono::NaiveDate::from_ymd_opt(2026, 11, 20).unwrap();
    let mut gdg = opp(
        "https://gdg.community.dev/events/details/devfest-tacna-2026",
        "DevFest Tacna 2026",
        Category::Conference,
    );
    gdg.source = SourceKind::Gdg;
    gdg.source_name = "gdg-tacna".into();
    gdg.dates.starts_at = Some(sentri_core::dates::all_day(day) + Duration::hours(14));
    let mut listing = opp(
        "https://dev.events/conferences/dev-fest-tacna-2026",
        "DevFest Tacna 2026",
        Category::Conference,
    );
    listing.source = SourceKind::DevEvents;
    listing.source_name = "dev-events-peru".into();
    listing.dates.starts_at = Some(sentri_core::dates::all_day(day));

    let first = store.upsert_opportunity(&gdg).await.unwrap();
    let second = store.upsert_opportunity(&listing).await.unwrap();
    assert!(first.is_new());
    assert!(!second.is_new(), "matched by title and day");
    assert_eq!(store.count().await.unwrap(), 1);

    // A monthly meetup keeps one entry per date.
    let mut next_month = listing.clone();
    next_month.canonical_url = "https://dev.events/conferences/dev-fest-tacna-2026-dec".into();
    next_month.fingerprint = "other".into();
    next_month.dates.starts_at = Some(sentri_core::dates::all_day(day) + Duration::days(30));
    assert!(
        store
            .upsert_opportunity(&next_month)
            .await
            .unwrap()
            .is_new()
    );
}

#[tokio::test]
async fn a_second_source_fills_unknown_places_and_salary() {
    let store = Store::in_memory().await.unwrap();
    let mut first = opp("https://jobs.example/rust", "Rust Engineer", Category::Job);
    first.modality = Modality::Online;
    let id = store.upsert_opportunity(&first).await.unwrap().id();

    let mut second = opp(
        "https://jobs.example/rust?ref=feed",
        "Rust Engineer",
        Category::Job,
    );
    second.source_name = "other".into();
    second.work_from = vec!["Worldwide".into()];
    second.salary = sentri_core::Salary::parse("USD 4000 / month", None);
    let merged = store.upsert_opportunity(&second).await.unwrap();
    assert_eq!(merged.id(), id, "same canonical URL");

    let stored = store.get(id).await.unwrap().opportunity;
    assert_eq!(stored.work_from, ["Worldwide"]);
    assert_eq!(
        stored.salary.and_then(|s| s.label()).as_deref(),
        Some("USD 4,000 / month")
    );
}

#[tokio::test]
async fn filters_by_country_region_and_published_eligibility() {
    let store = Store::in_memory().await.unwrap();
    let mut cusco = opp("https://jobs.example/cusco", "Cusco dev", Category::Job);
    cusco.location = Some("Cusco, Perú".into());
    let mut berlin = opp("https://jobs.example/berlin", "Berlin dev", Category::Job);
    berlin.location = Some("Berlin, Germany".into());
    let mut latam = opp("https://jobs.example/latam", "LATAM remote", Category::Job);
    latam.modality = Modality::Online;
    latam.work_from = vec!["LATAM".into()];
    let mut usa = opp("https://jobs.example/usa", "USA remote", Category::Job);
    usa.modality = Modality::Online;
    usa.work_from = vec!["USA".into()];
    for o in [&cusco, &berlin, &latam, &usa] {
        store.upsert_opportunity(o).await.unwrap();
    }
    let titles = |items: Vec<sentri_core::FeedItem>| {
        let mut t: Vec<String> = items.into_iter().map(|i| i.opportunity.title).collect();
        t.sort();
        t
    };

    let peru = FeedQuery {
        countries: vec!["PE".into()],
        ..FeedQuery::default()
    };
    assert_eq!(
        titles(store.list(&peru, now()).await.unwrap()),
        ["Cusco dev", "LATAM remote"]
    );

    let europe = FeedQuery {
        regions: vec![sentri_core::Region::Europe],
        ..FeedQuery::default()
    };
    assert_eq!(
        titles(store.list(&europe, now()).await.unwrap()),
        ["Berlin dev"]
    );

    let open = FeedQuery {
        open_to_country: true,
        home_country: Some("PE".into()),
        ..FeedQuery::default()
    };
    assert_eq!(
        titles(store.list(&open, now()).await.unwrap()),
        ["LATAM remote"],
        "USA-only is excluded and unknown places are not assumed open"
    );

    let remote = FeedQuery {
        modalities: vec![Modality::Online],
        ..FeedQuery::default()
    };
    assert_eq!(store.list(&remote, now()).await.unwrap().len(), 2);

    let world = FeedQuery::default();
    assert_eq!(store.list(&world, now()).await.unwrap().len(), 4);

    let limited = FeedQuery {
        limit: Some(1),
        ..peru
    };
    assert_eq!(
        store.list(&limited, now()).await.unwrap().len(),
        1,
        "the limit applies after the geographic filter"
    );
}

#[tokio::test]
async fn status_filters_add_up_and_can_show_dismissed_items() {
    use sentri_core::{Action, ItemStatus};
    let store = Store::in_memory().await.unwrap();
    let mut ids = Vec::new();
    for (n, title) in ["Seen", "Saved", "Dismissed", "Scheduled", "Untouched"]
        .iter()
        .enumerate()
    {
        let mut o = opp(&format!("https://e.example/{n}"), title, Category::Event);
        o.dates.starts_at = Some(now() + Duration::days(2));
        ids.push(store.upsert_opportunity(&o).await.unwrap().id());
    }
    store
        .apply_action(ids[0], Action::Viewed, now())
        .await
        .unwrap();
    store
        .apply_action(ids[1], Action::Set(sentri_core::Flag::Saved), now())
        .await
        .unwrap();
    store
        .apply_action(ids[2], Action::Set(sentri_core::Flag::Dismissed), now())
        .await
        .unwrap();
    store.schedule_opportunity(ids[3], now()).await.unwrap();
    let with = |statuses: Vec<ItemStatus>| {
        let mut q = FeedQuery {
            statuses,
            sort: SortOrder::Newest,
            ..FeedQuery::default()
        };
        q.view = FeedView::Events;
        q
    };
    let mut new = titles(&store, with(vec![ItemStatus::New])).await;
    new.sort();
    assert_eq!(new, ["Saved", "Scheduled", "Untouched"], "never opened");
    assert_eq!(
        titles(&store, with(vec![ItemStatus::Read])).await,
        ["Seen"],
        "opened at least once"
    );
    let mut either = titles(&store, with(vec![ItemStatus::Saved, ItemStatus::Scheduled])).await;
    either.sort();
    assert_eq!(either, ["Saved", "Scheduled"]);
    assert_eq!(
        titles(&store, with(vec![ItemStatus::Dismissed])).await,
        ["Dismissed"]
    );
    assert_eq!(
        store
            .count_matching(&with(vec![ItemStatus::Scheduled]), now())
            .await
            .unwrap(),
        1
    );
}

#[tokio::test]
async fn source_filter_matches_every_source_an_item_was_seen_in() {
    let store = Store::in_memory().await.unwrap();
    let first = opp("https://e.example/conf", "Conf", Category::Event);
    store.upsert_opportunity(&first).await.unwrap();
    let mut again = first.clone();
    again.source_name = "gdg-lima".into();
    store.upsert_opportunity(&again).await.unwrap();
    let mut other = opp("https://e.example/other", "Other", Category::Event);
    other.source_name = "hack0".into();
    store.upsert_opportunity(&other).await.unwrap();
    let from = |names: &[&str]| FeedQuery {
        source_names: names.iter().map(|n| (*n).to_owned()).collect(),
        ..FeedQuery::default()
    };
    assert_eq!(titles(&store, from(&["gdg-lima"])).await, ["Conf"]);
    assert_eq!(titles(&store, from(&["hack0"])).await, ["Other"]);
    assert_eq!(titles(&store, from(&["nope"])).await, NONE);
}

#[tokio::test]
async fn date_filter_covers_events_deadlines_and_news_in_local_days() {
    use sentri_core::{ContentKind, DateFilter};
    let store = Store::in_memory().await.unwrap();
    let at = |s: &str| chrono::DateTime::parse_from_rfc3339(s).unwrap().to_utc();
    // 21:00 in Lima on 2026-11-13.
    let now = at("2026-11-14T02:00:00Z");
    let mut tonight = opp("https://e.example/1", "Tonight", Category::Meetup);
    tonight.dates.starts_at = Some(at("2026-11-14T01:00:00Z"));
    let mut due_today = opp("https://e.example/2", "Due today", Category::Scholarship);
    due_today.dates.deadline = Some(at("2026-11-13T00:00:00Z")); // date only
    let mut running = opp("https://e.example/3", "Running", Category::Course);
    running.dates.starts_at = Some(at("2026-11-01T00:00:00Z"));
    running.dates.ends_at = Some(at("2026-11-30T00:00:00Z"));
    let mut next_week = opp("https://e.example/4", "Next week", Category::Hackathon);
    next_week.dates.starts_at = Some(at("2026-11-18T15:00:00Z"));
    let mut headline = opp("https://n.example/1", "Story", Category::Other);
    headline.content = ContentKind::News;
    headline.dates.published_at = Some(at("2026-11-13T20:00:00Z"));
    let undated = opp("https://e.example/5", "Undated", Category::Event);
    for o in [tonight, due_today, running, next_week, headline, undated] {
        store.upsert_opportunity(&o).await.unwrap();
    }
    let on = |date: DateFilter| FeedQuery {
        view: FeedView::All,
        date: Some(date),
        utc_offset: -5 * 3600,
        ..FeedQuery::default()
    };
    let sorted = |mut v: Vec<sentri_core::FeedItem>| {
        let mut t: Vec<String> = v.drain(..).map(|i| i.opportunity.title).collect();
        t.sort();
        t
    };
    let today = sorted(store.list(&on(DateFilter::Today), now).await.unwrap());
    assert_eq!(today, ["Due today", "Running", "Story", "Tonight"]);
    let week = sorted(store.list(&on(DateFilter::Next7Days), now).await.unwrap());
    assert!(week.contains(&"Next week".to_owned()));
    let upcoming = sorted(store.list(&on(DateFilter::Upcoming), now).await.unwrap());
    // A date-only deadline stays open until the day ends; tonight's meetup
    // already started.
    assert_eq!(upcoming, ["Due today", "Next week", "Running"]);
}

#[tokio::test]
async fn soonest_orders_by_the_next_date_ahead() {
    let store = Store::in_memory().await.unwrap();
    let days = |n: i64| Some(now() + Duration::days(n));
    let mut event_later = opp("https://e.example/a", "Event in 9 days", Category::Event);
    event_later.dates.starts_at = days(9);
    let mut deadline_soon = opp("https://e.example/b", "Deadline in 2", Category::Hackathon);
    deadline_soon.dates.starts_at = days(20);
    deadline_soon.dates.deadline = days(2);
    let mut past = opp("https://e.example/c", "Past", Category::Event);
    past.dates.starts_at = days(-3);
    let undated = opp("https://e.example/d", "Undated", Category::Event);
    let mut tomorrow = opp("https://e.example/e", "Tomorrow", Category::Event);
    tomorrow.dates.starts_at = days(1);
    for o in [event_later, deadline_soon, past, undated, tomorrow] {
        store.upsert_opportunity(&o).await.unwrap();
    }
    let got = titles(
        &store,
        FeedQuery {
            sort: SortOrder::Soonest,
            ..FeedQuery::default()
        },
    )
    .await;
    assert_eq!(got[..3], ["Tomorrow", "Deadline in 2", "Event in 9 days"]);
    assert_eq!(got.len(), 5, "past and undated items stay, last");
}

#[tokio::test]
async fn kind_filter_mixes_categories_and_news() {
    use sentri_core::{ContentKind, Kind};
    let store = Store::in_memory().await.unwrap();
    let job = opp("https://k.example/job", "Job", Category::Job);
    let meetup = opp("https://k.example/meetup", "Meetup", Category::Meetup);
    let mut headline = opp("https://k.example/news", "Story", Category::Job);
    headline.content = ContentKind::News;
    for o in [job, meetup, headline] {
        store.upsert_opportunity(&o).await.unwrap();
    }
    let of = |kinds: Vec<Kind>| FeedQuery {
        view: FeedView::All,
        kinds,
        sort: SortOrder::Newest,
        ..FeedQuery::default()
    };
    assert_eq!(
        titles(&store, of(vec![Kind::Jobs])).await,
        ["Job"],
        "news is not a job"
    );
    let mut mixed = titles(&store, of(vec![Kind::Events, Kind::News])).await;
    mixed.sort();
    assert_eq!(mixed, ["Meetup", "Story"]);
}

#[tokio::test]
async fn technology_filter_matches_whole_words_in_any_listed_technology() {
    let store = Store::in_memory().await.unwrap();
    for (n, (title, tags)) in [
        ("Rust backend role", vec![]),
        ("Go developer", vec![]),
        ("Google Cloud summit", vec![]),
        ("Platform engineer", vec!["kubernetes"]),
        ("Pottery class", vec![]),
    ]
    .into_iter()
    .enumerate()
    {
        let mut o = opp(&format!("https://t.example/{n}"), title, Category::Job);
        o.tags = tags.into_iter().map(str::to_owned).collect();
        store.upsert_opportunity(&o).await.unwrap();
    }
    let with = |techs: &[&str], text: Option<&str>| FeedQuery {
        technologies: techs.iter().map(|t| (*t).to_owned()).collect(),
        text: text.map(str::to_owned),
        sort: SortOrder::Newest,
        ..FeedQuery::default()
    };
    let mut got = titles(&store, with(&["go", "RUST", "Kubernetes"], None)).await;
    got.sort();
    assert_eq!(
        got,
        ["Go developer", "Platform engineer", "Rust backend role"],
        "any of them, by whole word: go is not Google"
    );
    assert_eq!(
        titles(&store, with(&["rust", "go"], Some("backend"))).await,
        ["Rust backend role"],
        "and the search text still applies"
    );
    assert_eq!(
        store
            .count_matching(&with(&["kubernetes"], None), now())
            .await
            .unwrap(),
        1
    );
    assert_eq!(
        titles(&store, with(&["  "], None)).await.len(),
        5,
        "blank is no filter"
    );
}

#[tokio::test]
async fn worldwide_keeps_items_open_to_anyone() {
    let store = Store::in_memory().await.unwrap();
    let mut anywhere = opp("https://w.example/1", "Remote anywhere", Category::Job);
    anywhere.work_from = vec!["Worldwide".into()];
    let mut latam = opp("https://w.example/2", "Remote LATAM", Category::Job);
    latam.work_from = vec!["LATAM".into()];
    let mut online = opp("https://w.example/3", "Online summit", Category::Event);
    online.location = Some("Anywhere".into());
    let local = opp("https://w.example/4", "Cusco meetup", Category::Event);
    for o in [anywhere, latam, online, local] {
        store.upsert_opportunity(&o).await.unwrap();
    }
    let q = FeedQuery {
        worldwide: true,
        sort: SortOrder::Newest,
        ..FeedQuery::default()
    };
    let mut got = titles(&store, q.clone()).await;
    got.sort();
    assert_eq!(got, ["Online summit", "Remote anywhere"]);
    assert_eq!(store.count_matching(&q, now()).await.unwrap(), 2);
}

#[tokio::test]
async fn category_and_source_orders_group_newest_first_with_stable_ties() {
    let store = Store::in_memory().await.unwrap();
    for (n, (title, category, source, age)) in [
        ("Old job", Category::Job, "b-feed", 3),
        ("New job", Category::Job, "a-feed", 1),
        ("Course", Category::Course, "B-feed", 2),
        ("Event", Category::Event, "a-feed", 0),
    ]
    .into_iter()
    .enumerate()
    {
        let mut o = opp(&format!("https://s.example/{n}"), title, category);
        o.source_name = source.into();
        o.discovered_at = now() - Duration::days(age);
        store.upsert_opportunity(&o).await.unwrap();
    }
    let sorted = |sort| FeedQuery {
        sort,
        ..FeedQuery::default()
    };
    assert_eq!(
        titles(&store, sorted(SortOrder::Category)).await,
        ["Course", "Event", "New job", "Old job"]
    );
    assert_eq!(
        titles(&store, sorted(SortOrder::Source)).await,
        ["Event", "New job", "Course", "Old job"],
        "source names ignore case; newest first within one"
    );
}
