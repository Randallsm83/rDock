//! Generated-input check of rDock's config save path: `Config::save` then `Config::load`
//! in src/config.rs must give back the config that was saved.
//!
//! Run through ../../scripts/check.sh, which copies the repo's src/config.rs next to this
//! file as `config.rs`, so the code under test is the real code. ../../SKILL.md says what
//! each property means, what the output lines mean, and how to keep this file in step.

#[allow(dead_code)]
mod config;

use config::{Config, DockItem, DockSettings, ItemSpacing, Spacing};
use proptest::collection::vec;
use proptest::option;
use proptest::prelude::*;
use proptest::test_runner::{
    Config as RunConfig, RngAlgorithm, TestCaseError, TestError, TestRng, TestRunner,
};
use serde::Serialize;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

// ───────────────────────── the case: one save, in rDock's terms ─────────────────────────

/// Where `[dock]`, the items and the text `[[items]]` sit in a hand-written config.toml.
#[derive(Debug, Clone, PartialEq)]
enum Layout {
    /// `[dock]` first, then the `[[items]]` tables: DEFAULT_CONFIG_TEMPLATE and the README.
    Documented,
    /// A comment above `[dock]` contains the text `[[items]]`.
    MentionAboveDock,
    /// A comment between `[dock]` and its keys contains the text `[[items]]`.
    MentionInsideDock,
    /// The `[[items]]` tables first, `[dock]` after them. Legal TOML, loads today.
    DockAfterItems,
}

/// What is at the path before `Config::save` runs.
#[derive(Debug, Clone)]
enum Existing {
    /// A config.toml a person wrote or edited.
    HandWritten {
        layout: Layout,
        /// Comment lines above `[dock]`.
        comments: Vec<String>,
        /// Add DEFAULT_CONFIG_TEMPLATE's own "Each [[items]] section ..." comment after the
        /// `[dock]` keys, where the template has it.
        template_note: bool,
        dock: DockSettings,
        /// Bit i set: the i-th `[dock]` key is written. Unwritten keys take their defaults.
        written_keys: u16,
        /// Write `vertical_offset` / `hide_taskbar`, the old key names config.rs still accepts.
        old_key_names: bool,
        items: Vec<DockItem>,
        /// Windows line endings, as Notepad saves them.
        crlf: bool,
    },
    /// A file rDock wrote earlier with "Save Config As..." to a new name.
    SavedByRdock(Config),
    /// A config file from this repo, unedited: index into `SHIPPED`.
    Shipped(usize),
    /// No file: "Save Config As..." to a new name.
    NoFile,
}

#[derive(Debug, Clone)]
struct Case {
    existing: Existing,
    /// Items in memory when the dock saves (after add, remove, edit or drag-reorder).
    items: Vec<DockItem>,
    /// Dock settings in memory when the dock saves, used when there is no file or when
    /// `dock_replaced` is set.
    dock: DockSettings,
    /// false: the settings in memory are the ones loaded from the existing file (every
    /// items edit). true: they were replaced first ("Reset Settings", "Load Config").
    dock_replaced: bool,
}

const TEMPLATE_NOTE: &str = "# Each [[items]] section defines an application in the dock.";

#[derive(Serialize)]
struct ItemsOnly<'a> {
    items: &'a [DockItem],
}

/// Config files scripts/check.sh takes from the repo, as (name, text): the
/// DEFAULT_CONFIG_TEMPLATE constant of src/main.rs and the sample config.toml.
static SHIPPED: LazyLock<Vec<(String, String)>> = LazyLock::new(|| {
    let Some(dir) = std::env::var_os("RDOCK_FV_SHIPPED") else { return vec![] };
    let mut files: Vec<(String, String)> = std::fs::read_dir(&dir)
        .expect("harness: cannot list RDOCK_FV_SHIPPED")
        .map(|entry| {
            let path = entry.expect("harness: cannot list RDOCK_FV_SHIPPED").path();
            let text = std::fs::read_to_string(&path).expect("harness: cannot read a shipped config");
            (path.file_name().unwrap_or_default().to_string_lossy().into_owned(), text)
        })
        .collect();
    files.sort();
    files
});

