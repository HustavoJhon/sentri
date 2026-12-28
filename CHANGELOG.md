# Changelog

All notable changes to SENTRI are recorded here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and the project uses
[Semantic Versioning](https://semver.org/). Until 1.0.0, a minor version may
change the configuration, the database schema (always through migrations
that keep your data) or command-line options.

Versions before 0.10.0 were never tagged or published: they are reconstructed
from the milestones merged into `main`, so the history reads in steps.
The first published release is `v0.10.0`.

## [Unreleased]

### Added

- GitHub › Explore: open source projects to discover. For you (with the
  reasons), most stars gained this week or this month (GitHub Trending, also
  for your main languages) and similar to each of your repositories. Also
  `sentri github explore`. New configurations include the weekly list in the
  Open Source view (`github` source, `target = "trending"`), which starts
  with the projects that gained most stars this week and says how many
  (order "stars this week", `--sort trending`). That view ignores the language
  preference, since most projects are described in English.
- Automatic updates for installations built from a checkout
  (`[updates] auto = true`, off by default): opening SENTRI fetches the
  branch, installs new commits in the background and uses them from the next
  start. Uncommitted changes and diverged branches are never touched.
- `sentri clean` frees the checkout's build files above
  `updates.max_build_gb` (5), old cached images, old copies of the
  configuration and a large log. Automatic updates run it too.
- Himalayas connector (`kind = "himalayas"`): remote jobs filtered by country
  and seniority. New configurations search jobs open to Peru with the main
  technologies of your GitHub projects (`query = "@github"`), software jobs
  and internships.
- Language preference (`profile.language`, `sentri language`, the setup
  wizard or Settings): show only Spanish or only English. The language is
  read from the text of each item; unclear ones and what you saved always
  stay. The filter panel and `--language` change it for one list.
- Free weeks, free courses and events of course platforms: the agenda of
  Platzi (new connector, `kind = "platzi"`), announcements on the YouTube
  channels of Platzi, EDteam, Código Facilito, Coderhouse, Alura Latam and
  DataCamp, two Google News searches and a "Course platforms" interest. New configurations include them; in
  an existing `config.toml`, copy those blocks from the default template.
- `title_keywords` in a source keeps only the items whose title has one of
  those words.
- "Gratis hasta el 27 de diciembre" in a title is read as the deadline.
- Developer level (`profile.level`, `sentri level`, the setup wizard or
  Settings): jobs for your level rank higher, distant ones lower, and
  Himalayas searches follow it.
- `sentri locate` and Ctrl-L in the setup wizard suggest where you are from
  your GitHub profile, the connection and the time zone. Nothing is looked up
  or saved unless you ask.
- hack0.dev listing for Cusco.
- Hackathons from universities, institutes and banks: searches in UNSAAC,
  Universidad Continental, Universidad Andina del Cusco, SENATI and Tecsup,
  two for banks and universities in Peru, and three Luma calendars from the
  south of the country.
- Events that state no place but name your city in the title count as local.
- `max_age_days` in a source skips items published longer ago.
- Environmental hackathons: an "Environment" interest, two Devpost searches
  (sustainability and climate) and two Google News searches for hackathons
  announced in Cusco and Peru. New configurations include them; in an existing
  `config.toml`, copy those blocks from the default template.

### Changed

- The sidebar groups its sections under headings, colors each icon like its
  category, marks the current section with a bar and dims the empty ones.
- Events in your city weigh three times more (`scoring.home_city` 15 → 45),
  "Cuzco" and "Cusco" are the same city, and in-person events outside your
  region of the world lose points unless travel is covered.
- Your GitHub technologies count twice in jobs (`scoring.stack_jobs`).
- Events that already took place sink to the bottom (`scoring.event_passed`).
- The Devpost source is on in new configurations and asks for the newest
  hackathons instead of the ones about to close. In an existing `config.toml`,
  remove its `enabled = false`.
- Job cards name the first countries an offer is open to and sum up the rest;
  the details still list all of them.
- Release binaries are about a quarter smaller (26.1 → 19.8 MB on x86_64
  Linux) with the same speed: size-optimized except for the ranking, storage
  and search code.
- `install.sh` asks before adding the install directory to your shell's
  startup files; without a terminal to ask in it changes nothing and shows
  the line to add (`--modify-path` agrees in advance).
- Deleting data with `--purge` (`-Purge` on Windows) shows what will go and
  asks for confirmation; scripts pass `--yes` (`-Yes`).
- The installers say so when they download from somewhere other than the
  official releases (`SENTRI_INSTALL_RELEASES_URL`).

### Fixed

- Clicking the sidebar while it is scrolled (short terminals) opens the
  section under the pointer.
- `sentri.exe` built from source no longer needs the Visual C++
  Redistributable: the C runtime is linked in (`.cargo/config.toml`). The
  v0.10.0 Windows download was already built this way.

## [0.10.0] - 2026-12-20

### Added

- Windows 10/11 support: `install.ps1` for PowerShell 5.1 and 7 (checksum
  verification, progress, user PATH only with consent, in-place updates,
  uninstall that keeps your data), credentials in Windows Credential Manager,
  links opened in the default browser.
- macOS: credentials in the login Keychain; links opened with `open`.
- Android (Termux): `install.sh` detects Termux and installs the Android
  build into `$PREFIX/bin`; links open with `termux-open-url`; the time zone
  comes from the Android settings.
- Release builds for seven targets (Linux and macOS on x86_64 and aarch64,
  Windows x86_64, Android aarch64 and x86_64), reproducible archives,
  `SHA256SUMS` and a verification step before anything is attached.
- CI on Linux arm64, macOS, Windows and Android, with smoke tests of the CLI
  and the TUI and end-to-end installer runs on bash, zsh, fish and
  PowerShell.
- `docs/platforms.md`, `docs/building.md` and `docs/releasing.md`.

### Changed

- On Windows the database, log and cache live in `%LOCALAPPDATA%` (local)
  instead of the roaming profile. Linux paths are unchanged.
- `sentri doctor` and `sentri update` print PowerShell commands on Windows.

### Fixed

- HTTPS on Android: the platform verifier needs a Java VM that a terminal
  program does not have; SENTRI now trusts the Termux or system CA files.
- Links are no longer handed to `xdg-open` on systems that do not have it.

## [0.9.0] - 2026-12-15

### Added

- Recommended view: the feed ranked against the technologies of your GitHub
  projects, with an explained match line in the details.
- Tiered technology profile (core, recurring, occasional) inferred from
  repository languages, manifests and descriptions, with exclusions for
  repositories and technologies (`sentri github exclude`).
- Feed filters by technology (whole words, any of several), worldwide reach
  and read items; sorts by technology match, category and source.
- Searched words are highlighted in card titles.
- Feed filters are remembered between sessions (`ui.remember_filters`).
- `sentri feed` options: `--search`, `--technology`, `--global`,
  `--modality global`, `--status read|upcoming`, `--from`/`--to` dates and
  source names in `--source`; invalid values list the valid ones.
- `sentri update` reinstalls SENTRI the way it was installed (`--check`
  prints the commands, `--no-pull` rebuilds a checkout as it is).
- License: MIT OR Apache-2.0.

### Changed

- The worldwide filter is narrowed in SQL before places are read
  (336 ms → about 100 ms on 50 000 items).

### Fixed

- `install.sh` builds with rustup's `cargo` when the one first on PATH is a
  version manager's shim that refuses to run (mise, asdf), instead of
  reporting that Rust is not installed.

## [0.8.0] - 2026-12-13

### Added

- Google Calendar: OAuth with PKCE and the token in the system keyring,
  incremental sync, conflict resolution field by field, and events proposed
  from an opportunity's dates. Nothing is written to Google without
  confirmation.
- `sentri calendar`, `sentri schedule`, `sentri sync` and
  `sentri calendar-doctor`.

## [0.7.0] - 2026-12-13

### Added

- GitHub section: My Projects (activity, detected stack, insights), Open
  Source (starred projects, releases, tracking) and Contributions (scored
  issues to contribute to).
- `sentri github` commands; the token lives in the system keyring, never in
  files or the database.

## [0.6.0] - 2026-12-11

### Added

- Full-text search through an SQLite FTS5 index, with fields, phrases and
  prefixes, ignoring case and accents.
- Search as you type, a filter panel (`f`), result counter and sorts by next
  date, interest match and closeness to home.
- Filters by kind, status, date range, city and source in the TUI and CLI.

## [0.5.0] - 2026-12-07

### Added

- `install.sh`: user-level installer with system checks, PATH setup, update
  and uninstall that keeps your data.
- `sentri doctor` checks the installation and explains how to update or
  remove it.
- Release packaging script and draft-release workflow.

### Changed

- Measured performance and memory optimizations.

## [0.4.0] - 2026-11-29

### Added

- Global job discovery: Remotive remote jobs, Get on Board salaries
  normalized to USD, and job platforms registered as pending authorization.
- Country and region filters and candidate locations on cards; ranking by
  city, country, region and remote reach without hiding the rest of the world.

## [0.3.0] - 2026-11-25

### Added

- Onboarding wizard with per-step saves, location and discovery scope.
- The Observer: original 3D startup animation driven by real startup
  progress, with a brief style option.
- Ranking by chosen topics and local, national and international scope.

## [0.2.0] - 2026-11-21

### Added

- Dashboard widgets, card presentation settings and an expanded image viewer.
- Structured descriptions (paragraphs, lists) converted from HTML.
- `sentri terminal` explains how images are drawn.

## [0.1.0] - 2026-11-18

### Added

- Rust workspace with SQLite storage and migrations, configuration and
  quality gate.
- Sources: RSS/Atom, GitHub, Peruvian tech ecosystem directories, events and
  news, with deduplication across sources.
- Likes, saves, dismissals, history, `sentri add` and `sentri edit`.
- Gruvbox terminal interface with feed, details, shortcuts and command
  palette; background daemon.
