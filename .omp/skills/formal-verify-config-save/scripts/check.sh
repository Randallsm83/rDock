#!/usr/bin/env bash
# Check that Config::save followed by Config::load (src/config.rs) gives back the saved
# config. What the output means and what to do about it: ../SKILL.md
set -euo pipefail

SKILL="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
REPO="$(cd "$SKILL/../../.." && pwd)"
STATE="${XDG_STATE_HOME:-$HOME/.local/state}/verify-rdock/formal-verify-config-save"
CONFIG_RS="$REPO/src/config.rs"
MODE=check

usage() {
  cat <<'EOF'
usage: check.sh [--config-rs FILE] [--self-test | --reseed-lock]

  (no option)       check src/config.rs of this working tree
  --config-rs FILE  check another copy of config.rs
  --self-test       break config.rs five known ways in a scratch copy and confirm that
                    each break is reported
  --reseed-lock     rebuild harness/Cargo.lock from the repo's Cargo.lock

environment: RDOCK_FV_CASES (generated cases per run, default 3000), RDOCK_FV_SEED (default 113)

exit: 0 every property holds        2 no new break, open findings still reproduce
      1 new break or harness error  3 harness does not compile against config.rs
      4 harness/Cargo.lock is out of step with the repo's Cargo.lock
EOF
}

while [ $# -gt 0 ]; do
  case "$1" in
    --config-rs) CONFIG_RS="${2:?--config-rs needs a file}"; shift 2 ;;
    --self-test) MODE=self-test; shift ;;
    --reseed-lock) MODE=reseed-lock; shift ;;
    -h|--help) usage; exit 0 ;;
    *) echo "unknown argument: $1" >&2; usage >&2; exit 64 ;;
  esac
done

for tool in cargo rustc perl awk; do
  command -v "$tool" >/dev/null 2>&1 || {
    echo "$tool is not on PATH (agent shell: source ~/.config/zsh/agent-env.zsh first)" >&2
    exit 69
  }
done

export CARGO_TARGET_DIR="$STATE/target"
BUILD="$STATE/build"

sha256() {
  if command -v sha256sum >/dev/null 2>&1; then sha256sum "$1"; else shasum -a 256 "$1"; fi | cut -d' ' -f1
}

# "name version" for every package in a Cargo.lock.
pins() {
  awk '/^name = /{n=$3} /^version = /{print n, $3}' "$1" | tr -d '"\r' | LC_ALL=C sort -u
}