/// The `key = value` lines of `[dock]`, written with the toml crate's own value writer.
fn dock_key_lines(dock: &DockSettings, written_keys: u16, old_key_names: bool) -> Vec<String> {
    let DockSettings {
        icon_size,
        spacing,
        padding,
        negative_vertical_offset,
        background_color,
        background_opacity,
        indicator_color,
        auto_hide,
        auto_hide_delay_ms,
        auto_show_delay_ms,
        corner_radius,
        magnification,
        locked,
        hide_windows_taskbar,
        hide_in_fullscreen,
    } = dock;
    let string = |v: &str| toml::Value::String(v.to_string()).to_string();
    let float = |v: f32| toml::Value::Float(v as f64).to_string();
    let spacing = if spacing.x == spacing.y {
        spacing.x.to_string()
    } else {
        format!("[{}, {}]", spacing.x, spacing.y)
    };
    let Spacing { top, right, bottom, left } = padding;
    let padding = if top == bottom && left == right && top == left {
        top.to_string()
    } else if top == bottom && left == right {
        format!("[{left}, {top}]")
    } else {
        format!("[{top}, {right}, {bottom}, {left}]")
    };
    let offset_key = if old_key_names { "vertical_offset" } else { "negative_vertical_offset" };
    let taskbar_key = if old_key_names { "hide_taskbar" } else { "hide_windows_taskbar" };
    let all = [
        format!("icon_size = {icon_size}"),
        format!("spacing = {spacing}"),
        format!("padding = {padding}"),
        format!("{offset_key} = {negative_vertical_offset}"),
        format!("background_color = {}", string(background_color)),
        format!("background_opacity = {}", float(*background_opacity)),
        format!("indicator_color = {}", string(indicator_color)),
        format!("auto_hide = {auto_hide}"),
        format!("auto_hide_delay_ms = {auto_hide_delay_ms}"),
        format!("auto_show_delay_ms = {auto_show_delay_ms}"),
        format!("corner_radius = {corner_radius}"),
        format!("magnification = {}", float(*magnification)),
        format!("locked = {locked}"),
        format!("{taskbar_key} = {hide_windows_taskbar}"),
        format!("hide_in_fullscreen = {hide_in_fullscreen}"),
    ];
    all.into_iter()
        .enumerate()
        .filter(|(i, _)| written_keys & (1 << i) != 0)
        .map(|(_, line)| line)
        .collect()
}

fn hand_written_text(
    layout: &Layout,
    comments: &[String],
    template_note: bool,
    dock: &DockSettings,
    written_keys: u16,
    old_key_names: bool,
    items: &[DockItem],
) -> String {
    let comments: Vec<String> = comments.iter().map(|c| format!("# {c}")).collect();
    let mut dock_table = vec!["[dock]".to_string()];
    if *layout == Layout::MentionInsideDock {
        dock_table.push(TEMPLATE_NOTE.to_string());
    }
    dock_table.extend(dock_key_lines(dock, written_keys, old_key_names));
    // No `[[items]]` table at all when the file lists no items.
    let items_tables = if items.is_empty() {
        String::new()
    } else {
        toml::to_string(&ItemsOnly { items }).expect("harness: toml crate could not write items")
    };
    let note = if template_note { vec![String::new(), TEMPLATE_NOTE.to_string()] } else { vec![] };
    let blank = vec![String::new()];
    let parts: Vec<Vec<String>> = match layout {
        Layout::Documented | Layout::MentionInsideDock => {
            vec![comments, dock_table, note, blank, vec![items_tables]]
        }
        Layout::MentionAboveDock => {
            vec![vec![TEMPLATE_NOTE.to_string()], comments, dock_table, blank, vec![items_tables]]
        }
        Layout::DockAfterItems => vec![comments, vec![items_tables], dock_table, note],
    };
    parts.concat().join("\n") + "\n"
}

// ───────────────────────── generators ─────────────────────────

/// Characters that quoting code tends to get wrong, next to plain letters and any Unicode.
const TRICKY: &[char] = &[
    ' ', '\'', '"', '\\', '#', '[', ']', '=', ',', '.', ':', '/', '-', '(', ')', '\t', '\n',
    '\r', '\0', '\u{7f}', '\u{301}', '\u{fe0f}', '\u{e9}', '\u{65e5}', '\u{1f3ae}',
];

fn ch() -> impl Strategy<Value = char> {
    prop_oneof![
        5 => proptest::char::range('a', 'z'),
        3 => proptest::sample::select(TRICKY),
        1 => any::<char>(),
    ]
}

