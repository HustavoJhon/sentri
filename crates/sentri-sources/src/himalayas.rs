//! Himalayas connector (remote jobs, filtered by country and seniority).
//!
//! Himalayas publishes a public JSON API that works without a key
//! (<https://himalayas.app/docs/remote-jobs-api>, read 2026-12-26). Its
//! documentation asks clients to:
//!
//! - link to the job on Himalayas and name it as the source: SENTRI opens
//!   `applicationLink` unchanged and shows the platform;
//! - show jobs only in their own app, never forward them to other job boards
//!   (SENTRI never publishes anything);
//! - stop showing expired jobs: `expiryDate` is kept as the deadline, so
//!   closed offers sink in the ranking and leave the upcoming views.
//!
//! Configuration:
//! - `url`: optional search endpoint with any documented filter, e.g.
//!   `https://himalayas.app/jobs/api/search?country=PE&employment_type=Intern`.
//!   Without it, jobs open to Peru. A `country` filter includes jobs open to
//!   the whole world.
//! - `query`: optional search terms, sent as `q`. Several separated by `|`
//!   are searched one by one (at most four, one page each).
//! - `target`: optional seniority levels, comma separated (`Entry-level`,
//!   `Mid-level`, `Senior`, `Manager`, `Director`, `Executive`).
//!
//! Gigs that train AI models (data labelling, rating) flood remote searches;
//! they are left out unless the `url` sets `ai_training` itself.

use chrono::{DateTime, Utc};
use sentri_core::{
    CanonicalUrl, Category, Modality, Opportunity, Salary, SalaryPeriod, SourceKind,
};
use serde_json::Value;
use url::Url;

use crate::SafeClient;
use crate::connector::{SourceError, SourceSpec};
use crate::metadata::html_to_text;

pub const ENDPOINT: &str = "https://himalayas.app/jobs/api/search";
const API_PATH: &str = "/jobs/api/search";
const DEFAULT_COUNTRY: &str = "PE";
/// Jobs per page, fixed by the API.
const PAGE_SIZE: usize = 20;
/// Most pages read in one run, whatever `max_items` says.
const MAX_PAGES: usize = 3;
/// Most searches in one run.
pub const MAX_QUERIES: usize = 4;
const SENIORITIES: [&str; 6] = [
    "Entry-level",
    "Mid-level",
    "Senior",
    "Manager",
    "Director",
    "Executive",
];

#[derive(Debug, Clone)]
pub struct Himalayas {
    pub(crate) spec: SourceSpec,
    /// One per search; never empty.
    endpoints: Vec<Url>,
}

/// Validates a comma-separated list of seniority levels.
fn seniorities(list: &str) -> Result<String, String> {
    list.split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| {
            SENIORITIES
                .into_iter()
                .find(|known| known.eq_ignore_ascii_case(s))
                .ok_or_else(|| {
                    format!(
                        "unknown seniority {s:?}; use one of: {}",
                        SENIORITIES.join(", ")
                    )
                })
        })
        .collect::<Result<Vec<_>, _>>()
        .map(|levels| levels.join(","))
}

impl Himalayas {
    pub fn new(spec: SourceSpec) -> Result<Self, SourceError> {
        let config = |e: String| SourceError::Config(format!("{}: {e}", spec.name));
        let set = |v: &Option<String>| {
            v.as_deref()
                .map(str::trim)
                .filter(|v| !v.is_empty())
                .map(str::to_owned)
        };
        let mut endpoint = if let Some(url) = set(&spec.url) {
            let url = Url::parse(&url).map_err(|e| config(e.to_string()))?;
            if !matches!(url.scheme(), "https" | "http")
                || url.path().trim_end_matches('/') != API_PATH
            {
                return Err(config(format!(
                    "url must be the Himalayas search endpoint {ENDPOINT}"
                )));
            }
            url
        } else {
            let mut url = Url::parse(ENDPOINT).map_err(|e| config(e.to_string()))?;
            url.query_pairs_mut()
                .append_pair("country", DEFAULT_COUNTRY);
            url
        };
        if let Some(levels) = set(&spec.target) {
            let levels = seniorities(&levels).map_err(config)?;
            endpoint.query_pairs_mut().append_pair("seniority", &levels);
        }
        if !endpoint.query_pairs().any(|(k, _)| k == "ai_training") {
            endpoint
                .query_pairs_mut()
                .append_pair("ai_training", "hide");
        }
        let mut endpoints: Vec<Url> = spec
            .query
            .as_deref()
            .unwrap_or_default()
            .split('|')
            .map(str::trim)
            .filter(|q| !q.is_empty())
            .take(MAX_QUERIES)
            .map(|search| {
                let mut url = endpoint.clone();
                url.query_pairs_mut().append_pair("q", search);
                url
            })
            .collect();
        if endpoints.is_empty() {
            endpoints.push(endpoint);
        }
        Ok(Self { spec, endpoints })
    }

