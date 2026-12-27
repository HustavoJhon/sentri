//! Remotive connector (remote jobs from anywhere).
//!
//! Remotive publishes a public, unauthenticated JSON API
//! (<https://remotive.com/api/remote-jobs>, documented at
//! <https://github.com/remotive-com/remote-jobs-api>). Its terms, repeated in
//! every response, ask clients to:
//!
//! - link back to the Remotive URL **and** name Remotive as the source:
//!   SENTRI keeps `url` as the original link and shows the platform;
//! - not submit the jobs to third-party job sites (SENTRI never publishes
//!   anything);
//! - request the data at most about four times a day: see
//!   [`SourceKind::min_interval_minutes`], which collection enforces even
//!   when a refresh is requested by hand.
//!
//! The public feed is delayed by 24 hours and, as observed on 2026-11-29,
//! returns a small sample (16 jobs) whatever `category` or `limit` say.
//!
//! Configuration:
//! - `target`: optional Remotive category slug (`software-development`,
//!   `data`, `devops`…), sent as `category`.
//! - `query`: optional search terms, sent as `search`.
//! - `url`: optional full endpoint whose path ends in `/api/remote-jobs`
//!   (tests and mirrors).
//!
//! Each job states where candidates may live (`candidate_required_location`,
//! e.g. "Americas, LATAM" or "USA"): it is kept as published in
//! `work_from`, so a remote job restricted to one country is never shown as
//! open to everyone. Remotive does not publish an office location.

use chrono::{DateTime, NaiveDateTime, Utc};
use sentri_core::{CanonicalUrl, Category, Modality, Opportunity, Salary, SourceKind};
use serde_json::Value;
use url::Url;

use crate::SafeClient;
use crate::connector::{SourceError, SourceSpec};
use crate::metadata::html_to_text;

pub const ENDPOINT: &str = "https://remotive.com/api/remote-jobs";
const API_PATH: &str = "/api/remote-jobs";
/// Remotive documents salaries as "usually a yearly salary range, in USD";
/// only the currency of a bare `$` is taken from that, never the period.
const DOLLAR: &str = "USD";

#[derive(Debug, Clone)]
pub struct Remotive {
    pub(crate) spec: SourceSpec,
    endpoint: Url,
}

fn slug_ok(s: &str) -> bool {
    !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
}

impl Remotive {
    pub fn new(spec: SourceSpec) -> Result<Self, SourceError> {
        let config = |e: String| SourceError::Config(format!("{}: {e}", spec.name));
        let mut endpoint = match spec.url.as_deref().map(str::trim).filter(|u| !u.is_empty()) {
            Some(url) => {
                let url = Url::parse(url).map_err(|e| config(e.to_string()))?;
                if !matches!(url.scheme(), "https" | "http")
                    || !url.path().trim_end_matches('/').ends_with(API_PATH)
                {
                    return Err(config(format!(
                        "url must be the Remotive API endpoint {ENDPOINT}"
                    )));
                }
                url
            }
            None => Url::parse(ENDPOINT).map_err(|e| config(e.to_string()))?,
        };
        if let Some(category) = spec
            .target
            .as_deref()
            .map(str::trim)
            .filter(|t| !t.is_empty())
        {
            let category = category.to_ascii_lowercase();
            if !slug_ok(&category) {
                return Err(config(format!("invalid category {category:?}")));
            }
            endpoint
                .query_pairs_mut()
                .append_pair("category", &category);
        }
        if let Some(search) = spec
            .query
            .as_deref()
            .map(str::trim)
            .filter(|q| !q.is_empty())
        {
            endpoint.query_pairs_mut().append_pair("search", search);
        }
        endpoint
            .query_pairs_mut()
            .append_pair("limit", &spec.max_items.max(1).to_string());
        Ok(Self { spec, endpoint })
    }

    pub fn endpoint(&self) -> &Url {
        &self.endpoint
    }

    pub async fn fetch(
        &self,
        http: &SafeClient,
        now: DateTime<Utc>,
    ) -> Result<Vec<Opportunity>, SourceError> {
        let page = http.get(&self.endpoint).await?;
        let json: Value =
            serde_json::from_slice(&page.body).map_err(|e| SourceError::Parse(e.to_string()))?;
        parse_jobs(&json, &self.spec.name, now)
    }
}

fn text<'a>(node: &'a Value, key: &str) -> Option<&'a str> {
    node.get(key)?
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
}

/// Parses an API response (`{"job-count": n, "jobs": [...]}`).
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