/// Any text: item names, arguments, special-item slugs, colour strings.
fn text(max: usize) -> impl Strategy<Value = String> {
    vec(ch(), 0..=max).prop_map(|v| v.into_iter().collect())
}

/// Text Windows accepts in a path: no control characters, none of `" * < > ? |`.
fn win_path(max: usize) -> impl Strategy<Value = PathBuf> {
    text(max).prop_map(|s| {
        PathBuf::from(s.chars().filter(|c| *c >= ' ' && !"\"*<>?|".contains(*c)).collect::<String>())
    })
}

/// One comment line of a hand-written file: TOML allows no control characters there.
fn comment() -> impl Strategy<Value = String> {
    text(20).prop_map(|s| s.chars().filter(|c| !c.is_control()).collect())
}

fn item() -> impl Strategy<Value = DockItem> {
    (text(10), win_path(16), option::of(win_path(16)), vec(text(6), 0..3), any::<bool>(), option::of(text(8)))
        .prop_map(|(name, path, icon, args, separator, special)| DockItem {
            name,
            path,
            icon,
            args,
            separator,
            special,
        })
}

fn items() -> impl Strategy<Value = Vec<DockItem>> {
    vec(item(), 0..5)
}

/// Every f32 a config file can hold and that compares equal to itself (no NaN).
fn float() -> impl Strategy<Value = f32> {
    use proptest::num::f32::{INFINITE, NEGATIVE, NORMAL, POSITIVE, SUBNORMAL, ZERO};
    POSITIVE | NEGATIVE | NORMAL | SUBNORMAL | ZERO | INFINITE
}

fn padding() -> impl Strategy<Value = Spacing> {
    prop_oneof![
        any::<u32>().prop_map(Spacing::uniform),
        any::<(u32, u32)>().prop_map(|(x, y)| Spacing::xy(x, y)),
        any::<[u32; 4]>().prop_map(|[top, right, bottom, left]| Spacing { top, right, bottom, left }),
    ]
}

fn item_spacing() -> impl Strategy<Value = ItemSpacing> {
    prop_oneof![
        any::<u32>().prop_map(ItemSpacing::uniform),
        any::<(u32, u32)>().prop_map(|(x, y)| ItemSpacing { x, y }),
    ]
}

fn dock() -> impl Strategy<Value = DockSettings> {
    // TOML integers are i64, so a config file cannot hold a larger delay.
    let delay = 0..=i64::MAX as u64;
    (
        (any::<u32>(), item_spacing(), padding(), any::<i32>(), text(8), float(), text(8), any::<bool>()),
        (delay.clone(), delay, any::<u32>(), float(), any::<bool>(), any::<bool>(), any::<bool>()),
    )
        .prop_map(
            |(
                (icon_size, spacing, padding, negative_vertical_offset, background_color, background_opacity, indicator_color, auto_hide),
                (auto_hide_delay_ms, auto_show_delay_ms, corner_radius, magnification, locked, hide_windows_taskbar, hide_in_fullscreen),
            )| DockSettings {
                icon_size,
                spacing,
                padding,
                negative_vertical_offset,
                background_color,
                background_opacity,
                indicator_color,
                auto_hide,
                auto_hide_delay_ms,
                auto_show_delay_ms,
                corner_radius,
                magnification,
                locked,
                hide_windows_taskbar,
                hide_in_fullscreen,
            },
        )
}

// The first alternative of each `prop_oneof!` is where shrinking ends up, so the plain,
// documented shape comes first and a minimal counterexample carries nothing it does not need.
fn layout() -> impl Strategy<Value = Layout> {
    prop_oneof![
        3 => Just(Layout::Documented),
        1 => Just(Layout::MentionAboveDock),
        1 => Just(Layout::MentionInsideDock),
        1 => Just(Layout::DockAfterItems),
    ]
}

fn existing_file() -> BoxedStrategy<Existing> {
    let hand_written = (layout(), vec(comment(), 0..3), any::<bool>(), dock(), any::<u16>(), any::<bool>(), items(), any::<bool>())
        .prop_map(|(layout, comments, template_note, dock, written_keys, old_key_names, items, crlf)| {
            Existing::HandWritten { layout, comments, template_note, dock, written_keys, old_key_names, items, crlf }
        })
        .boxed();
    let saved = (dock(), items()).prop_map(|(dock, items)| Existing::SavedByRdock(Config { dock, items })).boxed();
    let mut kinds = vec![(3, hand_written), (1, saved)];
    if !SHIPPED.is_empty() {
        kinds.push((1, (0..SHIPPED.len()).prop_map(Existing::Shipped).boxed()));
    }
    proptest::strategy::Union::new_weighted(kinds).boxed()
}

