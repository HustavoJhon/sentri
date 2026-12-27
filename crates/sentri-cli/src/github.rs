//! `sentri github …`: My Projects, Explore, Open Source and Contributions from the
//! command line. Only `sync` and `auth` (when verifying) touch the
//! network, with `GET` requests; the rest reads or writes SQLite. Nothing
//! is ever written to GitHub.

use anyhow::{Result, bail};
use sentri_app::secrets::{StoreStatus, Token};
use sentri_app::{OssScope, Sentri, SyncMode};
use sentri_core::github::contrib::{self, ContribFilter, ContribSort};
use sentri_core::github::explore::{self, List};
use sentri_core::github::oss::{self, OssFilter, OssSort};
use sentri_core::github::{Activity, Confidence, Mark, RepoFilter, Track, activity, filter};

use crate::cli::{AuthCommand, GithubCommand, SyncScopeArg};

pub async fn run(app: &Sentri, command: GithubCommand) -> Result<()> {
    match command {
        GithubCommand::Sync { list_only, scope } => sync(app, list_only, scope).await?,
        GithubCommand::Auth(command) => auth(app, command).await?,
        GithubCommand::Repos { sort, query } => repos(app, sort.into(), &query.join(" ")).await?,
        GithubCommand::Stack => stack(app).await?,
        GithubCommand::Exclude { kind, name } => exclude(app, kind.into(), &name, true).await?,
        GithubCommand::Include { kind, name } => exclude(app, kind.into(), &name, false).await?,
        GithubCommand::Exclusions => exclusions(app).await?,
        GithubCommand::Insights => insights(app).await?,
        GithubCommand::Explore { list, limit, query } => {
            explore(app, list.into(), limit, &query.join(" ")).await?;
        }
        GithubCommand::OpenSource { sort, query } => {
            open_source(app, sort.into(), &query.join(" ")).await?;
        }
        GithubCommand::Issues { sort, query } => issues(app, sort.into(), &query.join(" ")).await?,
        GithubCommand::Suggest => suggest(app).await?,
        GithubCommand::Follow { repo } => track(app, &repo, Some(Track::Following)).await?,
        GithubCommand::Unfollow { repo } => track(app, &repo, None).await?,
        GithubCommand::Ignore { repo } => track(app, &repo, Some(Track::Ignored)).await?,
        GithubCommand::Note { repo, text } => {
            let repo = app.find_oss_repo(&repo).await?;
            let text = text.join(" ");
            app.note_repo(&repo, Some(text.as_str()).filter(|t| !t.trim().is_empty()))
                .await?;
            println!("Note saved for {}.", repo.full_name);
        }
        GithubCommand::Save { issue } => mark(app, &issue, Some(Mark::Saved)).await?,
        GithubCommand::Dismiss { issue } => mark(app, &issue, Some(Mark::Dismissed)).await?,
        GithubCommand::Unmark { issue } => mark(app, &issue, None).await?,
        GithubCommand::IssueNote { issue, text } => {
            let id = issue_id(app, &issue).await?;
            let text = text.join(" ");
            app.note_issue(id, Some(text.as_str()).filter(|t| !t.trim().is_empty()))
                .await?;
            println!("Note saved for {issue}.");
        }
    }
    Ok(())
}

async fn sync(app: &Sentri, list_only: bool, scope: SyncScopeArg) -> Result<()> {
    let all = scope == SyncScopeArg::All;
    if all || scope == SyncScopeArg::Mine {
        let mode = if list_only {
            SyncMode::ListOnly
        } else {
            SyncMode::Full
        };
        let report = app.sync_github(mode).await?;
        println!("My Projects: {}", report.summary());
        for failure in &report.failed {
            println!("  not analyzed: {failure}");
        }
    }
    for (wanted, oss_scope, name) in [
        (SyncScopeArg::Explore, OssScope::Explore, "Explore"),
        (SyncScopeArg::OpenSource, OssScope::Projects, "Open Source"),
        (
            SyncScopeArg::Contributions,
            OssScope::Contributions,
            "Contributions",
        ),
    ] {
        if all || scope == wanted {
            let report = app.sync_open_source(oss_scope).await?;
            println!("{name}: {}", report.summary(oss_scope));
            for failure in &report.failed {
                println!("  failed: {failure}");
            }
        }
    }
    Ok(())
}