    pub fn endpoints(&self) -> &[Url] {
        &self.endpoints
    }

    pub async fn fetch(
        &self,
        http: &SafeClient,
        now: DateTime<Utc>,
    ) -> Result<Vec<Opportunity>, SourceError> {
        let pages = if self.endpoints.len() > 1 {
            1
        } else {
            self.spec.max_items.div_ceil(PAGE_SIZE).clamp(1, MAX_PAGES)
        };
        let requests = self
            .endpoints
            .iter()
            .flat_map(|url| (1..=pages).map(move |page| (url, page)));
        let mut jobs: Vec<Opportunity> = Vec::new();
        for (i, (url, page)) in requests.enumerate() {
            let mut url = url.clone();
            if page > 1 {
                url.query_pairs_mut().append_pair("page", &page.to_string());
            }
            let body = match http.get(&url).await {
                Ok(response) => response.body,
                // Keep what the first pages gave; the next run tries again.
                Err(_) if i > 0 => break,
                Err(e) => return Err(e.into()),
            };
            let json: Value =
                serde_json::from_slice(&body).map_err(|e| SourceError::Parse(e.to_string()))?;
            let found = parse_jobs(&json, &self.spec.name, now)?;
            if found.is_empty() && pages > 1 {
                break;
            }
            // Results can shift between pages.
            for job in found {
                if !jobs.iter().any(|j| j.external_id == job.external_id) {
                    jobs.push(job);
                }
            }
        }
        Ok(jobs)
    }
}

fn text<'a>(node: &'a Value, key: &str) -> Option<&'a str> {
    node.get(key)?
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
}

fn list<'a>(node: &'a Value, key: &str) -> impl Iterator<Item = &'a str> {
    node.get(key)
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
}

fn time(node: &Value, key: &str) -> Option<DateTime<Utc>> {
    DateTime::from_timestamp(node.get(key)?.as_i64()?, 0)
}

/// Parses an API response (`{"totalCount": n, "jobs": [...]}`).
pub fn parse_jobs(
    json: &Value,
    source_name: &str,
    now: DateTime<Utc>,
) -> Result<Vec<Opportunity>, SourceError> {
    let jobs = json
        .get("jobs")
        .and_then(Value::as_array)
        .ok_or_else(|| SourceError::Parse("expected a \"jobs\" list".into()))?;
    Ok(jobs
        .iter()
        .filter_map(|job| parse_job(job, source_name, now))
        .collect())
}

fn salary(job: &Value) -> Option<Salary> {
    let amount = |key: &str| job.get(key).and_then(Value::as_u64).filter(|n| *n > 0);
    let (min, max) = (amount("minSalary"), amount("maxSalary"));
    let min = min.or(max)?;
    Some(Salary {
        min: Some(min),
        max: max.filter(|m| *m != min),
        currency: text(job, "currency").map(str::to_owned),
        period: match text(job, "salaryPeriod") {
            Some("hourly") => Some(SalaryPeriod::Hour),
            Some("daily") => Some(SalaryPeriod::Day),
            Some("weekly") => Some(SalaryPeriod::Week),
            Some("monthly") => Some(SalaryPeriod::Month),
            Some("annual") => Some(SalaryPeriod::Year),
            _ => None,
        },
    })
}