fn case(existing: impl Strategy<Value = Existing>) -> impl Strategy<Value = Case> {
    (existing, items(), dock(), proptest::bool::weighted(0.2)).prop_map(
        |(existing, items, dock, dock_replaced)| Case { existing, items, dock, dock_replaced },
    )
}

// ───────────────────────── the properties ─────────────────────────

#[derive(Debug, Clone, Copy, PartialEq)]
enum Prop {
    /// P1: after a save over an existing config.toml, load returns the saved items.
    Items,
    /// P2: after a save over an existing config.toml, load returns the saved dock settings.
    Dock,
    /// P3: after a save to a new file, load returns the saved items and dock settings.
    NewFile,
}

const PROPS: [Prop; 3] = [Prop::Items, Prop::Dock, Prop::NewFile];

impl Prop {
    fn label(self) -> &'static str {
        match self {
            Prop::Items => "P1 items survive a save over an existing config.toml",
            Prop::Dock => "P2 dock settings survive a save over an existing config.toml",
            Prop::NewFile => "P3 a config saved to a new file loads back identical",
        }
    }

    fn cases(self) -> BoxedStrategy<Case> {
        match self {
            Prop::Items | Prop::Dock => case(existing_file()).boxed(),
            Prop::NewFile => case(Just(Existing::NoFile)).boxed(),
        }
    }
}

/// What happened when the case was played against the real `Config::save` / `Config::load`.
#[derive(Default)]
struct Replay {
    /// Text of the file before the save, when there was one.
    before: Option<String>,
    /// Why the existing file could not be used as a starting point.
    unusable: Option<String>,
    saved: Option<Config>,
    /// Text of the file after the save.
    after: Option<String>,
    reloaded: Option<Result<Config, String>>,
}

fn replay(case: &Case, dir: &Path) -> Replay {
    let path = dir.join("config.toml");
    let _ = std::fs::remove_file(&path);
    let mut r = Replay::default();
    match &case.existing {
        Existing::NoFile => {}
        Existing::HandWritten { layout, comments, template_note, dock, written_keys, old_key_names, items, crlf } => {
            let text = hand_written_text(layout, comments, *template_note, dock, *written_keys, *old_key_names, items);
            let text = if *crlf { text.replace('\n', "\r\n") } else { text };
            std::fs::write(&path, text).expect("harness: cannot write scratch config.toml");
        }
        Existing::Shipped(i) => {
            std::fs::write(&path, &SHIPPED[*i].1).expect("harness: cannot write scratch config.toml");
        }
        Existing::SavedByRdock(earlier) => {
            if let Err(e) = earlier.save(&path) {
                r.unusable = Some(format!("{e:#}"));
                return r;
            }
        }
    }
    let mut dock = case.dock.clone();
    if !matches!(case.existing, Existing::NoFile) {
        r.before = std::fs::read_to_string(&path).ok();
        // rDock always has the file loaded before it saves over it.
        match Config::load(&path) {
            Ok(loaded) if !case.dock_replaced => dock = loaded.dock,
            Ok(_) => {}
            Err(e) => {
                r.unusable = Some(format!("{e:#}"));
                return r;
            }
        }
    }
    let to_save = Config { dock, items: case.items.clone() };
    let save_error = to_save.save(&path).err().map(|e| format!("{e:#}"));
    r.after = std::fs::read_to_string(&path).ok();
    r.reloaded = Some(match save_error {
        Some(e) => Err(format!("Config::save itself failed: {e}")),
        None => Config::load(&path).map_err(|e| format!("{e:#}")),
    });
    r.saved = Some(to_save);
    r
}

enum Outcome {
    Holds,
    /// The property is broken; the text says how, in rDock's terms.
    Broken(String),
    /// The case does not exercise this property (its starting file is another property's break).
    Skip(String),
    /// The harness wrote a starting file `Config::load` rejects: fix the harness, not rDock.
    HarnessError(String),
}

