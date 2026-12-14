//! Repository automation for audiocpp-rs.
//!
//!   cargo xtask features [--check]       regenerate the model-<target> features of both
//!                                        crates (and docs/model-features.md) from the
//!                                        pinned audio.cpp's CMakeLists.txt
//!   cargo xtask check-abi [--compat | --update]
//!                                        prove audiocpp-sys/src/lib.rs against the pinned
//!                                        include/audiocpp.h. Default is strict (exact match +
//!                                        abi.lock hash); --compat passes on backwards-compatible
//!                                        additive minor bumps and fails only on breaking drift;
//!                                        --update writes audiocpp-sys/abi.lock after review.
//!   cargo xtask status [--fetch]         the audio.cpp pin against its release and main lanes
//!   cargo xtask bump [--allow-additive] [--report-file <path>]
//!                                        move the pin to audio.cpp's latest main commit, check
//!                                        the C ABI, and regenerate the model features. With
//!                                        --allow-additive (used by scheduled CI), additive minor
//!                                        C API additions keep the pin moving while writing a
//!                                        report for an abi-drift issue; breaking changes always
//!                                        stop with exit 1.
//!
//! Every --check / check-abi exits 1 when something is stale or broken, so CI can gate on it.

use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

const BEGIN: &str = "# BEGIN GENERATED MODEL FEATURES (cargo xtask features)";
const END: &str = "# END GENERATED MODEL FEATURES";

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).parent().expect("workspace root").to_path_buf()
}

fn audio_cpp() -> PathBuf {
    root().join("audiocpp-sys").join("audio.cpp")
}

fn flag_value(args: &[String], name: &str) -> Option<String> {
    args.windows(2).find_map(|w| (w[0] == name).then(|| w[1].clone()))
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let flag = |f: &str| args.iter().any(|a| a == f);
    let result = match args.first().map(String::as_str) {
        Some("features") => features(flag("--check")),
        Some("check-abi") => check_abi(flag("--update"), flag("--compat")),
        Some("status") => status(flag("--fetch")),
        Some("bump") => bump(flag("--allow-additive"), flag_value(&args, "--report-file").as_deref()),
        _ => {
            eprintln!(
                "usage: cargo xtask <features [--check] | check-abi [--compat | --update] | \
                 status [--fetch] | bump [--allow-additive] [--report-file <path>]>"
            );
            return ExitCode::from(2);
        }
    };
    match result {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(e) => {
            eprintln!("xtask: {e}");
            ExitCode::FAILURE
        }
    }
}

// ---------------------------------------------------------------------------
// features
// ---------------------------------------------------------------------------
/// (target, aliases) for every `audiocpp_add_model(<target> ...)` block.
fn model_targets() -> Result<Vec<(String, Vec<String>)>, String> {
    let path = audio_cpp().join("CMakeLists.txt");
    let text = fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut out: Vec<(String, Vec<String>)> = Vec::new();
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix("audiocpp_add_model(") {
            let name: String = rest.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
            if !name.is_empty() {
                out.push((name, Vec::new()));
            }
        } else if let Some(rest) = line.trim_start().strip_prefix("ALIASES") {
            if line.starts_with(char::is_whitespace) {
                if let Some(last) = out.last_mut() {
                    last.1.extend(rest.split_whitespace().map(str::to_string));
                }
            }
        }
    }
    if out.is_empty() {
        return Err(format!("no audiocpp_add_model(...) found in {}", path.display()));
    }
    out.sort();
    Ok(out)
}

fn replace_block(text: &str, body: &str) -> Result<String, String> {
    let start = text.find(BEGIN).ok_or("missing BEGIN marker")?;
    let end = text.find(END).ok_or("missing END marker")?;
    Ok(format!("{}{}\n{}{}", &text[..start], BEGIN, body, &text[end..]))
}