async fn auth(app: &Sentri, command: AuthCommand) -> Result<()> {
    match command {
        AuthCommand::Status { check } => auth_status(app, check).await?,
        AuthCommand::Set { no_verify } => {
            if app.github_account().is_none() {
                bail!("set [github] username first: the keyring entry is stored per account");
            }
            let Some(text) = sentri_tui::prompt::read_hidden("GitHub token (input hidden): ")?
            else {
                bail!("cancelled; nothing stored");
            };
            let Some(token) = Token::new(&text) else {
                bail!("that does not look like a token (empty, too long or with spaces)");
            };
            drop(text);
            if !no_verify {
                let check = app
                    .check_github_token(Some(&token))
                    .await
                    .map_err(|e| anyhow::anyhow!("GitHub did not accept the token: {e}"))?;
                let login = check.login.unwrap_or_default();
                println!("GitHub accepted the token for {login}.");
                if app
                    .github_account()
                    .is_some_and(|a| !a.eq_ignore_ascii_case(&login))
                {
                    println!(
                        "Note: it belongs to {login}, not to the configured username; \
                         only public data of the configured account is read."
                    );
                }
            }
            let account = app.store_github_token(&token).await?;
            println!("Stored in the system keyring for {account}.");
            let status = app.github_token(false).await.status;
            if let Some(sentri_app::secrets::TokenSource::Env(name)) = status.source {
                println!("Note: {name} is set and takes precedence over the keyring.");
            }
        }
        AuthCommand::Remove => {
            if app.remove_github_token().await? {
                println!("Removed the token from the system keyring.");
            } else {
                println!("No token stored in the system keyring.");
            }
            println!("Revoke it on GitHub too if it is no longer needed.");
        }
    }
    Ok(())
}

async fn auth_status(app: &Sentri, check: bool) -> Result<()> {
    let config = app.config();
    let resolved = app.github_token(false).await;
    let status = &resolved.status;
    match &status.variable {
        Some(name) => println!(
            "token_env:  {name} ({})",
            if config.github.token().is_some() {
                "set"
            } else {
                "not set"
            }
        ),
        None => println!("token_env:  not configured"),
    }
    let keyring = match app.secrets().status().await {
        StoreStatus::Available => "available".to_owned(),
        StoreStatus::Locked => "locked (unlock your desktop session)".to_owned(),
        StoreStatus::Unavailable(why) => format!("unavailable: {why}"),
    };
    println!("keyring:    {keyring}");
    if let Some(problem) = &status.keyring_problem {
        println!("            {problem}");
    }
    match &status.source {
        Some(source) => println!("in use:     {} (token never shown)", source.describe()),
        None => println!("in use:     none — public data only, 60 requests/hour"),
    }
    println!("precedence: token_env variable, then system keyring");
    if check {
        let result = app.check_github_token(resolved.token.as_ref()).await?;
        if let Some(login) = &result.login {
            println!("GitHub:     token of {login}");
        }
        for (name, quota) in [("core", result.core), ("search", result.search)] {
            if let Some(q) = quota {
                println!(
                    "{name:<11} {}/{} left, resets {}",
                    q.remaining,
                    q.limit,
                    q.reset.format("%H:%M UTC")
                );
            }
        }
    }
    Ok(())
}

async fn explore(app: &Sentri, list: List, limit: usize, query: &str) -> Result<()> {
    let view = app.open_source().await?;
    if view.account.is_none() {
        println!("No [github] username configured (sentri config path shows the file).");
        return Ok(());
    }
    if view.explore_sync.synced_at.is_none() {
        println!("Not synced yet: run `sentri github sync --scope explore`.");
        return Ok(());
    }
    let parsed = OssFilter::parse(query);
    let picks: Vec<_> = explore::list(&view.picks, list)
        .into_iter()
        .filter(|p| parsed.matches(&p.repo, view.now))
        .collect();
    println!("{} · {} · {}", list.label(), list.order(), picks.len());
    for p in picks.into_iter().take(limit) {
        let repo = &p.repo.repo;
        let mark = if p.repo.following() { "●" } else { " " };
        println!(
            "{mark} {:<36} ★{:<7} {:<11} {}",
            repo.full_name,
            repo.stars,
            repo.language.as_deref().unwrap_or("-"),
            explore::gains(p)
        );
        if let Some(description) = &repo.description {
            println!("    {description}");
        }
        if list == List::ForYou {
            for f in &p.score.factors {
                println!("    {:+} {}", f.points, f.text);
            }
        } else if let Some(s) = &p.similar {
            println!("    like your {}: {}", s.project, s.shared.join(", "));
        }
        println!("    {}", repo.html_url);
    }
    Ok(())
}