/// First dock setting where the reloaded value differs from the saved one. `Debug` prints
/// every field of the config.rs structs, so no field can be left out of the comparison.
fn dock_difference(saved: &DockSettings, back: &DockSettings) -> Option<String> {
    let (a, b) = (format!("{saved:#?}"), format!("{back:#?}"));
    let (x, y) = a.lines().zip(b.lines()).find(|(x, y)| x != y)?;
    Some(format!("dock settings: saved `{}`, came back `{}`", x.trim(), y.trim()))
}

fn items_difference(saved: &[DockItem], back: &[DockItem]) -> Option<String> {
    if saved.len() != back.len() {
        return Some(format!("saved {} item(s), {} came back", saved.len(), back.len()));
    }
    saved.iter().zip(back).enumerate().find_map(|(i, (a, b))| {
        let (a, b) = (format!("{a:?}"), format!("{b:?}"));
        (a != b).then(|| format!("item {i} was saved as {a} and came back as {b}"))
    })
}

fn judge(prop: Prop, case: &Case, r: &Replay) -> Outcome {
    if let Some(why) = &r.unusable {
        return match case.existing {
            Existing::HandWritten { .. } => {
                Outcome::HarnessError(format!("Config::load rejects the generated starting file: {why}"))
            }
            Existing::Shipped(i) => {
                Outcome::Broken(format!("{} from the repo does not load as shipped: {why}", SHIPPED[i].0))
            }
            _ => Outcome::Skip(format!("the earlier Save As output is unusable (P3's business): {why}")),
        };
    }
    let saved = r.saved.as_ref().expect("replay ran the save");
    let back = match r.reloaded.as_ref().expect("replay ran the load") {
        Ok(back) => back,
        Err(e) => return Outcome::Broken(format!("config.toml no longer loads after the save: {e}")),
    };
    let items = || items_difference(&saved.items, &back.items);
    let dock = || dock_difference(&saved.dock, &back.dock);
    let difference = match prop {
        Prop::Items => items(),
        Prop::Dock => dock(),
        Prop::NewFile => items().or_else(dock),
    };
    match difference {
        None => Outcome::Holds,
        Some(d) => Outcome::Broken(d),
    }
}

// ───────────────────────── open findings ─────────────────────────
//
// Each entry is an input class where the code at the sync commit breaks a property. The
// properties above are not narrowed for them: the "all inputs" runs still check everything
// and still fail. The entries only let the "outside open findings" runs stay green, so a
// new break is not hidden behind an old one. When the product code fixes a finding, delete
// its entry here; the guard then covers that input class too.

struct Finding {
    id: &'static str,
    title: &'static str,
    prop: Prop,
    /// Is the case inside this input class?
    applies: fn(&Case) -> bool,
    /// Move the case out of the class and change nothing else.
    strip: fn(&mut Case),
    /// One realistic member of the class.
    example: fn() -> Case,
}

/// `serialize_items` writes `path = '...'` and `icon = '...'`; these end or break a TOML
/// literal string.
fn breaks_literal_string(c: char) -> bool {
    c == '\'' || c == '\u{7f}'
}

/// `serialize_items` writes names, args and special with Rust's `{:?}`, which prints these
/// characters as `\0` or `\u{...}`. TOML accepts neither spelling.
fn breaks_debug_quoting(c: char) -> bool {
    c == '\0' || format!("{:?}", c.to_string()).contains("\\u{")
}

fn without(s: &str, bad: fn(char) -> bool) -> String {
    s.chars().filter(|c| !bad(*c)).collect()
}

fn path_text(p: &Path) -> String {
    p.to_string_lossy().into_owned()
}

fn hand_written(layout: Layout, dock: DockSettings, items: Vec<DockItem>) -> Existing {
    Existing::HandWritten {
        template_note: layout == Layout::Documented,
        layout,
        comments: vec![],
        dock,
        written_keys: 0b1,
        old_key_names: false,
        items,
        crlf: false,
    }
}

fn app(name: &str, path: &str) -> DockItem {
    DockItem {
        name: name.to_string(),
        path: PathBuf::from(path),
        icon: None,
        args: vec![],
        separator: false,
        special: None,
    }
}

fn items_edit(existing: Existing, items: Vec<DockItem>) -> Case {
    Case { existing, items, dock: DockSettings::default(), dock_replaced: false }
}