fn parse_job(job: &Value, source_name: &str, now: DateTime<Utc>) -> Option<Opportunity> {
    let guid = text(job, "guid")?;
    let url = text(job, "applicationLink").unwrap_or(guid);
    let canonical = CanonicalUrl::parse(url).ok()?;
    let title = text(job, "title")?;
    let mut o = Opportunity::new(
        SourceKind::Himalayas,
        source_name,
        url,
        &canonical,
        title,
        now,
    );
    o.external_id = Some(format!("himalayas:{guid}"));
    let employment = text(job, "employmentType").map(str::to_lowercase);
    o.category = match employment.as_deref() {
        Some("intern") => Category::Internship,
        Some("volunteer") => Category::Volunteering,
        _ if sentri_core::classify::category(title) == Some(Category::Internship) => {
            Category::Internship
        }
        _ => Category::Job,
    };
    // Himalayas only lists remote jobs.
    o.modality = Modality::Online;
    o.author.name = text(job, "companyName").map(str::to_owned);
    o.author.avatar_url = text(job, "companyLogo")
        .filter(|l| l.starts_with("https://"))
        .map(str::to_owned);
    o.summary = text(job, "description")
        .or_else(|| text(job, "excerpt"))
        .map(html_to_text)
        .filter(|s| !s.trim().is_empty());
    o.dates.published_at = time(job, "pubDate");
    o.dates.deadline = time(job, "expiryDate");
    // An empty list means no restriction; a missing one, that it is unknown.
    if job.get("locationRestrictions").is_some_and(Value::is_array) {
        o.work_from = list(job, "locationRestrictions")
            .map(str::to_owned)
            .collect();
        if o.work_from.is_empty() {
            o.work_from.push("Worldwide".into());
        }
    }
    o.salary = salary(job);
    o.tags = vec!["himalayas".into()];
    o.tags.extend(employment.map(|e| e.replace(' ', "-")));
    o.tags.extend(list(job, "seniority").map(str::to_lowercase));
    o.tags.extend(
        list(job, "categories")
            .take(8)
            .map(|c| c.replace('-', " ").to_lowercase()),
    );
    Some(o)
}

#[cfg(test)]
mod tests {
    use super::*;
    use sentri_core::{Eligibility, geo};
    use serde_json::json;

    fn now() -> DateTime<Utc> {
        DateTime::parse_from_rfc3339("2026-12-26T12:00:00Z")
            .unwrap()
            .to_utc()
    }

    fn spec(url: Option<&str>, target: Option<&str>, query: Option<&str>) -> SourceSpec {
        SourceSpec {
            name: "himalayas".into(),
            kind: SourceKind::Himalayas,
            url: url.map(str::to_owned),
            query: query.map(str::to_owned),
            target: target.map(str::to_owned),
            category: None,
            tags: Vec::new(),
            max_items: 40,
            max_age_days: None,
            title_keywords: Vec::new(),
            token: None,
            content: sentri_core::ContentKind::Opportunity,
            stance: None,
        }
    }

    /// Shape of the real API, trimmed (2026-12-26).
    fn sample() -> Value {
        json!({"totalCount": 4, "offset": 0, "limit": 20, "jobs": [
            {
                "title": "Backend Developer (Junior / Semi Senior)",
                "excerpt": "Short text",
                "companyName": "Example Co",
                "companyLogo": "https://cdn-images.himalayas.app/logo",
                "employmentType": "Full Time",
                "minSalary": 1200, "maxSalary": 1200,
                "salaryPeriod": "monthly", "currency": "USD",
                "seniority": ["Entry-level", "Mid-level"],
                "locationRestrictions": ["Argentina", "Peru"],
                "categories": ["Backend-Developer"],
                "description": "<p>Build <b>APIs</b> &amp; tests.</p>",
                "pubDate": 1_797_276_687, "expiryDate": 1_799_857_675,
                "applicationLink": "https://himalayas.app/companies/example/jobs/backend?utm_source=api",
                "guid": "https://himalayas.app/companies/example/jobs/backend"
            },
            {
                "title": "Application Developer", "employmentType": "Intern",
                "minSalary": null, "maxSalary": null, "salaryPeriod": "annual", "currency": null,
                "locationRestrictions": [],
                "guid": "https://himalayas.app/companies/example/jobs/app"
            },
            {
                "title": "Support", "employmentType": "Contractor",
                "locationRestrictions": ["United States"],
                "guid": "https://himalayas.app/companies/example/jobs/support"
            },
            {"title": "No link"}
        ]})
    }