async fn open_source(app: &Sentri, sort: OssSort, query: &str) -> Result<()> {
    let view = app.open_source().await?;
    if view.account.is_none() {
        println!("No [github] username configured (sentri config path shows the file).");
        return Ok(());
    }
    if view.stars_sync.synced_at.is_none() {
        println!("Not synced yet: run `sentri github sync --scope open-source`.");
    }
    let parsed = OssFilter::parse(query);
    let mut list: Vec<_> = view
        .repos
        .iter()
        .filter(|r| parsed.matches(r, view.now))
        .collect();
    oss::sort(&mut list, sort);
    for r in list {
        let mark = if r.following() {
            "●"
        } else if r.ignored() {
            "×"
        } else {
            " "
        };
        println!(
            "{mark} {:<36} {:<22} ★{:<6} {:<11} {}",
            r.repo.full_name,
            r.pulse(view.now).label(),
            r.repo.stars,
            r.repo.language.as_deref().unwrap_or("-"),
            oss::activity_line(r, view.now)
        );
        if let Some(note) = &r.tracking.note {
            println!("    note: {note}");
        }
    }
    Ok(())
}

async fn issues(app: &Sentri, sort: ContribSort, query: &str) -> Result<()> {
    let view = app.open_source().await?;
    if view.account.is_none() {
        println!("No [github] username configured (sentri config path shows the file).");
        return Ok(());
    }
    if view.issues_sync.synced_at.is_none() {
        println!("Not synced yet: run `sentri github sync --scope contributions`.");
    }
    let parsed = ContribFilter::parse(query);
    let mut list: Vec<_> = view
        .contributions
        .iter()
        .filter(|s| {
            let c = &s.contribution;
            (contrib::listable(c) || c.saved())
                && (parsed.wants_dismissed() || !c.dismissed())
                && parsed.matches(c, &s.score, view.relation(&c.issue.repo), view.now)
        })
        .map(|s| (&s.contribution, &s.score))
        .collect();
    contrib::sort(&mut list, sort);
    for (c, m) in list {
        let i = &c.issue;
        let mark = if c.saved() { "♥" } else { " " };
        println!(
            "{mark} {:>3} pts  {}#{}  {}",
            m.points, i.repo, i.number, i.title
        );
        println!(
            "    {} · {}",
            contrib::facts(c, view.now),
            i.labels.join(", ")
        );
        for f in &m.factors {
            println!("    {:+} {}", f.points, f.text);
        }
        for n in &m.notes {
            println!("    note: {n}");
        }
        println!("    {}", i.url);
    }
    println!("Points add up fixed reasons (see docs/github.md); they are not a probability.");
    Ok(())
}

async fn suggest(app: &Sentri) -> Result<()> {
    let view = app.open_source().await?;
    if view.suggestions.is_empty() {
        println!("No suggestion: no rule found evidence in your stars and issues.");
    }
    for r in &view.suggestions {
        println!("[{}] {}", r.rule.label(), r.title);
        println!("  why: {}", r.why);
        for e in &r.evidence {
            println!("  evidence: {e}");
        }
        if !r.techs.is_empty() {
            println!("  matches: {}", r.techs.join(", "));
        }
        if let Some(a) = &r.activity {
            println!("  activity: {a}");
        }
        println!("  action: {}", r.action);
    }
    Ok(())
}

async fn track(app: &Sentri, name: &str, track: Option<Track>) -> Result<()> {
    let repo = app.find_oss_repo(name).await?;
    app.track_repo(&repo, track).await?;
    let what = match track {
        Some(Track::Following) => "Following",
        Some(Track::Ignored) => "Ignoring",
        None => "No longer tracking",
    };
    println!(
        "{what} {} (in SENTRI only; GitHub stars unchanged).",
        repo.full_name
    );
    Ok(())
}

async fn issue_id(app: &Sentri, reference: &str) -> Result<i64> {
    let view = app.open_source().await?;
    match view.issue(reference) {
        Some(s) => Ok(s.contribution.issue.id),
        None => bail!(
            "no stored issue {reference:?}: use owner/name#number or the id shown by `sentri github issues`"
        ),
    }
}

async fn mark(app: &Sentri, reference: &str, mark: Option<Mark>) -> Result<()> {
    let id = issue_id(app, reference).await?;
    app.mark_issue(id, mark).await?;
    let what = match mark {
        Some(Mark::Saved) => "Saved",
        Some(Mark::Dismissed) => "Dismissed",
        None => "Cleared",
    };
    println!("{what} {reference}.");
    Ok(())
}

async fn view(app: &Sentri) -> Result<Option<sentri_app::ProjectsView>> {
    let view = app.github_projects().await?;
    if view.account.is_none() {
        println!("No [github] username configured (sentri config path shows the file).");
        return Ok(None);
    }
    if view.sync.listed_at.is_none() {
        println!("Not synced yet: run `sentri github sync`.");
    }
    Ok(Some(view))
}