fn features(check: bool) -> Result<bool, String> {
    let targets = model_targets()?;
    let sys_body: String = targets.iter().map(|(t, _)| format!("model-{t} = []\n")).collect();
    let safe_body: String =
        targets.iter().map(|(t, _)| format!("model-{t} = [\"audiocpp-sys/model-{t}\"]\n")).collect();
    let mut doc = String::from(
        "# Model features\n\n> Generated by `cargo xtask features` from the pinned audio.cpp's `CMakeLists.txt`. Do not edit.\n\n\
         One Cargo feature per audio.cpp model target. Enable a feature on `audiocpp` (or `audiocpp-sys`) to compile \
         that family into the library; no model feature builds the core runtime only. Aliases are the other names \
         audio.cpp accepts for the same target (for `AUDIOCPP_MODELS`).\n\n",
    );
    doc.push_str(&format!("{} targets.\n\n| Feature | Aliases |\n|---|---|\n", targets.len()));
    for (t, aliases) in &targets {
        doc.push_str(&format!(
            "| `model-{t}` | {} |\n",
            aliases.iter().map(|a| format!("`{a}`")).collect::<Vec<_>>().join(" ")
        ));
    }

    let files = [
        (root().join("audiocpp-sys").join("Cargo.toml"), Some(sys_body)),
        (root().join("audiocpp").join("Cargo.toml"), Some(safe_body)),
        (root().join("docs").join("model-features.md"), None),
    ];
    let mut fresh = true;
    for (path, body) in files {
        let current = fs::read_to_string(&path).unwrap_or_default();
        let wanted = match body {
            Some(body) => replace_block(&current, &body).map_err(|e| format!("{}: {e}", path.display()))?,
            None => doc.clone(),
        };
        if current != wanted {
            if check {
                eprintln!("stale: {}", path.display());
                fresh = false;
            } else {
                fs::write(&path, wanted).map_err(|e| format!("{}: {e}", path.display()))?;
                println!("wrote {}", path.display());
            }
        }
    }
    if check && fresh {
        println!("model features match audio.cpp ({} targets)", targets.len());
    } else if !check {
        println!("{} model targets", targets.len());
    }
    Ok(fresh || !check)
}

// ---------------------------------------------------------------------------
// check-abi (3-tier: Clean / Additive / Breaking)
// ---------------------------------------------------------------------------
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AbiTier {
    /// Exact match against header and `abi.lock`.
    Clean,
    /// Same major, header minor >= bindings minor, every bound function matches;
    /// new functions, minor/patch bump, or header text changed since `abi.lock`.
    Additive,
    /// Major version mismatch, older header minor, removed function, or parameter
    /// count change in an already-bound function.
    Breaking,
}

impl AbiTier {
    fn as_str(self) -> &'static str {
        match self {
            AbiTier::Clean => "clean",
            AbiTier::Additive => "additive",
            AbiTier::Breaking => "breaking",
        }
    }
}

struct AbiReport {
    tier: AbiTier,
    header_abi: (u32, u32, u32),
    bindings_abi: (u32, u32, u32),
    header_fn_count: usize,
    bindings_fn_count: usize,
    digest: String,
    describe: String,
    breaking_issues: Vec<String>,
    unbound_functions: Vec<(String, usize)>,
    additive_notes: Vec<String>,
}

impl AbiReport {
    fn header_abi_string(&self) -> String {
        format!("{}.{}.{}", self.header_abi.0, self.header_abi.1, self.header_abi.2)
    }

    fn bindings_abi_string(&self) -> String {
        format!("{}.{}.{}", self.bindings_abi.0, self.bindings_abi.1, self.bindings_abi.2)
    }

    fn lock_contents(&self) -> String {
        format!(
            "# Written by `cargo xtask check-abi --update` after the bindings were reviewed\n\
             # against this header. A different hash means the header changed: review\n\
             # audiocpp-sys/src/lib.rs, then update.\n\
             header = \"include/audiocpp.h\"\n\
             sha256 = \"{}\"\n\
             abi = \"{}\"\n\
             reviewed-at = \"{}\"\n",
            self.digest,
            self.header_abi_string(),
            self.describe,
        )
    }

    /// Whether the bindings match every function and ABI version constant in the header
    /// (allowing `check-abi --update` to write `abi.lock`).
    fn exact_bindings_match(&self) -> bool {
        self.breaking_issues.is_empty() && self.unbound_functions.is_empty() && self.header_abi == self.bindings_abi
    }
}

/// Number of parameters in a `(...)` list ("void" or empty = 0).
fn arity(params: &str) -> usize {
    let p = params.trim();
    if p.is_empty() || p == "void" {
        0
    } else {
        p.split(',').count()
    }
}

