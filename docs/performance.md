# Performance

How SENTRI spends time and memory, how to measure it, and what changed.
Every number here was measured; where something could not be measured
reliably, this document says so.

## Architecture that matters for performance

- **Startup** (`sentri` with no command): parse arguments, read
  `config.toml`, open SQLite (WAL, 4 connections) and apply pending
  migrations, enter the alternate screen, ask the terminal about graphics
  (`graphics::Graphics::detect`), then draw. Feed and dashboard data load
  in background tasks after the first frame; nothing touches the network
  before the interface is on screen.
- **Event loop** (`sentri-tui/src/runtime.rs`): a dedicated thread reads
  terminal events; effects run as tokio tasks and report back through a
  channel. The loop draws only after an input, a message or a timer, and
  the timer exists only while the startup animation (or the onboarding
  Welcome page) animates. An idle interface does not wake up.
- **Feed** (`Sentri::feed`): SQLite returns candidates, Rust scores them
  (`sentri_core::scoring`) and keeps the best 500. Relevance is computed in
  Rust, so a relevance-ordered view reads every candidate row.
- **Dashboard overview** (`runtime::overview`): stats, 30-day insights,
  latest news, last runs, source health and a counter for each section.
- **Collection** runs in the background, four sources at a time, with
  ETag/Last-Modified validators and per-source backoff stored in SQLite.

## Tools

None of these are SENTRI dependencies.

| Tool | Use |
|------|-----|
| `scripts/bench/bench.py` | CLI timings (hyperfine-style) and TUI timings in a pseudo-terminal: first frame, load times, idle CPU and redraws, key latency, memory. Python standard library only. |
| `cargo run --release -p sentri-storage --example perf_seed -- <db> <n>` | Synthetic database with `n` items through the real insertion path; prints insert throughput. |
| `cargo run --release -p sentri-app --example perf_rank -- <config>` | Times loading and ranking every item, and parts of the scorer. |
| `SENTRI_LOG=sentri::perf=debug` | In the TUI log (`sentri.log` next to the database): first frame, feed and overview load times. `=trace` adds the cost of every frame. |
| `perf`, `samply`, `heaptrack`, `hyperfine` | Recommended when available; they were not installed on the machine used for the numbers below (`perf_event_paranoid = 2`, no root), so phase timers and the harness were used instead. |

### Running the benchmarks

```sh
cargo build --release -p sentri-cli
for n in 100 1000 10000 50000; do
  cargo run --release -p sentri-storage --example perf_seed -- /tmp/db$n.db $n
done
scripts/bench/bench.py --bin target/release/sentri \
  --db /tmp/db100.db --db /tmp/db1000.db --db /tmp/db10000.db --db /tmp/db50000.db \
  --json results.json
```

The harness copies each database into a temporary `HOME`, writes a
configuration with collection, GitHub and the startup animation off (so
runs need no network and measure SENTRI, not the splash), and answers the
terminal's graphics queries like kitty does. Each CLI command runs twice to
warm up and then `--runs` times.

**Cold start** could not be measured: dropping the page cache needs root.
All startup figures are warm (files in the page cache).

## Baseline (before optimizing)

Machine: 12 logical CPUs, Linux 7.3, release build (`lto = "thin"`,
`strip = true`). Synthetic data is ~75 % news, ~25 % opportunities, 3 %
with an interaction. "Real" is a copy of a real installation (695 items).

### CLI (mean of 8 warm runs, ms)

| Items | `status` | `feed` | `news` | `search rust` |
|------:|---------:|-------:|-------:|--------------:|
| 100 | 8.3 | 9.9 | 11.0 | 9.7 |
| 1 000 | 8.2 | 25.5 | 38.0 | 21.2 |
| 10 000 | 8.8 | 164 | 288 | 131 |
| 50 000 | 11.4 | 758 | 1 348 | 601 |
| real (695) | 8.4 | 26.3 | 39.6 | 15.2 |

### TUI

| Items | First frame | Feed query | Overview query | Ready¹ | RSS start → end² | Peak RSS | CPU, 7 view switches |
|------:|------------:|-----------:|---------------:|-------:|-----------------:|---------:|---------------------:|
| 100 | 162 ms | 5 ms | 12 ms | 180 ms | 20 → 24 MiB | 24 MiB | 0.14 s |
| 1 000 | 163 ms | 26 ms | 50 ms | 240 ms | 26 → 36 MiB | 39 MiB | 0.61 s |
| 10 000 | 164 ms | 195 ms | 420 ms | 782 ms | 80 → 183 MiB | 204 MiB | 4.85 s |
| 50 000 | 164 ms | 815 ms | 1 919 ms | 2 899 ms | 383 → 882 MiB | 963 MiB | 13.4 s |
| real (695) | 162 ms | 19 ms | 38 ms | 220 ms | 35 → 135 MiB³ | 159 MiB | 0.81 s |

¹ First frame drawn after both the feed and the overview arrived.
² After navigation, view switches and a search.
³ The real data has images and avatars, fetched while navigating.

At every size: **idle CPU 0 %, no redraws while idle**, navigation key
latency 1.4–3.2 ms (median), frame cost 1.2–3.3 ms (median). With images
(real data) frames reached 15 ms (p95) and 36 ms (max).

Inserting through the normal path took 193 µs per item into an empty
database and 1 577 µs per item at 50 000 items.

### Where the time goes (50 000 items)

Phase timers in `store.list` and `Sentri::feed`, and the `perf_rank`
example:

| Phase | `news` view | `feed` (Discover) |
|-------|------------:|------------------:|
| SQLite fetch | 508 ms (37 000 rows) | 153 ms (12 000 rows) |
| Row → `FeedItem` | 132 ms | 55 ms |
| Learned affinity (reads every interacted item in full) | 66 ms | 66 ms |
| Scoring + sort | 578 ms | 483 ms |

Scoring 49 000 items took 1.16 s with the configured profile and 0.40 s
with an empty one. Inside it, `geo::located` (parsing place names against
every country name) cost 271 ms, and the profile's location terms were
rebuilt for every item (65 ms per pass, up to two passes per item); every
interest keyword was lowercased again for every item.

### Problems found

1. **Section counters read whole tables.** The overview counts each of
   19 sections by loading every matching row in full and taking `len()`.
   At 50 000 items that is most of the 1.9 s overview and of the memory
   peak.
2. **The overview reloads on every view switch.** `Effect::Load` always
   loads the overview too, although switching views, filtering or
   searching changes none of its numbers.
3. **Overlapping loads.** Fast view switches start one full load per key,
   all running at once (the memory peak), and results may arrive out of
   order.
4. **Scoring repeats per item what is fixed per query**: lowercased
   keywords, location terms, home city and country, place parsing.
5. **Learned affinity loads full rows** of every interacted item on every
   feed load.
6. **The graphics probe costs ~150 ms before the first frame** even when
   the terminal answered at once: a 100 ms sleep plus draining stdin, both
   only needed after a probe that timed out.
7. **Event deduplication scans the table**: `starts_at` has no index, so
   each insert of a dated opportunity reads every row.
8. **Source health is N+1 queries** (one per source).

The startup animation is a separate matter: `startup_style = "cinematic"`
keeps the splash for at least 7 s (`brief`: 1.5 s) by design; any key
skips it. It is a product choice, not a cost, and it is left as is.