async fn repos(app: &Sentri, sort: sentri_core::github::RepoSort, query: &str) -> Result<()> {
    let Some(view) = view(app).await? else {
        return Ok(());
    };
    let parsed = RepoFilter::parse(query);
    let mut list: Vec<_> = view
        .projects
        .iter()
        .filter(|p| parsed.matches(p, view.now))
        .collect();
    filter::sort(&mut list, sort);
    for p in list {
        let state = Activity::of(&p.repo, view.now);
        let pushed = activity::days_since_push(&p.repo, view.now)
            .map_or_else(|| "never pushed".into(), |d| format!("pushed {d}d ago"));
        let techs: Vec<&str> = p
            .technologies()
            .iter()
            .filter(|d| d.confidence == Confidence::Detected)
            .map(|d| d.name.as_str())
            .take(6)
            .collect();
        println!(
            "{:<32} {:<19} ★{:<5} {:<12} {}",
            p.repo.full_name,
            state.label(),
            p.repo.stars,
            p.repo.language.as_deref().unwrap_or("-"),
            pushed
        );
        if !techs.is_empty() {
            println!("    {}", techs.join(", "));
        }
    }
    Ok(())
}

async fn stack(app: &Sentri) -> Result<()> {
    let Some(view) = view(app).await? else {
        return Ok(());
    };
    let s = &view.stack;
    println!(
        "Languages (share of code bytes in {} analyzed of {} own repositories):",
        s.analyzed, s.repos
    );
    for l in s.languages.iter().filter(|l| l.bytes > 0).take(10) {
        println!(
            "  {:<14} {:>3}.{}%  primary in {} repos",
            l.name,
            l.permille / 10,
            l.permille % 10,
            l.primary_in
        );
    }
    let names = |ids: &[String]| -> String {
        let list: Vec<&str> = ids
            .iter()
            .filter_map(|id| s.tech(id))
            .map(|t| t.name.as_str())
            .collect();
        if list.is_empty() {
            "none".into()
        } else {
            list.join(", ")
        }
    };
    println!("Recurrent (detected in 2+ repos): {}", names(&s.recurrent));
    println!(
        "New (only in repos from the last 6 months): {}",
        names(&s.emerging)
    );
    println!(
        "Fading (no push for a year where used): {}",
        names(&s.fading)
    );
    for t in &s.technologies {
        println!(
            "  {:<22} {:<15} detected in {:<3} inferred in {}",
            t.name,
            t.kind.label(),
            t.detected_in.len(),
            t.inferred_in.len()
        );
    }
    println!();
    println!("What the feed matches (tier · repositories · some of them):");
    for t in &view.profile.techs {
        println!(
            "  {:<22} {:<15} {:>2}  {}{}",
            t.name,
            t.tier.label(),
            t.repos,
            t.projects.join(", "),
            if t.active { "  (active)" } else { "" }
        );
    }
    if !view.exclusions.is_empty() {
        println!("Excluded: see `sentri github exclusions`.");
    }
    println!("Counts are repositories, not experience.");
    Ok(())
}

async fn exclude(
    app: &Sentri,
    kind: sentri_app::ExclusionKind,
    name: &str,
    excluded: bool,
) -> Result<()> {
    if kind == sentri_app::ExclusionKind::Repo && !name.contains('/') {
        bail!("name the repository as owner/name");
    }
    let changed = app.set_github_exclusion(kind, name, excluded).await?;
    let what = match (changed, excluded) {
        (false, true) => "was already excluded",
        (false, false) => "was not excluded",
        (true, true) => "is now left out of the analysis and recommendations",
        (true, false) => "counts again",
    };
    println!("{name} {what}.");
    Ok(())
}

async fn exclusions(app: &Sentri) -> Result<()> {
    let ex = app.github_exclusions().await?;
    if ex.is_empty() {
        println!("Nothing excluded.");
        return Ok(());
    }
    for repo in &ex.repos {
        println!("repo  {repo}");
    }
    for tech in &ex.techs {
        println!("tech  {tech}");
    }
    println!("`sentri github include repo|tech NAME` counts one again.");
    Ok(())
}

async fn insights(app: &Sentri) -> Result<()> {
    let Some(view) = view(app).await? else {
        return Ok(());
    };
    if view.recommendations.is_empty() {
        println!("No recommendation: no rule found evidence in your repositories.");
    }
    for r in &view.recommendations {
        println!("[{}] {}", r.rule.label(), r.title);
        println!("  why: {}", r.why);
        for e in &r.evidence {
            println!("  evidence: {e}");
        }
        println!("  action: {}", r.action);
        if let Some(link) = &r.search {
            println!("  search: sentri search '{}'", link.text);
        }
    }
    Ok(())
}