fn parse_job(job: &Value, source_name: &str, now: DateTime<Utc>) -> Option<Opportunity> {
    let id = match job.get("id")? {
        Value::Number(n) => n.to_string(),
        Value::String(s) if !s.trim().is_empty() => s.trim().to_owned(),
        _ => return None,
    };
    let url = text(job, "url")?;
    let canonical = CanonicalUrl::parse(url).ok()?;
    let title = text(job, "title")?;
    let mut o = Opportunity::new(
        SourceKind::Remotive,
        source_name,
        url,
        &canonical,
        title,
        now,
    );
    o.external_id = Some(format!("remotive:{id}"));
    let job_type = text(job, "job_type").map(str::to_ascii_lowercase);
    o.category = if job_type.as_deref() == Some("internship")
        || sentri_core::classify::category(title) == Some(Category::Internship)
    {
        Category::Internship
    } else {
        Category::Job
    };
    // Remotive only lists remote jobs.
    o.modality = Modality::Online;
    o.author.name = text(job, "company_name").map(str::to_owned);
    o.author.avatar_url = text(job, "company_logo_url")
        .or_else(|| text(job, "company_logo"))
        .filter(|l| l.starts_with("https://"))
        .map(str::to_owned);
    o.summary = text(job, "description")
        .map(html_to_text)
        .filter(|s| !s.trim().is_empty());
    o.dates.published_at = text(job, "publication_date").and_then(parse_date);
    o.work_from = text(job, "candidate_required_location")
        .map(|places| {
            places
                .split(',')
                .map(str::trim)
                .filter(|p| !p.is_empty())
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default();
    o.salary = text(job, "salary").and_then(|s| Salary::parse(s, Some(DOLLAR)));
    o.tags = vec!["remotive".into()];
    if let Some(kind) = job_type.as_deref() {
        o.tags.push(kind.replace('_', "-"));
    }
    if let Some(category) = text(job, "category") {
        o.tags.push(category.to_lowercase());
    }
    if let Some(tags) = job.get("tags").and_then(Value::as_array) {
        o.tags
            .extend(tags.iter().filter_map(Value::as_str).map(str::to_lowercase));
    }
    Some(o)
}

/// `2026-11-25T11:26:35`. Remotive does not state an offset; UTC is assumed.
fn parse_date(s: &str) -> Option<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(s)
        .map(|d| d.to_utc())
        .ok()
        .or_else(|| {
            NaiveDateTime::parse_from_str(s, "%Y-%m-%dT%H:%M:%S")
                .ok()
                .map(|d| d.and_utc())
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use sentri_core::{SalaryPeriod, geo};
    use serde_json::json;

    fn now() -> DateTime<Utc> {
        DateTime::parse_from_rfc3339("2026-11-29T12:00:00Z")
            .unwrap()
            .to_utc()
    }

    fn spec(url: Option<&str>, target: Option<&str>, query: Option<&str>) -> SourceSpec {
        SourceSpec {
            name: "remotive".into(),
            kind: SourceKind::Remotive,
            url: url.map(str::to_owned),
            query: query.map(str::to_owned),
            target: target.map(str::to_owned),
            category: None,
            tags: Vec::new(),
            max_items: 50,
            max_age_days: None,
            title_keywords: Vec::new(),
            token: None,
            content: sentri_core::ContentKind::Opportunity,
            stance: None,
        }
    }

    /// Shape of the real API, trimmed (2026-11-29).
    fn sample() -> Value {
        json!({
            "00-warning": "This API is provided as is.",
            "0-legal-notice": "Please link back to the URL found on Remotive AND mention Remotive as a source.",
            "job-count": 3,
            "total-job-count": 3,
            "jobs": [
                {
                    "id": 2_091_179,
                    "url": "https://remotive.com/remote-jobs/software-development/wordpress-theme-plugin-dev",
                    "title": "WordPress Theme & Plugin Developer",
                    "company_name": "Steward Web Development",
                    "company_logo": "https://remotive.com/job/2091179/logo",
                    "category": "Software Development",
                    "tags": ["fullstack", "wordpress"],
                    "job_type": "contract",
                    "publication_date": "2026-11-24T10:31:32",
                    "candidate_required_location": "Americas, LATAM, Canada, USA timezones",
                    "salary": "$57K - $67K",
                    "description": "<p>Build <b>themes</b> &amp; plugins.</p>"
                },
                {
                    "id": 2_091_177,
                    "url": "https://remotive.com/remote-jobs/all-others/content-reviewer-united-states-20911",
                    "title": "Content Reviewer - United States",
                    "company_name": "TELUS Digital",
                    "category": "All others",
                    "tags": [],
                    "job_type": "part_time",
                    "publication_date": "2026-11-19T14:58:42",
                    "candidate_required_location": "USA",
                    "salary": "$14/hour",
                    "description": ""
                },
                {
                    "id": 3,
                    "url": "https://remotive.com/remote-jobs/data/data-intern-3",
                    "title": "Data Intern",
                    "job_type": "internship",
                    "candidate_required_location": "",
                    "salary": ""
                },
                {"id": 4, "title": "No URL"},
                {"url": "https://remotive.com/remote-jobs/x", "title": "No id"}
            ]
        })
    }

    #[test]
    fn builds_the_endpoint_from_configuration() {
        let c = Remotive::new(spec(None, Some("software-development"), Some("rust"))).unwrap();
        assert_eq!(
            c.endpoint().as_str(),
            "https://remotive.com/api/remote-jobs?category=software-development&search=rust&limit=50"
        );
        let c = Remotive::new(spec(None, None, None)).unwrap();
        assert_eq!(c.endpoint().query(), Some("limit=50"));
        assert!(
            Remotive::new(spec(Some("http://127.0.0.1:9/api/remote-jobs"), None, None)).is_ok()
        );
    }

    #[test]
    fn rejects_bad_configuration() {
        assert!(Remotive::new(spec(None, Some("../admin"), None)).is_err());
        assert!(Remotive::new(spec(Some("https://remotive.com/jobs"), None, None)).is_err());
        assert!(Remotive::new(spec(Some("file:///api/remote-jobs"), None, None)).is_err());
        assert!(Remotive::new(spec(Some("not a url"), None, None)).is_err());
    }

    #[test]
    fn maps_jobs_with_candidate_locations_and_salary() {
        let jobs = parse_jobs(&sample(), "remotive", now()).unwrap();
        assert_eq!(jobs.len(), 3, "items without id or URL are skipped");

        let wp = &jobs[0];
        assert_eq!(wp.source, SourceKind::Remotive);
        assert_eq!(wp.external_id.as_deref(), Some("remotive:2091179"));
        assert_eq!(wp.category, Category::Job);
        assert_eq!(wp.modality, Modality::Online);
        assert_eq!(wp.author.name.as_deref(), Some("Steward Web Development"));
        assert_eq!(
            wp.author.avatar_url.as_deref(),
            Some("https://remotive.com/job/2091179/logo")
        );
        assert_eq!(
            wp.original_url,
            "https://remotive.com/remote-jobs/software-development/wordpress-theme-plugin-dev"
        );
        assert_eq!(wp.summary.as_deref(), Some("Build themes & plugins."));
        assert_eq!(
            wp.work_from,
            ["Americas", "LATAM", "Canada", "USA timezones"]
        );
        assert_eq!(wp.location, None, "Remotive publishes no office location");
        let salary = wp.salary.as_ref().unwrap();
        assert_eq!((salary.min, salary.max), (Some(57_000), Some(67_000)));
        assert_eq!(salary.currency.as_deref(), Some("USD"));
        assert_eq!(salary.period, None, "the period is not invented");
        assert_eq!(
            wp.dates.published_at.unwrap().to_rfc3339(),
            "2026-11-24T10:31:32+00:00"
        );
        assert!(wp.tags.contains(&"remotive".to_owned()));
        assert!(wp.tags.contains(&"contract".to_owned()));
        assert!(wp.tags.contains(&"software development".to_owned()));
        assert_eq!(
            geo::effective_eligibility(wp, Some("PE")),
            sentri_core::Eligibility::Open
        );

        let usa = &jobs[1];
        assert_eq!(usa.work_from, ["USA"]);
        assert_eq!(
            geo::effective_eligibility(usa, Some("PE")),
            sentri_core::Eligibility::NotEligible,
            "remote but restricted to the USA"
        );
        assert_eq!(
            usa.salary.as_ref().unwrap().period,
            Some(SalaryPeriod::Hour)
        );
        assert_eq!(usa.summary, None);
        assert!(usa.tags.contains(&"part-time".to_owned()));

        let intern = &jobs[2];
        assert_eq!(intern.category, Category::Internship);
        assert_eq!(intern.work_from, Vec::<String>::new());
        assert_eq!(intern.salary, None);
        assert_eq!(intern.author.name, None);
        assert_eq!(
            geo::effective_eligibility(intern, Some("PE")),
            sentri_core::Eligibility::Unknown
        );
    }

    #[test]
    fn empty_and_unexpected_payloads() {
        assert_eq!(
            parse_jobs(&json!({"jobs": []}), "r", now()).unwrap(),
            Vec::new()
        );
        assert!(parse_jobs(&json!({"error": "rate limited"}), "r", now()).is_err());
        assert!(parse_jobs(&json!([]), "r", now()).is_err());
    }
}