const OPEN_FINDINGS: &[Finding] = &[
    Finding {
        id: "F1",
        title: "an item path or icon path containing an apostrophe",
        prop: Prop::Items,
        applies: |c| {
            c.items.iter().any(|i| {
                path_text(&i.path).contains(breaks_literal_string)
                    || i.icon.as_deref().is_some_and(|p| path_text(p).contains(breaks_literal_string))
            })
        },
        strip: |c| {
            for i in &mut c.items {
                i.path = PathBuf::from(without(&path_text(&i.path), breaks_literal_string));
                i.icon = i.icon.take().map(|p| PathBuf::from(without(&path_text(&p), breaks_literal_string)));
            }
        },
        example: || {
            let civ = r"C:\Program Files (x86)\Steam\steamapps\common\Sid Meier's Civilization VI\Base\Binaries\Win64Steam\CivilizationVI.exe";
            items_edit(
                hand_written(Layout::Documented, DockSettings::default(), vec![]),
                vec![app("Civilization VI", civ)],
            )
        },
    },
    Finding {
        id: "F2",
        title: "an item name, argument or special slug with a combining mark, emoji variation selector or control character",
        prop: Prop::Items,
        applies: |c| {
            c.items.iter().any(|i| {
                i.name.contains(breaks_debug_quoting)
                    || i.args.iter().any(|a| a.contains(breaks_debug_quoting))
                    || i.special.as_deref().is_some_and(|s| s.contains(breaks_debug_quoting))
            })
        },
        strip: |c| {
            for i in &mut c.items {
                i.name = without(&i.name, breaks_debug_quoting);
                i.args = i.args.iter().map(|a| without(a, breaks_debug_quoting)).collect();
                i.special = i.special.take().map(|s| without(&s, breaks_debug_quoting));
            }
        },
        example: || {
            // U+2764 U+FE0F: the red heart as the Windows emoji panel (Win+.) types it.
            items_edit(
                hand_written(Layout::Documented, DockSettings::default(), vec![]),
                vec![app("\u{2764}\u{fe0f} Games", r"C:\Games")],
            )
        },
    },
    Finding {
        id: "F3",
        title: "dock settings replaced in memory before the save (\"Reset Settings\", \"Load Config\")",
        prop: Prop::Dock,
        applies: |c| c.dock_replaced && !matches!(c.existing, Existing::NoFile),
        strip: |c| c.dock_replaced = false,
        example: || {
            // config.toml says icon_size = 64; the user picks "Reset Settings".
            let on_disk = DockSettings { icon_size: 64, ..DockSettings::default() };
            Case {
                existing: hand_written(Layout::Documented, on_disk, vec![app("Explorer", r"C:\Windows\explorer.exe")]),
                items: vec![app("Explorer", r"C:\Windows\explorer.exe")],
                dock: DockSettings::default(),
                dock_replaced: true,
            }
        },
    },
    Finding {
        id: "F4",
        title: "a config.toml whose first `[[items]]` text is not where the items start",
        prop: Prop::Dock,
        applies: |c| match &c.existing {
            Existing::HandWritten { layout, .. } => *layout != Layout::Documented,
            Existing::SavedByRdock(earlier) => earlier.items.is_empty(),
            Existing::NoFile | Existing::Shipped(_) => false,
        },
        strip: |c| match &mut c.existing {
            Existing::HandWritten { layout, .. } => *layout = Layout::Documented,
            Existing::SavedByRdock(earlier) if earlier.items.is_empty() => {
                earlier.items.push(DockItem::new_separator())
            }
            _ => {}
        },
        example: || {
            // A hand-arranged file: items on top, `[dock]` below. The user drags an icon.
            let on_disk = DockSettings { icon_size: 64, ..DockSettings::default() };
            let explorer = app("Explorer", r"C:\Windows\explorer.exe");
            let notepad = app("Notepad", r"C:\Windows\notepad.exe");
            items_edit(
                hand_written(Layout::DockAfterItems, on_disk, vec![explorer.clone(), notepad.clone()]),
                vec![notepad, explorer],
            )
        },
    },
];

fn strip_open_findings(mut case: Case) -> Case {
    for f in OPEN_FINDINGS {
        (f.strip)(&mut case);
    }
    case
}

// ───────────────────────── running and reporting ─────────────────────────