/// function name -> parameter count, from every `AUDIOCPP_API ... name(...)` declaration.
fn header_functions(header: &str) -> BTreeMap<String, usize> {
    let mut out = BTreeMap::new();
    let mut rest = header;
    while let Some(pos) = rest.find("AUDIOCPP_API ") {
        rest = &rest[pos + "AUDIOCPP_API ".len()..];
        let Some(open) = rest.find('(') else { break };
        let Some(close) = rest[open..].find(')') else { break };
        let head = &rest[..open];
        let name: String = head
            .trim_end()
            .chars()
            .rev()
            .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
            .collect::<String>()
            .chars()
            .rev()
            .collect();
        if name.starts_with("audiocpp_") {
            out.insert(name, arity(&rest[open + 1..open + close]));
        }
        rest = &rest[open + close..];
    }
    out
}

/// function name -> parameter count, from every `pub fn audiocpp_...(...)` in the bindings.
fn rust_functions(src: &str) -> BTreeMap<String, usize> {
    let mut out = BTreeMap::new();
    let mut rest = src;
    while let Some(pos) = rest.find("pub fn audiocpp_") {
        rest = &rest[pos + "pub fn ".len()..];
        let Some(open) = rest.find('(') else { break };
        let name = rest[..open].trim().to_string();
        // Parameters may contain `(` only inside an Option<unsafe extern fn(...)> type,
        // which no function parameter uses; count to the matching `)`.
        let Some(close) = rest[open..].find(')') else { break };
        let params = &rest[open + 1..open + close];
        let n = params.split(',').filter(|p| !p.trim().is_empty()).count();
        out.insert(name, n);
        rest = &rest[open + close..];
    }
    out
}

fn define(header: &str, name: &str) -> Option<u32> {
    header.lines().find_map(|l| {
        let mut it = l.split_whitespace();
        (it.next() == Some("#define") && it.next() == Some(name)).then(|| it.next()?.parse().ok())?
    })
}

fn rust_const(src: &str, name: &str) -> Option<u32> {
    let needle = format!("pub const {name}: u32 = ");
    let start = src.find(&needle)? + needle.len();
    src[start..].split(';').next()?.trim().parse().ok()
}

fn inspect_abi() -> Result<AbiReport, String> {
    let header_path = audio_cpp().join("include").join("audiocpp.h");
    let bindings_path = root().join("audiocpp-sys").join("src").join("lib.rs");
    let lock_path = root().join("audiocpp-sys").join("abi.lock");
    let header = fs::read_to_string(&header_path).map_err(|e| format!("{}: {e}", header_path.display()))?;
    let bindings = fs::read_to_string(&bindings_path).map_err(|e| format!("{}: {e}", bindings_path.display()))?;

    let c_fns = header_functions(&header);
    let rs_fns = rust_functions(&bindings);

    let mut breaking_issues = Vec::new();
    let mut unbound_functions = Vec::new();
    let mut additive_notes = Vec::new();

    for (name, &c_arity) in &c_fns {
        match rs_fns.get(name) {
            None => unbound_functions.push((name.clone(), c_arity)),
            Some(&rs_arity) if rs_arity != c_arity => {
                breaking_issues
                    .push(format!("parameter count differs: `{name}`: header {c_arity}, bindings {rs_arity}"));
            }
            _ => {}
        }
    }
    for name in rs_fns.keys().filter(|k| !c_fns.contains_key(*k)) {
        breaking_issues.push(format!("bound function removed from header: `{name}`"));
    }

    let c_major = define(&header, "AUDIOCPP_ABI_VERSION_MAJOR");
    let c_minor = define(&header, "AUDIOCPP_ABI_VERSION_MINOR");
    let c_patch = define(&header, "AUDIOCPP_ABI_VERSION_PATCH");
    let r_major = rust_const(&bindings, "AUDIOCPP_ABI_VERSION_MAJOR");
    let r_minor = rust_const(&bindings, "AUDIOCPP_ABI_VERSION_MINOR");
    let r_patch = rust_const(&bindings, "AUDIOCPP_ABI_VERSION_PATCH");

    let (Some(cm), Some(cn), Some(cp)) = (c_major, c_minor, c_patch) else {
        return Err("missing AUDIOCPP_ABI_VERSION_* defines in include/audiocpp.h".into());
    };
    let (Some(rm), Some(rn), Some(rp)) = (r_major, r_minor, r_patch) else {
        return Err("missing AUDIOCPP_ABI_VERSION_* constants in audiocpp-sys/src/lib.rs".into());
    };

    if cm != rm {
        breaking_issues.push(format!("AUDIOCPP_ABI_VERSION_MAJOR changed: header {cm}, bindings {rm}"));
    } else if cn < rn {
        breaking_issues
            .push(format!("AUDIOCPP_ABI_VERSION_MINOR went backwards: header {cm}.{cn}.{cp}, bindings {rm}.{rn}.{rp}"));
    } else if (cn, cp) != (rn, rp) {
        additive_notes.push(format!("C ABI version advanced: bindings {rm}.{rn}.{rp} -> header {cm}.{cn}.{cp}"));
    }

    let digest = format!("{:x}", Sha256::digest(header.replace("\r\n", "\n").as_bytes()));
    let describe =
        git(&audio_cpp(), &["describe", "--tags", "--match", "v*", "--always", "--abbrev=8"]).unwrap_or_default();
    let recorded = fs::read_to_string(&lock_path).unwrap_or_default();
    let lock_matches = recorded.contains(&format!("sha256 = \"{digest}\""));
    if !lock_matches {
        additive_notes.push("include/audiocpp.h hash differs from audiocpp-sys/abi.lock".into());
    }

    let tier = if !breaking_issues.is_empty() {
        AbiTier::Breaking
    } else if !unbound_functions.is_empty() || !additive_notes.is_empty() || !lock_matches {
        AbiTier::Additive
    } else {
        AbiTier::Clean
    };

    Ok(AbiReport {
        tier,
        header_abi: (cm, cn, cp),
        bindings_abi: (rm, rn, rp),
        header_fn_count: c_fns.len(),
        bindings_fn_count: rs_fns.len(),
        digest,
        describe,
        breaking_issues,
        unbound_functions,
        additive_notes,
    })
}

