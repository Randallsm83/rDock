---
name: formal-verify-config-save
description: Use when a change touches how rDock saves or loads its config - src/config.rs (Config::save, Config::load, DockItem, DockSettings, Spacing, ItemSpacing), DEFAULT_CONFIG_TEMPLATE or a save_config caller in src/main.rs, the sample config.toml, or the toml/serde pins in Cargo.lock - and when config.toml stops parsing after a dock edit, items or settings change after a save, or "Reset Settings" / "Load Config" has no effect.
---

# Formal-verify rDock config save

**Property.** After `Config::save` writes a config to a path, `Config::load` of that path returns the config that was saved: the same items in the same order and the same dock settings.

**Harm when it breaks.** rDock rewrites the user's `config.toml` on every add, remove, edit and drag-reorder; a file that does not read back makes the dock refuse to start on the next launch with no window and no message, or silently loses items and settings.

The property is checked as three, each against the real `src/config.rs`:

| | Property | Path through the code |
| --- | --- | --- |
| P1 | Items survive a save over an existing `config.toml` | `Config::save` -> `save_preserving_header` -> `serialize_items`, then `Config::load` |
| P2 | Dock settings survive a save over an existing `config.toml` | `Config::save` -> `save_preserving_header`, then `Config::load` |
| P3 | A config saved to a new file loads back identical | `Config::save` -> `serialize_full`, then `Config::load` |

## 1. Decide whether your change touches it

Sync commit: `113aa2aec599f84996450f464440c610d468b699`. The check was last confirmed to describe the code at that commit.

| Covered | Where |
| --- | --- |
| Run by the check | `src/config.rs`: `Config::save`, `Config::save_preserving_header`, `Config::serialize_items`, `Config::serialize_full`, `Config::load`, `DockItem`, `DockSettings` and its `default_*` functions and key aliases, `Spacing`, `ItemSpacing`, `is_default_path` |
| Used as starting files | `src/main.rs`: `DEFAULT_CONFIG_TEMPLATE`. Repo root: `config.toml` |
| Compiled against | `Cargo.lock`: `toml` 0.8.2 (`toml_edit` 0.20.2, `toml_datetime` 0.6.3, `serde_spanned` 0.6.9, `winnow` 0.5.40), `serde` 1.0.228, `anyhow` 1.0.100 |
| Read at the sync commit, not run (Windows-only) | `src/main.rs`: `DockApp::save_config`; its callers in `handle_right_click` (`AddItem`, `AddSeparator`, `AddSpecial`, `RemoveItem`, `EditItem`, `LoadConfig`, `ResetSettings`) and in `window_event` (left-button release after a drag); `SaveConfigAs`; `ResetAll` and `write_default_config`; `DockApp::reload_config`; the `Config::load` in `main`. `src/item_editor.rs`: the `DockItem` built from the dialog's text fields |

List what moved since the sync commit:

```bash
git diff --stat 113aa2aec599f84996450f464440c610d468b699 -- src/config.rs src/main.rs src/item_editor.rs config.toml Cargo.lock
```

Done when you can name each covered row your change, or any commit since the sync commit, touches. No row touched: this skill does not apply.

## 2. Run the check

```bash
source ~/.config/zsh/agent-env.zsh   # agent shells only: puts cargo on PATH
.omp/skills/formal-verify-config-save/scripts/check.sh
```

It checks `src/config.rs` of the working tree, so run it before you commit. It needs `cargo`, `rustc`, `perl`, `awk`. The first run downloads proptest 1.12.0 from crates.io and compiles the dependencies, about half a minute; later runs take about 15 seconds. `check.sh --help` lists the options and environment variables.

The harness is built in `${XDG_STATE_HOME:-$HOME/.local/state}/verify-rdock/formal-verify-config-save/`, never in the repo. Each run leaves `runs/<UTC time>-check/output.txt` and `meta.txt` (commit, sha256 of the checked `config.rs`, toolchain, exit code) there; the last line of output names the directory.

## 3. Read the result

The last output line is the verdict, and the exit code repeats it.

