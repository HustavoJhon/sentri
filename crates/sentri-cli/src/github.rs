//! `sentri github …`: My Projects from the command line. Only `sync`
//! touches the network; the rest reads SQLite.

use anyhow::Result;
use sentri_app::{Sentri, SyncMode};
use sentri_core::github::{Activity, Confidence, RepoFilter, activity, filter};

use crate::cli::GithubCommand;

pub async fn run(app: &Sentri, command: GithubCommand) -> Result<()> {
    match command {
        GithubCommand::Sync { list_only } => {
            let mode = if list_only {
                SyncMode::ListOnly
            } else {
                SyncMode::Full
            };
            let report = app.sync_github(mode).await?;
            println!("Synced: {}", report.summary());
            for failure in &report.failed {
                println!("  not analyzed: {failure}");
            }
        }
        GithubCommand::Repos { sort, query } => repos(app, sort.into(), &query.join(" ")).await?,
        GithubCommand::Stack => stack(app).await?,
        GithubCommand::Insights => insights(app).await?,
    }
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
    println!("Counts are repositories, not experience.");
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