fn print_abi_report(report: &AbiReport) {
    for issue in &report.breaking_issues {
        eprintln!("BREAKING: {issue}");
    }
    for (name, arity) in &report.unbound_functions {
        eprintln!("unbound in bindings: {name} ({arity} parameters)");
    }
    for note in &report.additive_notes {
        eprintln!("additive: {note}");
    }
    match report.tier {
        AbiTier::Clean => {
            println!(
                "bindings match audiocpp.h: ABI {}, {} functions ({})",
                report.header_abi_string(),
                report.header_fn_count,
                report.describe
            );
        }
        AbiTier::Additive => {
            println!(
                "ABI additive drift (compatible): bindings {} ({} fns), header {} ({} fns, {})",
                report.bindings_abi_string(),
                report.bindings_fn_count,
                report.header_abi_string(),
                report.header_fn_count,
                report.describe
            );
        }
        AbiTier::Breaking => {
            eprintln!(
                "ABI BREAKING mismatch: bindings {} vs header {} ({})",
                report.bindings_abi_string(),
                report.header_abi_string(),
                report.describe
            );
        }
    }
}

fn check_abi(update: bool, compat: bool) -> Result<bool, String> {
    let lock_path = root().join("audiocpp-sys").join("abi.lock");
    let report = inspect_abi()?;
    if update {
        if !report.exact_bindings_match() {
            print_abi_report(&report);
            eprintln!("not updating abi.lock: align audiocpp-sys/src/lib.rs with include/audiocpp.h first");
            return Ok(false);
        }
        fs::write(&lock_path, report.lock_contents()).map_err(|e| format!("{}: {e}", lock_path.display()))?;
        println!(
            "wrote {} (ABI {}, {} functions)",
            lock_path.display(),
            report.header_abi_string(),
            report.header_fn_count
        );
        return Ok(true);
    }

    print_abi_report(&report);
    match report.tier {
        AbiTier::Clean => Ok(true),
        AbiTier::Additive => {
            if compat {
                eprintln!(
                    "note: --compat accepted backwards-compatible additive header changes; \
                     review audiocpp-sys/src/lib.rs and run `cargo xtask check-abi --update` when ready"
                );
                Ok(true)
            } else {
                eprintln!(
                    "audiocpp.h changed since the bindings were last reviewed (abi.lock): \
                     review audiocpp-sys/src/lib.rs, then run `cargo xtask check-abi --update`"
                );
                Ok(false)
            }
        }
        AbiTier::Breaking => Ok(false),
    }
}

// ---------------------------------------------------------------------------
// status & bump
// ---------------------------------------------------------------------------
fn git(dir: &Path, args: &[&str]) -> Option<String> {
    let out = Command::new("git").arg("-C").arg(dir).args(args).output().ok()?;
    out.status.success().then(|| String::from_utf8_lossy(&out.stdout).trim().to_string())
}

