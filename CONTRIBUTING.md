# Contributing to SENTRI

Thanks for helping. Issues and pull requests are welcome in English or
Spanish.

## Before you start

- **Bugs:** open an issue with what you did, what you expected and what
  happened. Include the output of `sentri --version` and `sentri doctor`, your
  OS and terminal, and `sentri terminal` if the problem involves the display.
  Remove personal data (paths, tokens, IP addresses) from logs and screenshots.
- **Features:** describe the use case (what you want to do and why) before
  proposing a solution.
- **New sources:** say how the platform publishes data (official API,
  RSS/Atom, iCalendar, JSON-LD), whether it needs a token, and its terms of
  use. SENTRI never scrapes restricted platforms; see
  [docs/sources.md](docs/sources.md) and
  [ADR 0004](docs/adr/0004-no-scraping-of-restricted-platforms.md).
- **Security problems:** do not open a public issue; follow
  [SECURITY.md](SECURITY.md).

For code changes, open an issue first so we can agree on the approach.

## Development

Requirements: Rust 1.89+ and a C compiler (SQLite is compiled in).

```sh
git clone https://github.com/HustavoJhon/sentri.git
cd sentri
cargo run -p sentri-cli            # open the TUI
cargo run -p sentri-cli -- --help  # CLI
./scripts/check.sh                 # formatting, Clippy (pedantic) and tests
```

Work on a branch from `dev`; `main` only receives merges from `dev`. The
architecture is described in [docs/architecture.md](docs/architecture.md).

## Pull requests

- Keep each change small and focused, with tests. Tests use synthetic data
  and never reach the network.
- `./scripts/check.sh` must pass; CI runs the same script.
- Commits follow [Conventional Commits](https://www.conventionalcommits.org/)
  in English: `feat(tui): …`, `fix(storage): …`, `docs: …`.
- Schema changes go in a new migration that keeps existing data; never edit a
  published migration.
- Never commit tokens, credentials or personal data.
- Update the documentation and add a line to `CHANGELOG.md` under
  *Unreleased* when users will notice the change.

## License

By contributing, you agree that your contributions are licensed under
MIT OR Apache-2.0, like the rest of the project, without additional terms.
