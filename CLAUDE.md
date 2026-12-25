# gd — smarter cd

A directory jumper that finds dirs by basename, ranked by selection history.

## Architecture

```
gd (CLI)        — search index + TUI picker + shell hook
gd-daemon       — fanotify filesystem watcher + index builder (CAP_SYS_ADMIN + CAP_DAC_READ_SEARCH)
```

## Key paths

- DB: `~/.local/share/gd/gd.db` (SQLite — unified index + history + links + boosts + link offers)
- Service: `~/.config/systemd/user/gd-daemon.service`

## Development workflow

**After any code change, run `command gd --update` (from any directory) to deploy to the local system.**
(`command` matters in an agent's shell: there the `gd` wrapper is just the builtin `cd`, see "Humans vs agents".)

`gd --update` does: cargo build --release in the checkout you are in (cwd or any ancestor; falls back to the checkout baked in at build time, so it works from any directory) → stop daemon → install binaries next to the running `gd` (`~/.local/bin` or `~/.cargo/bin`, whichever it lives in) → setcap → rewrite the unit with that ExecStart → restart daemon (downtime is seconds, so no catchup rescan).

It is a flag, not a subcommand: `cd update` must keep meaning "a directory named update".

If `gd --update` is not yet installed (first time), run manually (use `~/.local/bin` instead if that is where `gd` lives):
```bash
systemctl --user stop gd-daemon
cargo build --release --all
cp -f target/release/gd ~/.cargo/bin/gd
cp -f target/release/gd-daemon ~/.cargo/bin/gd-daemon
sudo setcap cap_sys_admin,cap_dac_read_search+ep ~/.cargo/bin/gd-daemon
systemctl --user start gd-daemon
```

Either way, after installing a new `gd` run `exec $SHELL` (or open a new terminal): the `gd()` shell wrapper is expanded from `gd init` at shell startup, so an already-open shell keeps the old reserved-word list (e.g. it still treats `update` as a subcommand) until then.

## Search priority (TUI ordering)

1. **Links** — `gd link <alias> <path>` manual bindings (score: MAX); `gd <key> -uk` ignores them for one jump
2. **History (selected)** — paths picked via gd before, ranked by selection count (score: 1000+)
3. **History (visited)** — paths cd'd into but never selected via gd (score: visits × decay)
4. **Index/scan** — from daemon's filesystem index, lowest priority (score: 0.1–0.5)

## Humans vs agents

Agents (Claude Code etc.) source a snapshot of the user's rc file, so `alias cd=gd`
follows them. Two layers keep them out:

1. **Shell wrappers** (`src/shell/*`): non-interactive shell → builtin `cd`, nothing
   else (zsh, bash, fish, nu; `pwsh.ps1` does not have this yet). Never let subcommands through there: `cd config && rm …` has to fail when
   `./config` is missing, not print the settings and return 0.
2. **`jump.rs::finish`**: stderr is not a TTY → print the path, record nothing.
   Covers `command gd foo` and agents still holding an old wrapper. Every
   successful jump must leave through `finish`.

## Link offers

On the 5th jump to a directory `link_offer.rs` asks whether to link it. Refusing
multiplies the threshold by 10 (50, 500, …); "don't ask" stores `ask_at = NULL`.

- Counts live in `link_offers`, not in `dirs`: `dirs` still holds numbers from when
  agents were recorded, and its queries depend on covering indexes.
- The question appears unannounced, so stray keys must never answer it: Enter does
  nothing, and it is skipped (asked next time) if anything is typed within 300 ms.
- Also skipped when gd runs in a background job (`cd foo && make &`): changing the
  terminal settings from there gets the whole job suspended.
- A failure in there must never cost the user the jump itself.

## Constraints

- Daemon RAM: ~15MB (SQLite-backed, no in-memory index)
- Search matches **basename only**, not full path
- `in_index` means exactly one thing: **the daemon's index currently contains
  this path**. It is NOT a "this path is dead" flag — a row the shell hook just
  recorded is legitimately `in_index = 0` and alive. Never use it to decide
  whether a path still exists; stat it. (`gd clean` used to get this wrong and
  was consequently a no-op over 368k index rows.)
- fanotify requires CAP_SYS_ADMIN + CAP_DAC_READ_SEARCH on gd-daemon binary
- fanotify unavailable (e.g. btrfs subvolume home → EXDEV): daemon degrades to
  a catchup rescan every 30 min at idle CPU/IO priority and retries fanotify
  every 30 min. `gd config daemon.fallback off` disables scanning entirely.
  NEVER shorten these intervals: a "catchup" is a full-tree walk (mtime cannot
  prune the walk — a new dir only touches its direct parent's mtime), so
  frequent catchups = constant whole-$HOME readdir storms that fight the
  foreground for IO and page cache.
- No periodic full rescan anywhere. Dead paths retire lazily at query time
  (`retire_missing`: index-only rows deleted, history rows marked out-of-index;
  `gd clean` for a full sweep). Event-mode gaps are self-healing: FAN_Q_OVERFLOW
  triggers one catchup after the burst settles (≥5 min apart); startup catchup
  covers daemon downtime (skipped when downtime < 60 s, so `gd --update` restarts
  don't walk the tree). Scans are rare, so they run fast (parallelism =
  min(cores, 8)) — the idle scheduling class in the unit is what keeps them
  invisible, not artificial slowness.
- Scans are interruptible and that has a consequence: a scan cut short by
  SIGTERM writes `daemon.timestamp = 0` instead of the real time, so the next
  start is guaranteed to run a catchup. Never "simplify" that back into an
  unconditional `write_timestamp()` — a clean-looking timestamp over a
  half-built index means the gap is never filled.
- Deleting a directory removes its **whole subtree** from the index, not just
  the one row. `rm -rf` loses the children's events (their paths are rebuilt
  from the parent's file handle, and the parent is usually already gone by the
  time the daemon drains the queue), so the parent's event has to clean up
  after them. Subtree predicates use range bounds (`path >= 'p/' AND
  path < 'p0'`), never `LIKE 'p/%'` — SQLite's case-insensitive LIKE cannot use
  the primary-key index and degrades to a full table scan per event.