fn write_bump_report(path: &str, from: &str, to: &str, report: &AbiReport) -> Result<(), String> {
    let mut md = String::new();
    let _ = writeln!(md, "### Upstream `audio.cpp` C ABI Report (`{}`)", report.tier.as_str());
    let _ = writeln!(md);
    let _ = writeln!(md, "- **Upstream range:** `{}..{}` ({})", &from[..8], &to[..8], report.describe);
    let _ =
        writeln!(md, "- **Bindings ABI:** `{}` ({} functions)", report.bindings_abi_string(), report.bindings_fn_count);
    let _ = writeln!(md, "- **Header ABI:** `{}` ({} functions)", report.header_abi_string(), report.header_fn_count);
    let _ = writeln!(md);

    if !report.breaking_issues.is_empty() {
        let _ = writeln!(md, "#### Breaking changes");
        for item in &report.breaking_issues {
            let _ = writeln!(md, "- {item}");
        }
        let _ = writeln!(md);
    }
    if !report.unbound_functions.is_empty() {
        let _ = writeln!(md, "#### New unbound C functions");
        for (name, arity) in &report.unbound_functions {
            let _ = writeln!(md, "- `{name}` ({arity} parameters)");
        }
        let _ = writeln!(md);
    }
    if !report.additive_notes.is_empty() {
        let _ = writeln!(md, "#### Notes");
        for note in &report.additive_notes {
            let _ = writeln!(md, "- {note}");
        }
        let _ = writeln!(md);
    }

    if let Some(diff) = git(&audio_cpp(), &["diff", from, to, "--", "include/audiocpp.h"]) {
        if !diff.is_empty() {
            const MAX_DIFF: usize = 12_000;
            let trimmed = if diff.len() > MAX_DIFF {
                let mut end = MAX_DIFF;
                while end > 0 && !diff.is_char_boundary(end) {
                    end -= 1;
                }
                format!("{}\n... (diff truncated at {MAX_DIFF} bytes)", &diff[..end])
            } else {
                diff
            };
            let _ = writeln!(md, "<details><summary><code>include/audiocpp.h</code> diff</summary>\n");
            let _ = writeln!(md, "```diff\n{trimmed}\n```\n</details>\n");
        }
    }

    let _ = writeln!(md, "#### Next steps");
    let _ = writeln!(md, "```bash");
    let _ = writeln!(md, "git -C audiocpp-sys/audio.cpp diff {}..{} -- include/audiocpp.h", &from[..8], &to[..8]);
    let _ = writeln!(md, "# Update audiocpp-sys/src/lib.rs and audiocpp/src/, then:");
    let _ = writeln!(md, "cargo xtask check-abi --update");
    let _ = writeln!(md, "cargo xtask features");
    let _ = writeln!(md, "```");

    fs::write(path, md).map_err(|e| format!("{path}: {e}"))
}