/// Search `cases` generated cases for one that breaks `prop`; return the shrunk one.
fn search(prop: Prop, strategy: BoxedStrategy<Case>, cases: u32, seed: u64, dir: &Path) -> Option<Case> {
    let mut seed_bytes = [0u8; 32];
    seed_bytes[..8].copy_from_slice(&seed.to_le_bytes());
    seed_bytes[8] = prop as u8;
    let config = RunConfig { cases, failure_persistence: None, ..RunConfig::default() };
    let mut runner = TestRunner::new_with_rng(config, TestRng::from_seed(RngAlgorithm::ChaCha, &seed_bytes));
    let result = runner.run(&strategy, |case| match judge(prop, &case, &replay(&case, dir)) {
        Outcome::Holds => Ok(()),
        Outcome::Skip(why) => Err(TestCaseError::reject(why)),
        Outcome::Broken(why) | Outcome::HarnessError(why) => Err(TestCaseError::fail(why)),
    });
    match result {
        Ok(()) => None,
        Err(TestError::Fail(_, case)) => Some(case),
        Err(TestError::Abort(why)) => {
            println!("HARNESS ERROR  generator gave up: {why}");
            std::process::exit(1);
        }
    }
}

/// Quote a file. A long one keeps its top and its tail, where the items are.
fn indent(text: &str) -> String {
    let lines: Vec<&str> = text.lines().collect();
    let quote = |ls: &[&str]| ls.iter().map(|l| format!("        | {l}\n")).collect::<String>();
    if lines.len() <= 40 {
        return quote(&lines);
    }
    let (top, tail) = (&lines[..12], &lines[lines.len() - 28..]);
    format!("{}        | ... ({} lines not shown)\n{}", quote(top), lines.len() - 40, quote(tail))
}

/// Tell the counterexample as the steps rDock takes.
fn narrate(case: &Case, r: &Replay, why: &str) {
    println!("    counterexample, as steps in rDock:");
    match (&case.existing, &r.before) {
        (Existing::NoFile, _) => println!("    1. No file exists at the chosen path (\"Save Config As...\" to a new name)."),
        (Existing::SavedByRdock(_), Some(text)) => {
            print!("    1. config.toml on disk, written earlier by rDock's \"Save Config As...\":\n{}", indent(text))
        }
        (Existing::Shipped(i), Some(text)) => {
            print!("    1. config.toml on disk is {} from the repo, unedited:\n{}", SHIPPED[*i].0, indent(text))
        }
        (_, Some(text)) => print!("    1. config.toml on disk, hand-written:\n{}", indent(text)),
        (_, None) => println!("    1. The starting file could not be created."),
    }
    if let Some(saved) = &r.saved {
        let source = if matches!(case.existing, Existing::NoFile) {
            "the dock settings listed last"
        } else if case.dock_replaced {
            "dock settings replaced in memory (\"Reset Settings\" / \"Load Config\"), listed last"
        } else {
            "the dock settings loaded from that file"
        };
        println!("    2. In memory when the dock saves: {} item(s) and {source}:", saved.items.len());
        for (i, item) in saved.items.iter().enumerate() {
            println!("        | item {i}: {item:?}");
        }
        if matches!(case.existing, Existing::NoFile) || case.dock_replaced {
            println!("        | dock: {:?}", saved.dock);
        }
    }
    if let Some(text) = &r.after {
        print!("    3. Config::save writes:\n{}", indent(text));
    }
    println!("    4. Config::load of that file: {why}");
}

fn env_number(name: &str, default: u64) -> u64 {
    match std::env::var(name) {
        Ok(v) => v.parse().unwrap_or_else(|_| panic!("{name} must be a whole number, got {v:?}")),
        Err(_) => default,
    }
}

