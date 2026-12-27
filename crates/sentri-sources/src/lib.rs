//! SENTRI connectors and the safe HTTP client they share.
//!
//! All content obtained here is untrusted: it is size-limited, sanitized by
//! `sentri-core` before storage and never executed.

pub mod connector;
pub mod devevents;
pub mod devpost;
pub mod gdg;
pub mod getonboard;
pub mod github;
pub mod github_api;
pub mod google;
pub mod hack0;
pub mod hackernews;
pub mod himalayas;
pub mod http;
pub mod ical;
pub mod kaggle;
pub mod metadata;
pub mod net;
pub mod peruanos;
pub mod platzi;
pub mod remotive;
pub mod rss;
pub mod tls;

pub use connector::{Connector, Incremental, SourceError, SourceSpec};
pub use github_api::{GitHubApi, SearchPage, StarPage, Starred, Visibility};
pub use http::{FetchError, Fetched, HttpLimits, QuotaResource, RateLimit, SafeClient, Validators};