/// Move the pin to audio.cpp's latest main commit: fetch, check out origin/main, inspect the
/// C ABI, and regenerate model features.
///
/// With `allow_additive = true`, backwards-compatible minor additions keep the pin advancing
/// while setting `abi_status=additive` (so CI can open/update an `abi-drift` issue without
/// stalling daily bugfix updates). Breaking changes always exit 1.
fn bump(allow_additive: bool, report_file: Option<&str>) -> Result<bool, String> {
    let dir = audio_cpp();
    git(&dir, &["fetch", "origin", "--tags", "--prune", "--force"]).ok_or("git fetch failed")?;
    let from = git(&dir, &["rev-parse", "HEAD"]).ok_or("audio.cpp is not checked out")?;
    let to = git(&dir, &["rev-parse", "refs/remotes/origin/main"]).ok_or("audio.cpp has no origin/main")?;
    let shallow = git(&dir, &["rev-parse", "--is-shallow-repository"]).as_deref() == Some("true");
    let commits = if shallow {
        "?".to_string()
    } else {
        git(&dir, &["rev-list", "--count", &format!("{from}..{to}")]).unwrap_or_else(|| "?".into())
    };
    let commits_text = match commits.as_str() {
        "?" => format!("from {}", &from[..8]),
        "1" => format!("from {}, 1 commit", &from[..8]),
        n => format!("from {}, {n} commits", &from[..8]),
    };
    let moved = from != to;
    for (key, value) in [
        ("moved", if moved { "true" } else { "false" }),
        ("from", &from[..8]),
        ("to", &to[..8]),
        ("commits", commits.as_str()),
        ("commits_text", commits_text.as_str()),
    ] {
        github_output(key, value);
    }

    if moved {
        git(&dir, &["checkout", "--quiet", "--detach", &to]).ok_or("git checkout failed")?;
        println!("audio.cpp {} -> {} ({commits_text})", &from[..8], &to[..8]);
    } else {
        println!("audio.cpp is already at main ({})", &to[..8]);
    }

    let report = inspect_abi()?;
    github_output("abi_status", report.tier.as_str());
    github_output("header_abi", &report.header_abi_string());
    github_output("bindings_abi", &report.bindings_abi_string());
    github_output("unbound_count", &report.unbound_functions.len().to_string());

    if let Some(path) = report_file {
        if report.tier != AbiTier::Clean {
            write_bump_report(path, &from, &to, &report)?;
        }
    }

    print_abi_report(&report);

    match report.tier {
        AbiTier::Breaking => {
            eprintln!(
                "breaking C ABI change detected: review audiocpp-sys/src/lib.rs against include/audiocpp.h, \
                 then `cargo xtask check-abi --update` (docs/updating-audio-cpp.md)"
            );
            return Ok(false);
        }
        AbiTier::Additive if !allow_additive => {
            eprintln!(
                "the C header changed: review audiocpp-sys/src/lib.rs against it, then \
                 `cargo xtask check-abi --update` (or pass --allow-additive to follow anyway)"
            );
            return Ok(false);
        }
        AbiTier::Clean | AbiTier::Additive => {}
    }

    if !moved {
        return Ok(true);
    }
    features(false)
}

fn github_output(key: &str, value: &str) {
    use std::io::Write;
    if let Some(path) = std::env::var_os("GITHUB_OUTPUT") {
        if let Ok(mut file) = fs::OpenOptions::new().append(true).open(path) {
            let _ = writeln!(file, "{key}={value}");
        }
    }
}

fn is_release_tag(tag: &str) -> bool {
    let Some(v) = tag.strip_prefix('v') else { return false };
    let parts: Vec<&str> = v.split('.').collect();
    parts.len() == 3 && parts.iter().all(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_digit()))
}

fn status(fetch: bool) -> Result<bool, String> {
    let dir = audio_cpp();
    if fetch {
        println!("fetching audio.cpp ...");
        git(&dir, &["fetch", "origin", "--tags", "--prune", "--force"]).ok_or("git fetch failed")?;
    }
    let pin = git(&root(), &["ls-files", "-s", "--", "audiocpp-sys/audio.cpp"])
        .and_then(|l| l.split_whitespace().nth(1).map(str::to_string))
        .ok_or("audiocpp-sys/audio.cpp is not a submodule here")?;
    let head = git(&dir, &["rev-parse", "HEAD"]).ok_or("audio.cpp is not checked out")?;
    let describe = |rev: &str| {
        git(&dir, &["describe", "--tags", "--match", "v*", "--always", "--abbrev=8", rev]).unwrap_or_default()
    };
    let count = |a: &str, b: &str| {
        git(&dir, &["rev-list", "--left-right", "--count", &format!("{a}...{b}")])
            .map(|s| s.split_whitespace().map(str::to_string).collect::<Vec<_>>())
            .filter(|v| v.len() == 2)
            .map(|v| format!("+{} new / {} only in the pin", v[1], v[0]))
            .unwrap_or_default()
    };
    println!("audio.cpp pin   {}  {}", &pin[..8], describe(&pin));
    println!("checkout        {}  {}", &head[..8], if head == pin { "= pin" } else { "DIFFERS from the pin" });
    let tags = git(&dir, &["tag", "-l", "v*", "--sort=-v:refname"]).unwrap_or_default();
    if let Some(latest) = tags.lines().find(|t| is_release_tag(t)) {
        let sha = git(&dir, &["rev-parse", &format!("{latest}^{{commit}}")]).unwrap_or_default();
        println!(
            "release lane    {}  {latest}  {}",
            &sha[..8.min(sha.len())],
            if sha == pin { "same as the pin".into() } else { count(&pin, &sha) }
        );
    }
    if let Some(main) = git(&dir, &["rev-parse", "refs/remotes/origin/main"]) {
        println!("main lane       {}  origin/main  {}", &main[..8], count(&pin, &main));
    } else {
        println!("main lane       unknown (run: cargo xtask status --fetch)");
    }
    Ok(true)
}
