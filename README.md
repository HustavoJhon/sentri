<div align="center">

# SENTRI

### Your personal opportunity radar, in the terminal

**English** · [Español](README.es.md)

**SENTRI** brings scholarships, hackathons, courses, jobs, volunteering,
fellowships, open calls, events, communities and open source projects into a
single feed, scores them against your interests, and lets you decide what to
do with each one.

[![CI](https://github.com/HustavoJhon/sentri/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/HustavoJhon/sentri/actions/workflows/ci.yml)
[![Rust](https://img.shields.io/badge/Rust-1.89%2B-000000?logo=rust&logoColor=white)](https://www.rust-lang.org/)
[![Edition 2024](https://img.shields.io/badge/Edition-2024-1f6feb)](https://doc.rust-lang.org/edition-guide/rust-2024/index.html)
[![SQLite](https://img.shields.io/badge/SQLite-embedded-003B57?logo=sqlite&logoColor=white)](https://www.sqlite.org/)
[![Ratatui](https://img.shields.io/badge/TUI-Ratatui-4E9A06)](https://ratatui.rs/)
[![Status](https://img.shields.io/badge/status-active%20development-fe8019)](docs/roadmap.md)

[What it is](#what-is-sentri) · [Features](#features) ·
[Installation](#installation) · [Usage](#usage) ·
[Terminal images](#terminal-images) · [Architecture](#architecture) ·
[AI usage](#ai-usage) · [Contributing](#feedback-and-contributing)

</div>

![A tour of SENTRI: the Observer awakening, dashboard, Discover, Tech News, Peruvian communities and the calendar](docs/assets/demo/sentri.gif)

<p align="center">
  <sub>Recorded in kitty, so images use the kitty graphics protocol · Gruvbox Dark · usable over SSH without Nerd Fonts</sub>
</p>

---

## What is SENTRI?

Good opportunities are scattered across dozens of places: scholarship
portals, blogs, GitHub, Hacker News, community calendars, job boards and
event directories. They usually arrive late or get lost.

SENTRI is a **personal radar** for that problem. It collects, normalizes and
deduplicates what matters to you, gives each item an **explainable score**, and
shows everything in a fast, private, distraction-free terminal interface.

**Who it is for:** students, developers and tech community members who want
to keep track of opportunities without checking twenty websites. It is built
with the Peruvian and Latin American tech ecosystem in mind (Peruanos.dev,
GDG chapters, Get on Board, hack0.dev), and works just as well anywhere you
can point it at feeds and public sources.

**What it finds:** scholarships, fellowships, exchanges, hackathons and
competitions, courses and trainings, jobs and internships, volunteering, open
calls, conferences, meetups and workshops, calls for speakers, communities,
open source projects and tech news.

It is not another RSS reader or job search engine. It is a personal inbox for
deciding **which opportunity deserves your time**.

### What makes it different

- **Explainable relevance.** Every recommendation shows *why* it ranks where
  it does: matching interests, city, country, modality, travel, deadline and
  the affinity SENTRI learns from your likes and saves.
- **Independent sources.** A failing connector never stops the others; its
  error is recorded and collection goes on.
- **Terminal first.** A Rust + Ratatui interface that works over SSH, even
  from a phone, without Nerd Fonts. Images use Kitty or Sixel graphics when
  the terminal supports them, and colored half blocks everywhere else.
- **Local first.** Your data lives in an embedded SQLite database on your
  machine: no account and no cloud service. Files are created with
  owner-only permissions.
- **External content is untrusted.** The HTTP client blocks SSRF, enforces
  size and time limits, sanitizes text before it reaches the terminal, and
  keeps tokens in environment variables or the system keyring.
- **Your calendar, connected when you want.** A local calendar that can sync
  with Google Calendar (OAuth with PKCE, token in the keyring). It works
  offline, never invents dates, and never writes to Google without asking.

## See it in action

| First run | Dashboard |
|---|---|
| ![First run: the Observer awakens, the setup wizard asks a few questions and the feed fills in live](docs/assets/demo/01-first-run.gif) | ![Dashboard with counters, charts, recommendations, upcoming dates and news](docs/assets/demo/02-dashboard.gif) |
| **Peruvian ecosystem** | **Calendar** |
| ![Communities and calls for speakers from Peru](docs/assets/demo/07-peru-communities.gif) | ![Calendar with month, week, day and agenda views](docs/assets/demo/08-calendar.gif) |

## Features

| | |
|---|---|
| **Unified feed** | Opportunities and news in one place, with filters, search, and sorting by relevance, date or deadline. |
| **Personalized onboarding** | On first run, the Observer ward awakens while SENTRI starts, then a short wizard asks for your GitHub user (optional), country, city, time zone, how far to look and what interests you. Every answer is optional, saved as you go, and editable later. |
| **Rule-based scoring** | Interests, categories, city, country, modality, eligibility, free courses, certificates, prizes, travel and deadlines. No black boxes. |
| **Learned affinity** | Likes, saves, dismissals and applications adjust recommendations by category, tag and kind of opportunity. |
| **Clear interactions** | Like, save, dismiss, interesting, applied, enrolled and completed, with an append-only history. |
| **Add any link** | `sentri add URL` detects the platform, reads public metadata (Open Graph / JSON-LD), and keeps the URL even when the page blocks reading. |
| **Connectors** | RSS/Atom (including Google News, Mastodon, Bluesky and YouTube feeds), iCalendar (Luma, Meetup), GitHub (repositories and *good first issues*), Hacker News, GDG, Devpost, Kaggle, Peruanos.dev, hack0.dev, dev.events, Get on Board, Remotive (remote jobs worldwide) and Himalayas (remote jobs by country and seniority). Ranking favors your city, country and region without hiding the rest of the world; LinkedIn, Indeed, Glassdoor, Wellfound and Jooble stay pending authorization (see `docs/sources.md`). |
| **Cards per kind** | Jobs show salary, modality and skills; events show date, organizer and place; communities show city and links; news shows topic, author and classification. What cards show is configurable. |
| **Rich details** | Description with its paragraphs and lists, key facts, image (with a full-screen viewer), author, notes, edit history and custom fields. |
| **Configurable dashboard** | Choose which widgets and metrics appear, their order, and a detailed or compact layout. |
| **Calendar** | Month, week, day and agenda views; schedule an opportunity's dates without signing up for anything. |
| **GitHub › My Projects** | Your repositories with activity states and their criteria, detected technologies with evidence (detected vs. inferred), a technology profile (recurrent, new, fading, and tiers from predominant to mentioned) and rule-based recommendations that say why. The feed matches that profile against each opportunity (`Match: Rust + PostgreSQL + Remote`), the **Recommended** view gathers what matches you, and `x` excludes a repository or a wrongly detected technology. Read-only, incremental, quota-aware and usable offline. See [docs/github.md](docs/github.md). |
| **GitHub › Explore** | Open source projects to discover: for you, most stars gained this week or month, and similar to each of your repositories — always saying why. |
| **GitHub › Open Source & Contributions** | Projects you star or follow with their activity, releases and cadence; good first issues and help-wanted issues scored against your stack with visible reasons. Follow, ignore, save and notes stay local — your stars are never changed. The optional token lives in the system keyring (`sentri github auth set`). |
| **Declarative configuration** | Profile, interests, scoring weights and sources in a commented `config.toml`, also editable from the TUI. Adding an interest needs no code. |
| **Background daemon** | Periodic collection with a single-instance lock, crash recovery and a systemd unit. |
| **Secure by default** | Private, loopback and cloud metadata IPs are blocked; redirects, content types and sizes are limited; text is sanitized for the terminal. |
| **One binary** | SQLite is built in: no server, external service or database to install. |

## Installation

SENTRI is a single executable. Each [release](https://github.com/HustavoJhon/sentri/releases)
has a ready-made build for every system below: no Rust, Cargo or
administrator rights needed, and once installed it starts without an
internet connection. The installers pick the right build, check its SHA-256
against `SHA256SUMS` and install it for your user.

**Linux and macOS**

```sh
curl -fsSL https://raw.githubusercontent.com/HustavoJhon/sentri/main/install.sh | sh
```

**Windows 10/11** (PowerShell or Windows Terminal)

```powershell
irm https://raw.githubusercontent.com/HustavoJhon/sentri/main/install.ps1 | iex
```

**Android (Termux)**

```sh
pkg upgrade && pkg install curl
curl -fsSL https://raw.githubusercontent.com/HustavoJhon/sentri/main/install.sh | bash
```

Then open a new terminal and run `sentri`. The first run walks you through
setup.

| System | Architectures | Installs to | Status |
|---|---|---|---|
| Linux (Arch, Debian, Ubuntu, Fedora…; glibc ≥ 2.35) | x86_64, aarch64 | `~/.local/bin` | x86_64 used daily on a real machine; aarch64 tested in CI only |
| macOS 11+ | Apple silicon, Intel | `~/.local/bin` | tested in CI only; not yet on a real Mac |
| Windows 10/11 | x86_64 (ARM64 emulated) | `%LOCALAPPDATA%\Programs\sentri\bin` | tested in CI; not yet on a real machine |
| Android (Termux) | aarch64, x86_64 | `$PREFIX/bin` | x86_64 tested in a Termux container; aarch64 not yet on a phone |

Known limits:

- **Termux** has no keyring: Google Calendar sync is not available there,
  and the GitHub token is read from an environment variable (`token_env`).
- **macOS** builds are not signed or notarized. Installed with the installer
  (`curl`) they run normally; a copy downloaded with a browser is blocked by
  Gatekeeper until you run `xattr -d com.apple.quarantine sentri`.
- **Windows, macOS and Termux** have been tested in CI and, for Termux and
  Windows, in a container and under Wine, but not yet on a real computer or
  phone.

What each status means and where your data lives: [docs/platforms.md](docs/platforms.md).

If the install directory is not on your PATH, the installer **asks** before
adding it to your bash, zsh or fish startup files (or, on Windows, your user
PATH); without a terminal to ask in it changes nothing and prints the line to
add. It never touches an existing configuration or database.

| | Linux, macOS, Termux | Windows |
|---|---|---|
| Installed version | `sentri --version` | `sentri --version` |
| Check the installation | `sentri doctor` | `sentri doctor` |
| Update to the latest release | `sentri update` | `sentri update` |
| Install a given version | `curl -fsSL …/install.sh \| sh -s -- --tag v0.10.0` | `& ([scriptblock]::Create((irm …/install.ps1))) -Tag v0.10.0` |
| Uninstall (keeps your data) | `curl -fsSL …/install.sh \| sh -s -- --uninstall` | `& ([scriptblock]::Create((irm …/install.ps1))) -Uninstall` |

`…` stands for `https://raw.githubusercontent.com/HustavoJhon/sentri/main`.
Updates and uninstalls never delete your configuration, database, calendar,
cache or logs. Deleting them takes `--purge` (`-Purge`) and a confirmation.

To install by hand, download your system's archive and `SHA256SUMS` from the
[latest release](https://github.com/HustavoJhon/sentri/releases/latest),
check the sum and copy `sentri` (`sentri.exe`) to a directory on your PATH.
From a clone with Rust 1.89+: `./install.sh` (`.\install.ps1 -Method source`
on Windows), or `cargo install --locked --path crates/sentri-cli`.

Everything else, including the installers' options, offline installs, exit
codes and troubleshooting, is in [docs/installation.md](docs/installation.md);
building from source on each system in [docs/building.md](docs/building.md).

To run without installing:

```sh
cargo run -p sentri-cli --          # opens the TUI
cargo run -p sentri-cli -- --help   # lists the commands
```

### First run

```sh
sentri               # first run: the Observer awakens, then a setup wizard
```

![The Observer awakening: initialization steps, the rotating 3D ward and the event log](docs/assets/demo/00-observer-awakening.gif)

While SENTRI starts, an observation console opens: the Observer, an original
3D ward drawn with terminal characters (depth-shaded, no images), wakes up,
lights up and turns a full 360° with energy rings, a radar sweep and drifting
motes. Around it, the real startup steps (left), an event log of what actually
happened (right) and a status bar with progress, location and local · national
· global discovery. Its eye opens in stages but never ahead of real progress.
It lasts about 7 seconds (`[onboarding] startup_style = "brief"`: ~1.5 s), any
key skips it, and the dashboard loads behind it from the first instant. On the first run, a six-page wizard then asks for:

1. your **GitHub username** (optional; public profile only, never a token);
2. your **location**: ISO country code, city, region and time zone (detected
   from the system);
3. **where to look**: local, national, international, remote, hybrid or in
   person;
4. your **interests**: events, courses, hackathons, scholarships,
   competitions, communities, open source, CFPs, tech news, jobs.

Each page is saved when you continue, so quitting halfway resumes there next
time. Existing configurations are never sent through the wizard; run it again
with `O` in Settings or `sentri onboarding`. The animation can be turned off
with `[onboarding] startup_animation = false` and is replaced by a static
screen when `SENTRI_NO_ANIMATION` is set, and by ASCII when the terminal lacks
Unicode. Details: [docs/onboarding.md](docs/onboarding.md).

On an empty database the TUI starts collecting right away and fills each
section as sources answer. `sentri collect` does the same from the command
line, and `sentri config init` writes the commented configuration (never
overwrites).

## Usage

### Command line

```sh
sentri                                  # opens the TUI
sentri add https://example.com/event    # adds a link with its metadata
sentri feed --view jobs --free --upcoming
sentri search rust --category open_source
sentri search 'tech:react org:acme' --kind jobs --status saved
sentri feed --date week --city Cusco --sort soonest
sentri feed --view recommended --technology rust --global --from 2026-12-01 --to 2026-12-31
sentri show 42                          # details and score explanation
sentri like 42                          # toggles like
sentri save 42
sentri mark 42 applied
sentri schedule 42                      # adds its dates to the calendar
sentri calendar --days 60
sentri calendar auth connect            # optional: link Google Calendar
sentri calendar sync                    # reads changes from Google
sentri calendar add 42                  # review its event, then add it
sentri collect --source hn-front-page
sentri sources
sentri status
sentri terminal                         # explains how this terminal draws images
sentri onboarding                       # run the setup wizard again next start
sentri daemon --interval 120            # continuous collection
sentri backup ~/backups/sentri.db
```

<details>
<summary><b>Main commands</b></summary>

| Command | What it does |
|---|---|
| `sentri` | Opens the TUI. |
| `sentri add URL` | Adds a link and reads its public metadata. |
| `sentri edit ID` | Corrects or completes fields; `--set field=value` and `--reset field`. |
| `sentri feed --view …` | Feed filtered by section: `discover`, `news`, `jobs`, `courses`, `events`, `hackathons`, `scholarships`, `volunteering`, `open-source`, `travel`… |
| `sentri search …` | Searches as in the TUI (`org:`, `place:`, `tag:`, `tech:`, phrases) with the same filters as the feed. |
| `sentri feed …` filters | `--search`, `--technology`, `--country`, `--region`, `--city`, `--remote`, `--global`, `--modality remote\|hybrid\|onsite\|global`, `--language spanish\|english\|any`, `--category`, `--kind`, `--status new\|read\|saved\|…\|upcoming`, `--source <kind or name>`, `--date`, `--from/--to YYYY-MM-DD`, `--sort relevance\|newest\|soonest\|deadline\|interests\|technology\|location\|category\|source\|trending`. They combine; invalid values list the valid ones. |
| `sentri show ID` | Details and relevance explanation. |
| `sentri like/save/dismiss ID` | Toggles an interaction. |
| `sentri mark/unmark ID FLAG` | Status: `applied`, `enrolled`, `completed`, `interesting`… |
| `sentri history` | Recent actions. |
| `sentri calendar` | Calendar entries; `auth`, `sync`, `list`, `create`, `add`, `publish`, `delete`, `open`, `resolve` for Google Calendar ([docs/calendar.md](docs/calendar.md)). |
| `sentri schedule ID` | Adds an opportunity's dates to the calendar. |
| `sentri collect` | Collects now from the enabled sources. |
| `sentri daemon` | Collects in the background (made for systemd). |
| `sentri terminal` | Shows the detected terminal, graphics protocol, image renderer and why. |
| `sentri locate` | Suggests where you are; `--city NAME` or `--save` stores it. |
| `sentri level LEVEL` | Sets your developer level (`trainee`, `junior`, `mid`, `senior`, `lead`), used to rank jobs. |
| `sentri language LANGUAGE` | Shows only `spanish` or only `english` (`any` for both); `--language` does it for one list. |
| `sentri onboarding` | Opens the setup wizard again the next time the TUI starts (answers are kept). |
| `sentri config init/path/check` | Manages and validates the configuration. |
| `sentri doctor` | Checks the installation: binary, PATH, other copies, configuration and data; prints how to update or uninstall. |
| `sentri update` | Updates SENTRI the way it was installed; keeps configuration, database and cache. |
| `sentri clean` | Frees disk space (build files over 5 GB, old images and copies); `--check` only shows it. Your data is kept. |
| `sentri backup FILE` | Consistent copy of the database. |

</details>

### TUI shortcuts

| Key | Action |
|---|---|
| `j` `k` `↓` `↑` | Move |
| `Enter` | Open details (recorded in the history) |
| `Tab` `⇧Tab` `[` `]` | Switch section |
| `1`…`9` `0` | Jump to a section |
| `l` `s` `d` `i` | Like · save · dismiss · interesting |
| `p` `e` `c` | Applied · enrolled · completed |
| `a` | Add to the calendar (review form; it never invents dates) |
| `o` | Open the original link |
| `z` | View the image full screen (`Esc` closes) |
| `n` | Add a link |
| `/` | Search as you type (`org:`, `place:`, `tag:`, `tech:`… fields) |
| `f` | Filter panel: kind, place, modality, language, status, date, source, sort |
| `X` | Clear every filter |
| `:` `Ctrl-p` | Command palette |
| `S` | Change order: relevance, newest, soonest, deadline, interests, location |
| `E` | Edit every field and your notes |
| `v` | Card density |
| `R` | Collect now |
| `?` | Help |
| `q` `Ctrl-c` | Quit |

Shortcuts can be remapped in **Settings › Shortcuts** or `[keys]`. The TUI
adapts to the width: three panes from 110 columns, two from 80, a narrow
section rail from 60, and just the feed on smaller screens. Mouse: wheel to
scroll, click to select, second click to open details. See
[docs/tui.md](docs/tui.md).

## Configuration

| What | Default path (Linux) |
|---|---|
| Configuration | `~/.config/sentri/config.toml` (or `$SENTRI_CONFIG`) |
| Database | `~/.local/share/sentri/sentri.db` |
| Image cache | `~/.cache/sentri/images` |
| Secrets | Environment variables; the configuration only stores their **name** (`token_env`) |

An interest is declared without touching code:

```toml
[[profile.interests]]
name = "Artificial intelligence"
keywords = ["ai", "ia", "machine learning", "llm", "deep learning"]
categories = ["hackathon", "fellowship"]
priority = "high"          # low ×1 · medium ×2 · high ×3
```

The onboarding wizard fills in your profile; you can also edit it by hand
(every field is optional):

```toml
[profile]
country_code = "PE"            # ISO 3166-1 alpha-2; adds "Peru" and "Perú" to matching
home_city = "Your city"
region = "Your region"
timezone = "America/Lima"      # empty: the system time zone
preferred_modalities = ["online", "hybrid", "in_person"]

[discovery]
local = true                   # bonus for your city
national = true                # bonus for your country
international = true           # bonus for opportunities abroad open to you
topics = ["hackathons", "open_source", "jobs"]

[github]
username = "your-github-user"  # profile card and GitHub › My Projects
# token_env = "SENTRI_GITHUB_TOKEN"  # optional: the variable's NAME, never the token
# include_private = false            # private repos need a token too
```

Personalization only reorders the feed: nothing is hidden, international and
remote opportunities stay visible, and every bonus shows its reason
("Takes place in your city", "Matches your interest in Hackathons", "Matches
your projects: Rust (predominant, active: sentri)").

Scoring weights (`home_city`, `travel`, `deadline_soon`, `not_eligible`,
`avoid_keyword`…) are configurable, and every recommendation can be explained
from the TUI or with `sentri show`. Dashboard widgets and card contents are
set in `[dashboard]` and `[cards]`. Everything can also be changed from
**Settings** in the TUI, which keeps your comments and makes a backup before
writing. See [docs/configuration.md](docs/configuration.md).

## Terminal images

SENTRI shows images (event posters, logos, your GitHub avatar) with real
pixels when the terminal supports a graphics protocol, and with colored half
blocks (`▀`, two pixels per cell) everywhere else. Keep `images = "auto"` (the
default): it asks the terminal what it supports when the TUI starts. Rendering
uses [`ratatui-image`](https://github.com/ratatui/ratatui-image) 11.1.

Run `sentri terminal` to see what SENTRI detected in your terminal, what it
is drawing with, and why.

| Terminal | Protocol | What was tested in a real terminal |
|---|---|---|
| foot 1.28 | Sixel | ✅ Detection, details image and avatar drawn in Sixel, startup without a key press |
| Alacritty 0.17 | none (Alacritty supports neither Kitty graphics nor Sixel) | ✅ Detection and half-block fallback |
| tmux 3.8 inside foot, `allow-passthrough on` | Sixel is detected but **not used**: tmux cannot place Sixel images reliably, so `auto` uses half blocks | ✅ Large images and the full-screen viewer drew correctly, but small ones landed in the wrong place; fallback, navigation and clean exit checked |
| tmux without `allow-passthrough` | none: graphics cannot reach the terminal | ✅ Half blocks, no keys lost at startup |
| kitty 0.49 | Kitty graphics protocol (kitty has no Sixel) | ✅ Detection, details image, avatar, full-screen viewer, navigation, redraw after resizing, `sentri terminal` |
| tmux 3.8 inside kitty, `allow-passthrough on` | Kitty graphics protocol, through Unicode placeholders | ✅ Detection, images in the right place, navigation, full-screen viewer, clean exit with no images left behind |
| WezTerm, Ghostty, iTerm2, Konsole, Windows Terminal | depends on the terminal | ⏳ Not tested; `ratatui-image` supports Kitty, Sixel and iTerm2 images |

Notes:

- Resizing was checked in kitty with images on screen (129×66 → 68×39 →
  150×76 columns: images are redrawn at the new size) and in tmux with half
  blocks. Resizing while Sixel images are shown has not been checked.
- Kitty images inside tmux use Unicode placeholders, which tmux keeps in
  place; they need `set -g allow-passthrough on` in `~/.tmux.conf`. SENTRI
  never changes your tmux settings.
- **Seeing blocky images in kitty or foot?** Check `images` in your
  `config.toml`: older configuration files set `images = "halfblock"`, which
  never asks the terminal. SENTRI says so at startup, in Settings and in
  `sentri terminal`; set `images = "auto"` and restart.
- `images = "kitty"`, `"sixel"` or `"iterm2"` forces a protocol (for example
  Sixel inside tmux, at your own risk). `"halfblock"`, `"ascii"` and `"off"`
  never use one.
- Details: [docs/configuration.md](docs/configuration.md#imágenes).

## Architecture

SENTRI is a **modular monolith** in a Cargo workspace. There are no
microservices: the TUI, the CLI and the daemon are adapters that call the same
use cases.

```mermaid
flowchart TD
    subgraph adapters[Adapters]
        TUI[sentri-tui<br/>Ratatui]
        CLI[sentri-cli<br/>Clap]
        DMN[daemon]
    end

    APP[sentri-app<br/>use cases + config]

    subgraph infra[Infrastructure]
        ST[(sentri-storage<br/>SQLite + SQLx)]
        SRC[sentri-sources<br/>connectors + safe HTTP]
    end

    CORE[sentri-core<br/>domain + scoring<br/>no I/O]

    TUI --> APP
    CLI --> APP
    DMN --> APP
    APP --> ST
    APP --> SRC
    ST --> CORE
    SRC --> CORE
```

| Crate | Responsibility |
|---|---|
| `sentri-core` | Domain models, URL normalization and deduplication, interests, rule-based scoring. **No I/O.** |
| `sentri-storage` | SQLite, versioned migrations and repositories. |
| `sentri-sources` | `Connector` trait, connectors, safe HTTP client (anti-SSRF) and metadata extraction. |
| `sentri-app` | TOML configuration and use cases: collect, add links, interact, query the feed and the calendar, Google Calendar sync. |
| `sentri-tui` | Ratatui interface. Talks only to `sentri-app`. |
| `sentri-cli` | The `sentri` binary (Clap): dispatches subcommands and opens the TUI. |

Key rules: `sentri-core` does no I/O; adapters never run SQL or HTTP
directly; external content is validated, truncated and never executed. See
[docs/architecture.md](docs/architecture.md) and the
[architecture decisions](docs/adr/).

## Security and privacy

To report a vulnerability, see [SECURITY.md](SECURITY.md).

- **Anti-SSRF** on every request: only `http`/`https`, only public IPs, DNS
  rebinding filtered, redirects revalidated, system proxies ignored.
- **Limits** on time, size, redirects and `Content-Type`, enforced while
  streaming.
- **Sanitization** of control and bidirectional characters to prevent ANSI
  injection into the terminal. Descriptions keep their paragraphs and lists,
  but HTML is never rendered.
- **Secrets** never live in the repository or in `config.toml`: only in
  environment variables (`token_env`).
- **Personal data** is stored with `0600` permissions (database, WAL and
  backups) in a `0700` directory.
- **No scraping** of restricted platforms and no personal account cookies.
- **Profile display:** IP addresses found in your public GitHub profile
  fields are never shown.
- **Onboarding data stays local:** your location, time zone, scopes and
  interests live only in `config.toml`. Only the GitHub username leaves your
  computer, in anonymous requests to GitHub's public API; logs never include
  your profile. See [docs/privacy.md](docs/privacy.md).
- **GitHub is read-only:** SENTRI never writes to GitHub. An optional token
  is read from the environment variable you name and never stored, logged or
  shown; private repositories are read only with `include_private = true`.

See [docs/security.md](docs/security.md).

## AI usage

SENTRI was built with **heavy use of AI coding assistants** (Claude Code and
OpenCode). The maintainer wrote the specifications, reviewed the changes and
is responsible for the result. **SENTRI itself uses no AI at runtime** and
sends none of your data to AI services: recommendations come from explicit,
explainable rules. Full disclosure: [AI_USAGE.md](AI_USAGE.md).

## Roadmap

| Phase | Content | Status |
|---|---|---|
| 0–4 | Workspace, models, SQLite, search, interactions, TUI | Done |
| 5 | Connectors (RSS/Atom, GitHub, Hacker News, iCalendar, Peruvian ecosystem, Get on Board…) | In progress |
| 6 | Interests, scoring, explanations and personalization | Onboarding profile, scopes and GitHub languages done |
| 7 | Events and Google Calendar (OAuth2) | Done |
| 8–10 | Courses, jobs, professional profile and help with sign-ups | Pending |
| 11 | Daemon, systemd, retries and supervision | Base done |
| 12–13 | Remote access, VPS, Axum API and PWA | Pending |

Details and next steps: [docs/roadmap.md](docs/roadmap.md).

## Development

```sh
./scripts/check.sh   # fmt + clippy (-D warnings) + tests
```

The same script runs in GitHub Actions for `main` and `dev`, together with
builds, tests and smoke tests on Linux arm64, macOS, Windows and Android, and
the installers on bash, zsh, fish, PowerShell 5.1 and 7. Technical
documentation lives in [`docs/`](docs/) and is currently written in Spanish:

| Document | Content |
|---|---|
| [Installation](docs/installation.md) | Installers, PATH, update, removal and troubleshooting |
| [Platforms](docs/platforms.md) | Support matrix, paths, credentials and limits per system |
| [Building](docs/building.md) | Building from source and cross-compiling |
| [Releases](docs/releasing.md) | Versioning, artifacts and the release workflow |
| [Architecture](docs/architecture.md) | Layers, crates and data flow |
| [Configuration](docs/configuration.md) | Profile, interests, scoring, sources, dashboard, cards and images |
| [Sources](docs/sources.md) | Feasibility, policies and implementation order |
| [Security](docs/security.md) | Anti-SSRF, secrets and personal data |
| [TUI](docs/tui.md) | Layout, shortcuts and sections |
| [Daemon](docs/daemon.md) | systemd, guarantees and VPS deployment |
| [Database](docs/database.md) | Model, migrations, backups and permissions |
| [Editing](docs/editing.md) | Detected data vs. manual corrections |
| [Performance](docs/performance.md) | Benchmarks, measured results and how to catch regressions |
| [Calendar](docs/calendar.md) | Views, entries, Google Calendar setup, sync and conflicts |
| [Roadmap](docs/roadmap.md) | Phases and next steps |
| [ADR](docs/adr/) | Architecture decisions |

## Feedback and contributing

SENTRI is in active development and feedback shapes what comes next.

- **Report a bug:** [open an issue](https://github.com/HustavoJhon/sentri/issues/new)
  with what you did, what you expected and what happened. Include your SENTRI
  version or commit, your OS and terminal, and the output of
  `sentri terminal` if the problem involves the display. Remove personal data
  (paths, tokens, IP addresses) from logs and screenshots.
- **Request a feature:** open an issue that describes the use case: what you
  want to do and why. That helps more than a proposed solution.
- **Source integration problems:** if a source stops working or returns wrong
  data, open an issue with the source name from `sentri sources`, the error
  shown there or in `sentri.log` (next to the database), and an example link.
- **Propose a new connector:** open an issue with the platform, how it
  publishes data (official API, RSS/Atom, iCalendar, JSON-LD on public pages),
  whether it needs a token, and its terms of use. SENTRI only uses public,
  permitted access and never scrapes restricted platforms (see
  [docs/sources.md](docs/sources.md) and
  [ADR 0004](docs/adr/0004-no-scraping-of-restricted-platforms.md)).
- **Contribute code** (details in [CONTRIBUTING.md](CONTRIBUTING.md)):
  1. Open an issue first to agree on the change.
  2. Keep changes small and include tests.
  3. Run `./scripts/check.sh` before opening the pull request.

SENTRI is dual-licensed under [MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE),
at your option. Unless you state otherwise, any contribution you submit is
licensed the same way, without additional terms.

---

<div align="center">
  <sub>Made with Rust in Cusco, Peru</sub>
</div>