    #[test]
    fn builds_the_endpoint_from_configuration() {
        let c = Himalayas::new(spec(None, None, None)).unwrap();
        assert_eq!(
            c.endpoints()[0].query(),
            Some("country=PE&ai_training=hide")
        );
        let c = Himalayas::new(spec(
            Some("https://himalayas.app/jobs/api/search?country=MX&ai_training=show"),
            Some("entry-level, Mid-level"),
            Some("rust"),
        ))
        .unwrap();
        assert_eq!(
            c.endpoints()[0].query(),
            Some("country=MX&ai_training=show&seniority=Entry-level%2CMid-level&q=rust")
        );
        let c = Himalayas::new(spec(None, None, Some("Rust | Node.js||a|b|c"))).unwrap();
        assert_eq!(c.endpoints().len(), MAX_QUERIES);
        assert!(c.endpoints()[1].query().unwrap().ends_with("q=Node.js"));
    }

    #[test]
    fn rejects_bad_configuration() {
        assert!(Himalayas::new(spec(None, Some("junior"), None)).is_err());
        assert!(Himalayas::new(spec(Some("https://himalayas.app/jobs"), None, None)).is_err());
        assert!(Himalayas::new(spec(Some("file:///jobs/api/search"), None, None)).is_err());
        assert!(Himalayas::new(spec(Some("not a url"), None, None)).is_err());
    }

    #[test]
    fn maps_jobs() {
        let jobs = parse_jobs(&sample(), "himalayas", now()).unwrap();
        assert_eq!(jobs.len(), 3, "items without a link are skipped");

        let dev = &jobs[0];
        assert_eq!(dev.category, Category::Job);
        assert_eq!(dev.modality, Modality::Online);
        assert_eq!(
            dev.original_url,
            "https://himalayas.app/companies/example/jobs/backend?utm_source=api"
        );
        assert_eq!(dev.summary.as_deref(), Some("Build APIs & tests."));
        assert_eq!(dev.work_from, ["Argentina", "Peru"]);
        assert_eq!(
            dev.dates.deadline.unwrap().timestamp(),
            1_799_857_675,
            "the offer closes when Himalayas says it expires"
        );
        let salary = dev.salary.as_ref().unwrap();
        assert_eq!((salary.min, salary.max), (Some(1200), None));
        assert_eq!(salary.period, Some(SalaryPeriod::Month));
        for tag in ["himalayas", "full-time", "entry-level", "backend developer"] {
            assert!(dev.tags.iter().any(|t| t == tag), "{tag}");
        }

        let intern = &jobs[1];
        assert_eq!(intern.category, Category::Internship);
        assert_eq!(intern.work_from, ["Worldwide"]);
        assert_eq!(intern.salary, None);

        let eligible = |o| geo::effective_eligibility(o, Some("PE"));
        assert_eq!(eligible(dev), Eligibility::Open);
        assert_eq!(eligible(intern), Eligibility::Open);
        assert_eq!(eligible(&jobs[2]), Eligibility::NotEligible);
    }

    #[test]
    fn unexpected_payloads_are_errors() {
        assert_eq!(
            parse_jobs(&json!({"jobs": []}), "h", now()).unwrap(),
            Vec::new()
        );
        assert!(parse_jobs(&json!({"error": "rate limited"}), "h", now()).is_err());
    }
}