| Exit | Verdict | What to do |
| --- | --- | --- |
| 0 | every property holds on all generated inputs | Nothing. |
| 2 | no new break; open findings still reproduce | Your change did not make saving worse. The open findings below are still real bugs. |
| 1 | NEW BREAK, or HARNESS ERROR | Read the `BREAK` or `HARNESS ERROR` block. See below. |
| 3 | harness does not compile against `config.rs` | A struct, field or signature changed. Go to section 4. |
| 4 | `harness/Cargo.lock` out of step with `Cargo.lock` | `check.sh --reseed-lock`, then rerun. |

The output has three parts:

- **[1/3] outside open findings.** 3000 generated cases per property, with the input classes of the open findings removed. `PASS` or `BREAK`. A `BREAK` here is new.
- **[2/3] open findings.** One fixed example per finding. `OPEN`: still broken. `GONE`: the example now round-trips.
- **[3/3] all inputs.** The same properties with nothing removed. `PASS`, `KNOWN` (fails, and passes once the named finding's input class is taken out of the counterexample) or `BREAK` (fails for a reason no open finding explains).

Every failing line is followed by the smallest counterexample found, told as four steps: the `config.toml` on disk, what the dock holds in memory when it saves, the file `Config::save` writes, and what `Config::load` makes of that file.

**A `BREAK` is a real bug** when step 1 is a file rDock can meet (hand-written TOML that loads, a file rDock wrote, or a shipped file) and step 4 differs from step 2. That is every `BREAK` unless the starting file is wrong, which the harness reports separately. Fix `src/config.rs`; keep the property.

**A `HARNESS ERROR`** means `Config::load` rejected a starting file the harness wrote. Read the quoted file. If it uses only keys the README and `DEFAULT_CONFIG_TEMPLATE` document, plus the old names `vertical_offset` and `hide_taskbar`, the loader now rejects configs users already have: a real bug in `Config::load`. If the config schema changed on purpose, the harness writer is stale: go to section 4.

## 4. When the change is intended

| You changed | Update |
| --- | --- |
| A field of `DockItem` or `DockSettings` (exit 3) | `item()` or `dock()` in `harness/src/main.rs`, and for a dock setting also `dock_key_lines`. The comparison uses `Debug` and needs no edit. |
| A `[dock]` key name, alias or value form | `dock_key_lines` in `harness/src/main.rs`. |
| The code so that an open finding is fixed | Its example prints `GONE`. Delete that entry from `OPEN_FINDINGS` in `harness/src/main.rs` and from the list below, then rerun: [1/3] now covers that input class. |
| How `Config::save` builds the file | Nothing in the properties. Run `check.sh --self-test`; for each `STALE` line, replace that entry of `M_FROM` / `M_TO` in `scripts/check.sh` with a one-line break of the new code that the same property must catch. |
| A new shape of file rDock can meet on disk | A new `Layout` or `Existing` variant in `harness/src/main.rs`, with its text in `hand_written_text` or `replay`. |
| The declaration of `DEFAULT_CONFIG_TEMPLATE` | The `perl` extraction in `check_one` in `scripts/check.sh`. |
| `toml`, `serde` or `anyhow` versions (exit 4) | `check.sh --reseed-lock`. |

Then run `check.sh` and `check.sh --self-test`. Move the sync commit in section 1 forward only after both ran at the new commit and you confirmed that every row of the coverage table still names code that exists and does what the row says. For drift that built up over several commits without this check, use `/maintain-formal-verification-skill`.

## 5. Confirm the check can still fail

```bash
.omp/skills/formal-verify-config-save/scripts/check.sh --self-test
```

It copies `config.rs` to the state directory five times, breaks one line in each copy, and requires a `BREAK` for the expected property: items written in reverse order and the `separator` flag dropped (P1), the file's `[dock]` text replaced by an empty `[dock]` (P2), padding axes swapped and a set path skipped in the new-file writer (P3). It ends with `self-test: all 5 broken variants caught` and exit 0, in about a minute. `MISSED` means the check lost its teeth for that property; `STALE` means the line it breaks is gone from `config.rs` (section 4).

## Open findings at the sync commit

All four are bugs in the current code, found by this check and reproduced by [2/3]. The properties were not narrowed to hide them.

- **F1, breaks P1: an apostrophe in an item's path or icon path.** `serialize_items` writes `path = '...'` and `icon = '...'` as TOML literal strings. A path such as `...\steamapps\common\Sid Meier's Civilization VI\...` ends the string at the apostrophe, so the saved `config.toml` no longer parses. When the text after the apostrophe starts with `#`, the file parses and the path is silently cut: `C:\Bob' #1\x.exe` came back as `C:\Bob`. U+007F does the same.
- **F2, breaks P1: a name, argument or special slug that Rust's `{:?}` escapes.** `serialize_items` writes these with `{:?}`, which spells combining marks, emoji variation selectors and joiners, non-breaking spaces and control characters as `\u{fe0f}` or `\0`. TOML rejects both spellings. An item named with a heart from the Windows emoji panel, or named in Thai, Hindi or Arabic, makes the saved `config.toml` unparseable.
- **F3, breaks P2: dock settings changed in memory are not written.** When the file exists, `save_preserving_header` keeps its `[dock]` text. "Reset Settings" sets the defaults, saves, and `reload_config` reads the old settings back: it has no effect. "Load Config" takes only the items of the chosen file. "Save Config As..." onto an existing file keeps that file's settings.
- **F4, breaks P1 and P2: the items section is found with `original.find("[[items]]")`.** The first occurrence of that text is taken as the start of the items, wherever it is. A comment containing it above `[dock]`, or a `[dock]` table placed after the items, gets `[dock]` cut off: `missing field dock`. Such a comment between `[dock]` and its keys cuts the keys: the settings silently return to defaults. A file with `items = []`, which "Save Config As..." writes for an empty dock, gets `[[items]]` tables appended: `duplicate key items`.

Where the saved file no longer parses, the running dock keeps working from memory, because `reload_config` ignores a failed load. The failure shows at the next launch: `main` returns the load error and the process has no console.

## Scope

**Tool.** proptest 1.12.0 generating inputs for the real `src/config.rs`, which `check.sh` copies into a scratch crate unchanged. No verifier that runs on Rust source is set up for this repo, and a TOML writer and parser over unbounded strings is beyond what a bounded model checker finishes, so this is generated-input testing: a pass covers the generated cases, not every input. The seed is fixed (113), so a verdict is reproducible; `RDOCK_FV_SEED` and `RDOCK_FV_CASES` widen the search.

**Bounds.** 3000 cases per property per part. 0 to 4 items per config; names up to 10 characters, paths and icon paths up to 16, up to 2 arguments of up to 6, special slugs up to 8, colour strings up to 8. Characters: `a`-`z`, 25 characters that quoting gets wrong (quotes, backslash, `#`, brackets, tab, newline, NUL, DEL, a combining accent, an emoji variation selector, non-ASCII letters), and any Unicode scalar value. Paths use only characters Windows allows in a path. Dock settings: every `u32` and `i32`, delays from 0 to `i64::MAX` (the largest TOML integer), every `f32` except NaN. Starting files: none; hand-written with `[dock]` before the items, a random subset of the 15 `[dock]` keys, either key naming, 0 to 2 comment lines of up to 20 characters, LF or CRLF, with or without the template's `# Each [[items]] section ...` comment; the three F4 layouts; a file rDock saved earlier; `DEFAULT_CONFIG_TEMPLATE`; the sample `config.toml`.

**Assumptions.** The existing file loads before the save, as it does in rDock, and what `Config::load` returns for it is taken as its meaning. Paths are valid Unicode, where `PathBuf` text is the same on Windows and on the machine running the check. Proven on macOS arm64 with cargo 1.99.1; `check.sh` is bash and has not been run on Windows.

**Not covered.**

- Whether `Config::load` gives a file the meaning the README promises. Example: the template's own separator snippet (`[[items]]` with only `separator = true`) is rejected with `missing field name`.
- Comments and formatting. A save drops everything after the first `[[items]]` text, including the template's help comments.
- A crash or a second writer during `std::fs::write`, and `reload_config` reading a half-written file.
- The Windows-only callers in `src/main.rs` and `src/item_editor.rs`: they were read at the sync commit, not run.
- Files with a byte-order mark, files that are not UTF-8, and paths that are not valid Unicode.
- A new break that shows only inside an open finding's input class.