# "name version" for the packages config.rs is compiled against in the harness:
# anyhow, serde, toml and everything they pull in.
product_pins() {
  awk '
    /^name = /         { n = $3; gsub(/"/, "", n) }
    /^version = /      { v = $3; gsub(/"/, "", v); ver[n] = v }
    /^dependencies = / { in_deps = 1; next }
    in_deps && /^\]/   { in_deps = 0 }
    in_deps            { d = $1; gsub(/[",]/, "", d); deps[n] = deps[n] " " d }
    END {
      todo = "anyhow serde toml"
      while (todo != "") {
        count = split(todo, queue, " "); todo = ""
        for (i = 1; i <= count; i++) if (!(queue[i] in seen)) { seen[queue[i]] = 1; todo = todo " " deps[queue[i]] }
      }
      for (p in seen) print p, ver[p]
    }' "$1" | tr -d '\r' | LC_ALL=C sort
}

# The harness must compile config.rs against the versions the repo pins.
lock_in_step() {
  local drift
  drift="$(awk 'NR==FNR { have[$0]=1; next } !($0 in have) { print "  " $0 }' \
    <(pins "$REPO/Cargo.lock") <(product_pins "$SKILL/harness/Cargo.lock"))"
  [ -z "$drift" ] && return 0
  echo "harness/Cargo.lock pins versions the repo's Cargo.lock does not have:" >&2
  echo "$drift" >&2
  echo "Run: $0 --reseed-lock   then rerun the check." >&2
  return 4
}

reseed_lock() {
  local dir="$STATE/reseed"
  rm -rf "$dir"; mkdir -p "$dir/src"
  cp "$SKILL/harness/Cargo.toml" "$dir/"
  cp "$SKILL/harness/src/main.rs" "$dir/src/main.rs"
  cp "$REPO/src/config.rs" "$dir/src/config.rs"
  # Starting from the repo's lock makes cargo keep every version the repo pins and add
  # only what proptest needs.
  cp "$REPO/Cargo.lock" "$dir/Cargo.lock"
  cargo metadata --format-version 1 --manifest-path "$dir/Cargo.toml" >/dev/null
  cp "$dir/Cargo.lock" "$SKILL/harness/Cargo.lock"
  echo "harness/Cargo.lock rebuilt from $REPO/Cargo.lock"
}

# Copy only when the content differs, so cargo does not rebuild for an unchanged file.
put() {
  cmp -s "$1" "$2" || cp "$1" "$2"
}

# check_one CONFIG_RS RUN_DIR: build the harness around that config.rs, run it, keep the
# output in RUN_DIR. Returns the exit code documented in usage().
check_one() {
  local config_rs="$1" run="$2" rc=0
  mkdir -p "$run" "$BUILD/src" "$BUILD/shipped"
  put "$SKILL/harness/Cargo.toml" "$BUILD/Cargo.toml"
  put "$SKILL/harness/Cargo.lock" "$BUILD/Cargo.lock"
  put "$SKILL/harness/src/main.rs" "$BUILD/src/main.rs"
  put "$config_rs" "$BUILD/src/config.rs"
  # Starting files rDock ships: the template main.rs writes on first run, and the sample.
  perl -0ne 'print $1 if /const DEFAULT_CONFIG_TEMPLATE: &str = r##"(.*?)"##;/s' \
    "$REPO/src/main.rs" > "$BUILD/shipped/DEFAULT_CONFIG_TEMPLATE"
  [ -s "$BUILD/shipped/DEFAULT_CONFIG_TEMPLATE" ] || {
    echo "cannot find 'const DEFAULT_CONFIG_TEMPLATE: &str = r##\"...\"##;' in src/main.rs;" >&2
    echo "update the extraction in $0 (SKILL.md, \"When the change is intended\")" >&2
    return 1
  }
  cp "$REPO/config.toml" "$BUILD/shipped/config.toml"
  {
    echo "date: $(date -u +%Y-%m-%dT%H:%M:%SZ)"
    echo "repo: $REPO"
    echo "commit: $(git -C "$REPO" rev-parse HEAD 2>/dev/null || echo 'not a git checkout')"
    echo "config.rs: $config_rs"
    echo "config.rs sha256: $(sha256 "$config_rs")"
    echo "toolchain: $(cargo --version); $(rustc --version)"
  } > "$run/meta.txt"
  if ! cargo build --locked --quiet --manifest-path "$BUILD/Cargo.toml" 2> "$run/build.txt"; then
    cat "$run/build.txt" >&2
    echo "The harness does not compile against this config.rs: a struct, field or signature" >&2
    echo "it uses changed. Update harness/src/main.rs (SKILL.md, \"When the change is intended\")." >&2
    echo "exit: 3" >> "$run/meta.txt"
    return 3
  fi
  RDOCK_FV_TMP="$STATE/tmp" RDOCK_FV_SHIPPED="$BUILD/shipped" \
    cargo run --locked --quiet --manifest-path "$BUILD/Cargo.toml" > "$run/output.txt" 2>&1 || rc=$?
  echo "exit: $rc" >> "$run/meta.txt"
  return "$rc"
}

# One broken variant of config.rs per line of defence. Each replaces one source line.
M_NAME=(reversed-items dropped-separator header-replaced swapped-padding-axes path-skipped-when-set)
M_EXPECT=(P1 P1 P2 P3 P3)
M_FROM=(
  'for (i, item) in self.items.iter().enumerate() {'
  'if item.separator {'
  'let header = original[..items_start].trim_end();'
  '[self.left, self.top].serialize(serializer)'
  '    p.as_os_str().is_empty()'
)
M_TO=(
  'for (i, item) in self.items.iter().rev().enumerate() {'
  'if false {'
  'let header = "[dock]";'
  '[self.top, self.left].serialize(serializer)'
  '    !p.as_os_str().is_empty()'
)

self_test() {
  local run="$1" i name dir rc missed=0
  rc=0; check_one "$CONFIG_RS" "$run/baseline" || rc=$?
  if [ "$rc" -ne 0 ] && [ "$rc" -ne 2 ]; then
    cat "$run/baseline/output.txt" 2>/dev/null || true
    echo "self-test: the unbroken config.rs already exits $rc; fix that first" >&2
    return 1
  fi
  echo "baseline   exit $rc on the unbroken config.rs"
  for i in "${!M_NAME[@]}"; do
    name="${M_NAME[$i]}"; dir="$run/$name"; mkdir -p "$dir"
    cp "$CONFIG_RS" "$dir/config.rs"
    if ! FROM="${M_FROM[$i]}" TO="${M_TO[$i]}" perl -0pi -e '
        my $n = () = /\Q$ENV{FROM}\E/g;
        $n == 1 or die "found the line $n times, expected once\n";
        s/\Q$ENV{FROM}\E/$ENV{TO}/' "$dir/config.rs"; then
      echo "STALE      $name: config.rs no longer has the line \"${M_FROM[$i]}\"; update M_FROM/M_TO in $0"
      missed=1; continue
    fi
    rc=0; check_one "$dir/config.rs" "$dir" || rc=$?
    if [ "$rc" -eq 1 ] && grep -q "^BREAK  ${M_EXPECT[$i]} " "$dir/output.txt"; then
      echo "caught     $name -> $(grep -m1 "^BREAK  ${M_EXPECT[$i]} " "$dir/output.txt")"
    else
      echo "MISSED     $name: expected exit 1 with a BREAK line for ${M_EXPECT[$i]}, got exit $rc (see $dir/output.txt)"
      missed=1
    fi
  done
  [ "$missed" -eq 0 ] || { echo "self-test: FAILED, the check does not catch every broken variant"; return 1; }
  echo "self-test: all ${#M_NAME[@]} broken variants caught"
}

RUN="$STATE/runs/$(date -u +%Y%m%dT%H%M%SZ)-$MODE"
case "$MODE" in
  reseed-lock) reseed_lock ;;
  self-test)
    lock_in_step
    rc=0; self_test "$RUN" || rc=$?
    echo "evidence: $RUN"
    exit "$rc" ;;
  check)
    lock_in_step
    rc=0; check_one "$CONFIG_RS" "$RUN" || rc=$?
    [ -f "$RUN/output.txt" ] && cat "$RUN/output.txt"
    echo "evidence: $RUN"
    exit "$rc" ;;
esac