fn main() {
    let cases = env_number("RDOCK_FV_CASES", 3000) as u32;
    let seed = env_number("RDOCK_FV_SEED", 113);
    let dir = std::env::var_os("RDOCK_FV_TMP")
        .map(PathBuf::from)
        .unwrap_or_else(|| std::env::temp_dir().join(format!("rdock-config-roundtrip-{}", std::process::id())));
    std::fs::create_dir_all(&dir).expect("harness: cannot create scratch directory");

    println!("rDock config save -> load round-trip, {cases} generated cases per run, seed {seed}");
    let names: Vec<&str> = SHIPPED.iter().map(|(name, _)| name.as_str()).collect();
    println!("starting files taken from the repo: {}", if names.is_empty() { "none (RDOCK_FV_SHIPPED is not set)".to_string() } else { names.join(", ") });
    let mut new_breaks: Vec<String> = Vec::new();
    let mut still_open: Vec<&str> = Vec::new();

    println!("\n[1/3] outside open findings: every run must pass");
    for prop in PROPS {
        let guard = prop.cases().prop_map(strip_open_findings).boxed();
        match search(prop, guard, cases, seed, &dir) {
            None => println!("PASS   {}", prop.label()),
            Some(case) => {
                let r = replay(&case, &dir);
                match judge(prop, &case, &r) {
                    Outcome::HarnessError(why) => {
                        println!("HARNESS ERROR  {}: {why}", prop.label());
                        narrate(&case, &r, &why);
                        new_breaks.push(format!("harness error in {}", prop.label()));
                    }
                    Outcome::Broken(why) => {
                        println!("BREAK  {}", prop.label());
                        narrate(&case, &r, &why);
                        new_breaks.push(prop.label().to_string());
                    }
                    _ => {
                        println!("HARNESS ERROR  {}: a failing case stopped failing when replayed", prop.label());
                        new_breaks.push(format!("unstable result in {}", prop.label()));
                    }
                }
            }
        }
    }

    println!("\n[2/3] open findings, one pinned example each");
    for f in OPEN_FINDINGS {
        let case = (f.example)();
        let r = replay(&case, &dir);
        match judge(f.prop, &case, &r) {
            Outcome::Broken(why) => {
                println!("OPEN   {} {} (breaks {})", f.id, f.title, f.prop.label());
                narrate(&case, &r, &why);
                still_open.push(f.id);
            }
            Outcome::Holds => println!(
                "GONE   {} {}: the example now round-trips. Delete the {} entry from OPEN_FINDINGS and rerun.",
                f.id, f.title, f.id
            ),
            Outcome::Skip(why) | Outcome::HarnessError(why) => {
                println!("HARNESS ERROR  {} example cannot be replayed: {why}", f.id);
                new_breaks.push(format!("harness error in {} example", f.id));
            }
        }
    }

    println!("\n[3/3] all inputs: the properties as stated, nothing excluded");
    for prop in PROPS {
        let Some(case) = search(prop, prop.cases(), cases, seed, &dir) else {
            println!("PASS   {}", prop.label());
            continue;
        };
        let r = replay(&case, &dir);
        let why = match judge(prop, &case, &r) {
            Outcome::Broken(why) | Outcome::HarnessError(why) | Outcome::Skip(why) => why,
            Outcome::Holds => "a failing case stopped failing when replayed".to_string(),
        };
        // The counterexample belongs to open findings only if leaving their input classes makes it pass.
        let holds_without = |strip: &dyn Fn(&mut Case)| {
            let mut stripped = case.clone();
            strip(&mut stripped);
            matches!(judge(prop, &stripped, &replay(&stripped, &dir)), Outcome::Holds)
        };
        let mut explained: Vec<&str> = OPEN_FINDINGS
            .iter()
            .filter(|f| (f.applies)(&case) && holds_without(&|c: &mut Case| (f.strip)(c)))
            .map(|f| f.id)
            .collect();
        if explained.is_empty() && holds_without(&|c: &mut Case| *c = strip_open_findings(c.clone())) {
            explained = OPEN_FINDINGS.iter().filter(|f| (f.applies)(&case)).map(|f| f.id).collect();
        }
        if explained.is_empty() {
            println!("BREAK  {} (not inside any open finding)", prop.label());
            new_breaks.push(prop.label().to_string());
        } else {
            println!("KNOWN  {}: fails only inside open finding {}", prop.label(), explained.join(", "));
            for id in explained {
                if !still_open.contains(&id) {
                    still_open.push(id);
                }
            }
        }
        narrate(&case, &r, &why);
    }

    let _ = std::fs::remove_dir_all(&dir);
    println!();
    if !new_breaks.is_empty() {
        println!("VERDICT: NEW BREAK in {}", new_breaks.join("; "));
        std::process::exit(1);
    }
    if !still_open.is_empty() {
        println!("VERDICT: no new break; open findings still reproduce: {}", still_open.join(", "));
        std::process::exit(2);
    }
    println!("VERDICT: clean, every property holds on all generated inputs");
}
