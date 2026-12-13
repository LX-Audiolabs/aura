//! cargo-aura — build tool for AURA audio plugins.
//!
//! Install (from AURA repo):
//!   cargo install --path tools/cargo-aura --force
//!
//! Usage:
//!   cargo aura new my-plugin [--web|--webclap]
//!   cargo aura add other-plugin
//!   cargo aura build [--clap|--vst3|--lv2|--web] [--backend wgpu|gl]
//!   cargo aura install [--clap|--vst3|--lv2|--web] [--backend wgpu|gl]
//!   cargo aura preview [-plug <name> | path] [--no-watch]
//!   cargo aura watch [--clap|--vst3|--lv2] [--release] [-plug …] [--no-install]
//!   cargo aura run [-plug <name> | path.clap] [aura-host-args…]
//!   cargo aura doctor
//!   cargo aura validate <path.clap> [validator-options…]

use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::time::{Duration, UNIX_EPOCH};

mod scaffold;

use scaffold::{Kind, ScaffoldSpec};

fn main() -> ExitCode {
    // Cargo invokes us as `cargo-aura aura <args…>` or `cargo-aura <args…>`.
    let mut args: Vec<String> = env::args().skip(1).collect();
    if args.first().map(String::as_str) == Some("aura") {
        args.remove(0);
    }

    let cmd = args.first().map_or("help", String::as_str);
    match cmd {
        "new" => cmd_new(&args[1..]),
        "init" => cmd_init(&args[1..]),
        "add" => cmd_add(&args[1..]),
        "add-ui" => cmd_add_ui(&args[1..]),
        "build" => cmd_build(&args[1..]),
        "install" => cmd_install(&args[1..]),
        "preview" => cmd_preview(&args[1..]),
        "watch" => cmd_watch(&args[1..]),
        "run" => cmd_run(&args[1..]),
        "preset" => cmd_preset(&args[1..]),
        "doctor" => cmd_doctor(),
        "validate" => cmd_validate(&args[1..]),
        "help" | "--help" | "-h" => {
            print_help();
            ExitCode::SUCCESS
        }
        other => {
            eprintln!("unknown command: {other}");
            print_help();
            ExitCode::FAILURE
        }
    }
}

fn print_help() {
    eprintln!(
        "\
cargo-aura — build tool for AURA audio plugins

Usage:
  cargo aura <command> [options]

Commands:
  new <name> [--vst3] [--lv2] [--web|--webclap] [--kind <k>]
                          Scaffold a plugin project in ./<name>
                          (Slint + derive + aura.toml)
                          CLAP is always on; flags add VST3 / LV2 feature + export
                          --web|--webclap: wasm-ready (smoke Cargo; optional Slint;
                                 web_device_panel + web/index.html, width 70;
                                 analyzer 120). Open UI is opt-in: web_editor() +
                                 web/editor.html (not scaffolded)
                          kinds: effect (default) | effect-mono | analyzer | instrument | note-effect
  init [path] [--vst3] [--lv2] [--web|--webclap] [--kind <k>]
                          Same scaffold, into an existing empty directory
                          (default: current dir; name comes from the dir name)
  add <name> [--vst3] [--lv2] [--web|--webclap] [--kind <k>]
                          Add another plugin under plugins/<name>/, append
                          [[plugin]] to aura.toml, and add the crate to
                          [workspace] members in Cargo.toml (re-open)
  add-ui <name>           Scaffold a shared Slint UI crate under crates/<name>/
                          (minimal theme + barrel; add to workspace members)
  build [--clap|--vst3|--lv2|--web] [--backend wgpu|gl] [--release] [-plug <crate> [<crate>...]]
                          cargo build with format feature(s)
                          (-plug builds each selected workspace member in turn)
                          --release uses profile release-plugin (thin LTO, stripped)
                          --backend gl ships a second binary (Name-gl.clap/.vst3/.lv2, different host IDs)
                          --web|--webclap: wasm32 CLAP (HTML panel and/or Open UI if opted in)
                                 --release → profile release-webclap (panic=abort)
  install [--clap|--vst3|--lv2|--web|--webclap] [--backend wgpu|gl] [--release] [--hot] [-plug <crate> [<crate>...]]
                          build + copy artifact into host search path
                          (-plug installs each selected plugin in turn)
                          --release → target/release-plugin/
                          --hot: CLAP proxy + sibling .impl (see watch)
                          --web: Name.wclap/ + Name.wclap.tar.gz (module.wasm, index.html, LICENSE)
                                 packs kit when web/index.html present; fails if
                                 web_device_panel in lib.rs without that page; else stub.
                                 Also packs editor.html + optional ui.js/ui.wasm/ui_bg.wasm;
                                 fails if web_editor in lib.rs without web/editor.html
  preview [-plug <name> | path] [--component N] [--no-watch]
                          hot-reload the plugin .slint UI
                          -plug <name>: auto-resolves ui/main.slint for the named plugin
  watch [--clap|--vst3|--lv2] [--backend wgpu|gl] [--release] [-plug <crate>…] [--no-install] [--hot]
                          rebuild (+ install) when src/ui/Cargo.toml change
                          default format: --clap. --hot writes a proxy .clap
                          the host keeps mapped and a sibling .impl the watch
                          can replace (re-add instance to pick up new DSP)
  run [-plug <name> | path.clap] [aura-host-args…]
                          launch aura-host dev host (load .clap, audio, MIDI, GUI)
                          -plug resolves installed CLAP artifact (same path as install)
                          all args pass through to aura-host — see `cargo aura run --help`
  preset list  [-plug <name> | path.clap]
                          list factory presets (discovery; no DSP instance)
  preset pull  [-plug <name> | path.clap] --key <K> --out <file>
                          load factory preset by key, write v1 state blob
  doctor                  Check toolchain / AURA path / clap-validator
  validate <path.clap>... [validator-options…]
                          run clap-validator validate (from PATH), without building
                          args / output / exit status pass through; --help for options
  help                    This message

Install path (first match wins):
  1) env CLAPINS/CLAP_PATH or VST3INS/VST3_PATH
  2) aura.toml [install] clap= / vst3= / lv2=  (full path)
  3) aura.toml [install] dir=  + subdir CLAP|VST3|LV2
  4) OS host defaults (Program Files Common / ~/Library / ~/.clap)

  Paths expand %VAR% (Windows), $VAR / ${{VAR}}, and ~.
  Example: dir = \"%LOCALAPPDATA%\\Programs\\Common\"

Environment:
  AURA_PATH               Path to the AURA framework root (crates/, tools/)
  CLAPINS / CLAP_PATH     Override CLAP install directory
  VST3INS / VST3_PATH     Override VST3 install directory

Ship matrix:
  CLAP  — Linux, Windows, macOS
  VST3  — Linux, Windows, macOS (native; not Wine)
  LV2   — Linux WIP (reduced subset; rust-lv2 has no macOS)
  WebCLAP — wasm32 (experimental; HTML panel + optional Slint-Wasm Open UI)
"
    );
}

// ---------------------------------------------------------------------------
// doctor
// ---------------------------------------------------------------------------

fn cmd_doctor() -> ExitCode {
    let mut ok = true;
    println!("cargo-aura doctor\n");

    ok &= check_cmd("rustc", &["--version"]);
    ok &= check_cmd("cargo", &["--version"]);

    match aura_root() {
        Ok(root) => {
            println!("  ok  AURA_PATH  {}", root.display());
            for need in [
                "crates/aura",
                "crates/aura-core",
                "crates/aura-baseview",
                "crates/aura-editor",
                "crates/aura-build",
                "crates/aura-hot",
            ] {
                let p = root.join(need);
                if p.is_dir() || p.join("Cargo.toml").is_file() {
                    println!("  ok  {need}");
                } else {
                    println!("  !!  missing {need}");
                    ok = false;
                }
            }
        }
        Err(e) => {
            println!("  !!  AURA_PATH  {e}");
            ok = false;
        }
    }

    if let Some(path) = which("clap-validator") {
        ok &= check_cmd(&path.to_string_lossy(), &["--version"]);
    } else {
        println!("  --  clap-validator not on PATH (optional, recommended)");
    }

    println!("\nShip matrix (host install targets):");
    println!("  CLAP  Linux · Windows · macOS");
    println!("  VST3  Linux · Windows · macOS (native)");
    println!("  LV2   Linux (WIP)");

    if ok {
        println!("\ndoctor: lookin' good.");
        ExitCode::SUCCESS
    } else {
        println!("\ndoctor: fix the !! items.");
        ExitCode::FAILURE
    }
}

fn check_cmd(bin: &str, args: &[&str]) -> bool {
    match Command::new(bin).args(args).output() {
        Ok(o) if o.status.success() => {
            let line = String::from_utf8_lossy(&o.stdout);
            let first = line.lines().next().unwrap_or("").trim();
            println!("  ok  {bin:12} {first}");
            true
        }
        _ => {
            eprintln!("  !!  {bin} not found");
            false
        }
    }
}

/// Local validation only: inherit stdio and preserve the child's numeric exit code.
fn cmd_validate(args: &[String]) -> ExitCode {
    match Command::new("clap-validator")
        .arg("validate")
        .args(args)
        .status()
    {
        Ok(status) => std::process::exit(status.code().unwrap_or(1)),
        Err(error) => {
            eprintln!(
                "failed to run clap-validator: {error}\n\
                 Install from https://github.com/lxndrbe/clap-validator and add it to PATH."
            );
            ExitCode::FAILURE
        }
    }
}

// ---------------------------------------------------------------------------
// new / init (shared engine: scaffold.rs)
// ---------------------------------------------------------------------------

/// Parse `--vst3` / `--lv2` / `--clap` / `--web` / `--kind <k>` (or `--kind=<k>`).
/// Returns extra formats (beyond the always-on CLAP), the kind, web mode, and
/// the positional args.
fn parse_scaffold_args(args: &[String]) -> Result<(Vec<String>, Kind, bool, Vec<String>), String> {
    let mut formats: Vec<String> = Vec::new();
    let mut kind = Kind::Effect;
    let mut web = false;
    let mut positional: Vec<String> = Vec::new();
    let mut i = 0;
    while i < args.len() {
        let a = &args[i];
        match a.as_str() {
            "--vst3" | "--lv2" => {
                let f = &a[2..];
                if !formats.iter().any(|x| x == f) {
                    formats.push(f.to_string());
                }
            }
            "--clap" => {} // default anyway
            "--web" | "--webclap" => web = true,
            "--kind" => {
                i += 1;
                let Some(v) = args.get(i) else {
                    return Err(format!(
                        "--kind needs a value (supported: {})",
                        Kind::SUPPORTED
                    ));
                };
                kind = Kind::parse(v)?;
            }
            _ if a.starts_with("--kind=") => kind = Kind::parse(&a["--kind=".len()..])?,
            _ if a.starts_with('-') => {
                return Err(format!(
                    "unknown flag '{a}' (want --vst3 / --lv2 / --web / --webclap / --kind)"
                ));
            }
            _ => positional.push(a.clone()),
        }
        i += 1;
    }
    Ok((formats, kind, web, positional))
}

fn make_spec(
    name: &str,
    formats: Vec<String>,
    kind: Kind,
    web: bool,
) -> Result<ScaffoldSpec, String> {
    if !scaffold::is_valid_crate_name(name) {
        return Err(format!(
            "'{name}' is not a valid Cargo package name (use snake_case / kebab-case letters)"
        ));
    }
    // Prefer path deps with forward slashes for Cargo.toml portability.
    // Windows canonicalize() may yield `\\?\C:\...` — Cargo path deps reject that.
    let aura_root = strip_verbatim_prefix(&aura_root()?)
        .to_string_lossy()
        .replace('\\', "/");
    Ok(ScaffoldSpec {
        name: name.to_string(),
        formats,
        aura_root,
        kind,
        web,
    })
}

fn print_scaffold_success(
    verb: &str,
    dest: &Path,
    cd: Option<&str>,
    formats: &[String],
    web: bool,
) {
    let mut all: Vec<&str> = vec!["clap"];
    all.extend(formats.iter().map(String::as_str));
    let flags = all
        .iter()
        .map(|f| format!("--{f}"))
        .collect::<Vec<_>>()
        .join(" ");

    println!("{verb} {}", dest.display());
    println!("  aura.toml  ui/main.slint  src/lib.rs  .agents/skills/aura-author/SKILL.md");
    println!();
    println!("next:");
    if let Some(dir) = cd {
        println!("  cd {dir}");
    }
    println!("  cargo aura build {flags}");
    println!("  cargo aura install {flags} --release   # into host plugin paths");
    if web {
        println!("  cargo aura build --web");
        println!("  cargo aura install --web --release   # wasm32 WebCLAP (.wclap)");
    }
}

fn cmd_new(args: &[String]) -> ExitCode {
    let (formats, kind, web, positional) = match parse_scaffold_args(args) {
        Ok(v) => v,
        Err(e) => {
            eprintln!("error: {e}");
            return ExitCode::FAILURE;
        }
    };
    if positional.len() > 1 {
        eprintln!(
            "usage: cargo aura new <name> [--vst3] [--lv2] [--web|--webclap] [--kind effect]"
        );
        return ExitCode::FAILURE;
    }
    let Some(name) = positional.first() else {
        eprintln!(
            "usage: cargo aura new <name> [--vst3] [--lv2] [--web|--webclap] [--kind effect]"
        );
        return ExitCode::FAILURE;
    };

    let dest = PathBuf::from(name);
    if dest.exists() {
        eprintln!("error: {} already exists", dest.display());
        return ExitCode::FAILURE;
    }

    let spec = match make_spec(name, formats, kind, web) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("error: {e}");
            return ExitCode::FAILURE;
        }
    };

    if let Err(e) = scaffold::write_files(&dest, &scaffold::files(&spec)) {
        eprintln!("error: scaffold failed: {e}");
        let _ = fs::remove_dir_all(&dest);
        return ExitCode::FAILURE;
    }

    print_scaffold_success("created", &dest, Some(name), &spec.formats, spec.web);
    ExitCode::SUCCESS
}

/// `cargo aura init [path]` — same scaffold as `new`, but into an existing
/// empty directory (default: cwd). Package name comes from the dir name.
fn cmd_init(args: &[String]) -> ExitCode {
    let (formats, kind, web, positional) = match parse_scaffold_args(args) {
        Ok(v) => v,
        Err(e) => {
            eprintln!("error: {e}");
            return ExitCode::FAILURE;
        }
    };
    if positional.len() > 1 {
        eprintln!(
            "usage: cargo aura init [path] [--vst3] [--lv2] [--web|--webclap] [--kind effect]"
        );
        return ExitCode::FAILURE;
    }

    let (dest, cd): (PathBuf, Option<String>) = match positional.first() {
        Some(p) => (PathBuf::from(p), Some(p.clone())),
        None => (PathBuf::from("."), None),
    };

    // Package name from the target dir (canonicalize resolves "." → dir name).
    let name_dir = if dest.exists() {
        match dest.canonicalize() {
            Ok(c) => c,
            Err(e) => {
                eprintln!("error: cannot canonicalize {}: {e}", dest.display());
                return ExitCode::FAILURE;
            }
        }
    } else {
        dest.clone()
    };
    let Some(name) = name_dir
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
    else {
        eprintln!(
            "error: cannot derive a package name from {}",
            dest.display()
        );
        return ExitCode::FAILURE;
    };

    let spec = match make_spec(&name, formats, kind, web) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("error: {e}");
            return ExitCode::FAILURE;
        }
    };

    // init never overwrites: every target path must be absent.
    let files = scaffold::files(&spec);
    for (rel, _) in &files {
        let p = dest.join(rel);
        if p.exists() {
            eprintln!(
                "error: {} already exists — init needs a directory without scaffold files",
                p.display()
            );
            return ExitCode::FAILURE;
        }
    }

    if let Err(e) = scaffold::write_files(&dest, &files) {
        eprintln!("error: scaffold failed: {e}");
        return ExitCode::FAILURE;
    }

    print_scaffold_success("initialized", &dest, cd.as_deref(), &spec.formats, spec.web);
    ExitCode::SUCCESS
}

/// Read `./Cargo.toml` and return `(path, original, original with member inserted)`.
fn cargo_toml_with_member(member: &str) -> Result<(PathBuf, String, String), String> {
    let path = PathBuf::from("Cargo.toml");
    if !path.is_file() {
        return Err(
            "no Cargo.toml in current directory — run `add` / `add-ui` from the workspace root"
                .into(),
        );
    }
    let original =
        fs::read_to_string(&path).map_err(|e| format!("read {}: {e}", path.display()))?;
    let merged = scaffold::insert_workspace_member(&original, member)
        .map_err(|e| format!("update Cargo.toml members: {e}"))?;
    Ok((path, original, merged))
}

/// `cargo aura add <name>` — re-open: scaffold under `plugins/<name>/`,
/// append `[[plugin]]` to the workspace `aura.toml`, and add the crate to
/// `[workspace] members` in `Cargo.toml`.
fn cmd_add(args: &[String]) -> ExitCode {
    let (formats, kind, web, positional) = match parse_scaffold_args(args) {
        Ok(v) => v,
        Err(e) => {
            eprintln!("error: {e}");
            return ExitCode::FAILURE;
        }
    };
    if positional.len() != 1 {
        eprintln!(
            "usage: cargo aura add <name> [--vst3] [--lv2] [--web|--webclap] [--kind {}]",
            Kind::SUPPORTED
        );
        return ExitCode::FAILURE;
    }
    let name = &positional[0];

    let aura_path = PathBuf::from("aura.toml");
    if !aura_path.is_file() {
        eprintln!(
            "error: no aura.toml in current directory — run `cargo aura new` / `init` first, \
             then `add` from that project root"
        );
        return ExitCode::FAILURE;
    }

    let aura_text = match fs::read_to_string(&aura_path) {
        Ok(t) => t,
        Err(e) => {
            eprintln!("error: read {}: {e}", aura_path.display());
            return ExitCode::FAILURE;
        }
    };

    if scaffold::aura_toml_has_bundle(&aura_text, name) {
        eprintln!("error: aura.toml already lists bundle_id = \"{name}\"");
        return ExitCode::FAILURE;
    }

    let dest = PathBuf::from("plugins").join(name);
    if dest.exists() {
        eprintln!("error: {} already exists", dest.display());
        return ExitCode::FAILURE;
    }

    let spec = match make_spec(name, formats, kind, web) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("error: {e}");
            return ExitCode::FAILURE;
        }
    };

    let crate_path = format!("plugins/{name}");
    let (cargo_path, _cargo_text, cargo_merged) = match cargo_toml_with_member(&crate_path) {
        Ok(v) => v,
        Err(e) => {
            eprintln!("error: {e}");
            return ExitCode::FAILURE;
        }
    };

    let files = scaffold::plugin_crate_files(&spec);
    if let Err(e) = scaffold::write_files(&dest, &files) {
        eprintln!("error: scaffold failed: {e}");
        let _ = fs::remove_dir_all(&dest);
        return ExitCode::FAILURE;
    }

    // `crate` is the cargo package name (`-p`), not the members path.
    let block = scaffold::plugin_table_block(&spec.display(), name, kind.category(), name);
    let merged = scaffold::append_plugin_table(&aura_text, &block);
    if let Err(e) = fs::write(&aura_path, merged) {
        eprintln!("error: update {}: {e}", aura_path.display());
        let _ = fs::remove_dir_all(&dest);
        return ExitCode::FAILURE;
    }

    if let Err(e) = fs::write(&cargo_path, cargo_merged) {
        eprintln!("error: update {}: {e}", cargo_path.display());
        let _ = fs::write(&aura_path, &aura_text);
        let _ = fs::remove_dir_all(&dest);
        return ExitCode::FAILURE;
    }

    let mut all: Vec<&str> = vec!["clap"];
    all.extend(spec.formats.iter().map(String::as_str));
    let flags = all
        .iter()
        .map(|f| format!("--{f}"))
        .collect::<Vec<_>>()
        .join(" ");

    println!("added {}", dest.display());
    println!("  updated aura.toml  (+ [[plugin]] {name})");
    println!("  updated Cargo.toml (+ members \"{crate_path}\")");
    println!();
    println!("next:");
    println!("  cargo aura build {flags} -plug {name}");
    println!("  cargo aura install {flags} --release -plug {name}");
    if spec.web {
        println!("  cargo aura build --web -plug {name}");
        println!("  cargo aura install --web --release -plug {name}");
    }
    ExitCode::SUCCESS
}

/// `cargo aura add-ui <name>` — scaffold a shared Slint UI crate under
/// `crates/<name>/` with a minimal theme + barrel. Intended for multi-plugin
/// workspaces that want a common design system (like `lx-ui-slint`).
fn cmd_add_ui(args: &[String]) -> ExitCode {
    if args.len() != 1 {
        eprintln!("usage: cargo aura add-ui <name>");
        return ExitCode::FAILURE;
    }
    let name = &args[0];

    if !scaffold::is_valid_crate_name(name) {
        eprintln!(
            "'{name}' is not a valid Cargo package name (use snake_case / kebab-case letters)"
        );
        return ExitCode::FAILURE;
    }

    let aura_path = PathBuf::from("aura.toml");
    if !aura_path.is_file() {
        eprintln!(
            "error: no aura.toml in current directory — run `cargo aura new` / `init` first, \
             then `add-ui` from that project root"
        );
        return ExitCode::FAILURE;
    }

    let dest = PathBuf::from("crates").join(name);
    if dest.exists() {
        eprintln!("error: {} already exists", dest.display());
        return ExitCode::FAILURE;
    }

    let member = format!("crates/{name}");
    let (cargo_path, _cargo_text, cargo_merged) = match cargo_toml_with_member(&member) {
        Ok(v) => v,
        Err(e) => {
            eprintln!("error: {e}");
            return ExitCode::FAILURE;
        }
    };

    let aura_root = match aura_root() {
        Ok(r) => strip_verbatim_prefix(&r)
            .to_string_lossy()
            .replace('\\', "/"),
        Err(e) => {
            eprintln!("error: {e}");
            return ExitCode::FAILURE;
        }
    };

    let files = scaffold::ui_crate_files(name, &aura_root);
    if let Err(e) = scaffold::write_files(&dest, &files) {
        eprintln!("error: scaffold failed: {e}");
        let _ = fs::remove_dir_all(&dest);
        return ExitCode::FAILURE;
    }

    if let Err(e) = fs::write(&cargo_path, cargo_merged) {
        eprintln!("error: update {}: {e}", cargo_path.display());
        let _ = fs::remove_dir_all(&dest);
        return ExitCode::FAILURE;
    }

    println!("created {}", dest.display());
    println!("  Cargo.toml  build.rs  src/lib.rs  ui/{name}.slint  ui/{name}-theme.slint");
    println!("  updated Cargo.toml (+ members \"{member}\")");
    println!();
    println!("next:");
    println!(
        "  1. import from plugins: import {{ ... }} from \"../../../crates/{name}/ui/{name}.slint\";"
    );
    println!("  2. add your shared components to ui/{name}.slint");
    ExitCode::SUCCESS
}

/// Resolve `-plug <name>` → installed `.clap`, or treat first arg as path.
/// Returns `(clap_path, remaining_args)`.
fn resolve_clap_target(args: &[String]) -> Result<(String, &[String]), String> {
    if args.first().map(String::as_str) == Some("-plug") {
        let name = args
            .get(1)
            .ok_or_else(|| "error: -plug needs a plugin name".to_string())?;
        let dir = resolve_install_dir(InstallFormat::Clap)?;
        let path = dir.join(format!("{name}.clap"));
        if !path.exists() {
            return Err(format!(
                "error: {} not found — run `cargo aura install --clap -plug {name}` first",
                path.display()
            ));
        }
        Ok((path.to_string_lossy().into_owned(), &args[2..]))
    } else {
        let path = args
            .first()
            .ok_or_else(|| {
                "error: need -plug <name> or path.clap — see `cargo aura preset --help`".to_string()
            })?
            .clone();
        Ok((path, &args[1..]))
    }
}

/// `cargo aura run [-plug <name> | path.clap] [aura-host-args…]`
///
/// `-plug <name>` resolves to the installed CLAP artifact (same path as `install`).
/// All remaining args pass through to aura-host. Examples:
///   cargo aura run -plug smoke-gain --gui
///   cargo aura run -plug smoke-synth --play --midi-in "USB MIDI"
///   cargo aura run path/to/plugin.clap --gui
///   cargo aura run --help
fn cmd_run(args: &[String]) -> ExitCode {
    let root = match aura_root() {
        Ok(r) => r,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::FAILURE;
        }
    };

    let (resolved, rest): (Option<String>, &[String]) =
        if args.first().map(String::as_str) == Some("-plug") {
            match resolve_clap_target(args) {
                Ok((p, rest)) => (Some(p), rest),
                Err(e) => {
                    eprintln!("{e}");
                    return ExitCode::FAILURE;
                }
            }
        } else {
            (None, args)
        };

    let mut cmd = Command::new("cargo");
    cmd.arg("run")
        .arg("-p")
        .arg("aura-host")
        .arg("--manifest-path")
        .arg(root.join("Cargo.toml"))
        .arg("--");
    if let Some(p) = &resolved {
        cmd.arg(p);
    }
    cmd.args(rest);
    match cmd.status() {
        Ok(s) if s.success() => ExitCode::SUCCESS,
        Ok(s) => ExitCode::from(u8::try_from(s.code().unwrap_or(1)).unwrap_or(1)),
        Err(e) => {
            eprintln!("failed to run cargo: {e}");
            ExitCode::FAILURE
        }
    }
}

/// `cargo aura preset list|pull …` — thin shell over aura-host preset flags.
fn cmd_preset(args: &[String]) -> ExitCode {
    let Some(sub) = args.first().map(String::as_str) else {
        eprintln!(
            "usage:\n  cargo aura preset list  [-plug <name> | path.clap]\n  \
             cargo aura preset pull  [-plug <name> | path.clap] --key <K> --out <file>"
        );
        return ExitCode::FAILURE;
    };
    if matches!(sub, "help" | "--help" | "-h") {
        eprintln!(
            "usage:\n  cargo aura preset list  [-plug <name> | path.clap]\n  \
             cargo aura preset pull  [-plug <name> | path.clap] --key <K> --out <file>"
        );
        return ExitCode::SUCCESS;
    }

    let root = match aura_root() {
        Ok(r) => r,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::FAILURE;
        }
    };

    let (clap_path, rest) = match resolve_clap_target(&args[1..]) {
        Ok(v) => v,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::FAILURE;
        }
    };

    let mut host_args: Vec<String> = vec![clap_path];
    match sub {
        "list" => {
            host_args.push("--list-presets".into());
            host_args.extend(rest.iter().cloned());
        }
        "pull" => {
            let mut key: Option<String> = None;
            let mut out: Option<String> = None;
            let mut i = 0;
            while i < rest.len() {
                match rest[i].as_str() {
                    "--key" => {
                        i += 1;
                        key = rest.get(i).cloned();
                    }
                    "--out" => {
                        i += 1;
                        out = rest.get(i).cloned();
                    }
                    other => {
                        eprintln!("warn: unknown preset pull arg {other}");
                    }
                }
                i += 1;
            }
            let Some(key) = key else {
                eprintln!("error: preset pull needs --key <K>");
                return ExitCode::FAILURE;
            };
            let Some(out) = out else {
                eprintln!("error: preset pull needs --out <file>");
                return ExitCode::FAILURE;
            };
            host_args.push("--pull-preset".into());
            host_args.push(key);
            host_args.push("--out".into());
            host_args.push(out);
        }
        other => {
            eprintln!("unknown preset subcommand: {other}");
            return ExitCode::FAILURE;
        }
    }

    let mut cmd = Command::new("cargo");
    cmd.arg("run")
        .arg("-p")
        .arg("aura-host")
        .arg("--manifest-path")
        .arg(root.join("Cargo.toml"))
        .arg("--")
        .args(&host_args);
    match cmd.status() {
        Ok(s) if s.success() => ExitCode::SUCCESS,
        Ok(s) => ExitCode::from(u8::try_from(s.code().unwrap_or(1)).unwrap_or(1)),
        Err(e) => {
            eprintln!("failed to run cargo: {e}");
            ExitCode::FAILURE
        }
    }
}

/// `cargo aura preview [-plug <name> | path] [--component N] [--no-watch]`
///
/// `-plug <name>` resolves to `ui/main.slint` inside the named plugin crate.
/// Without `-plug`, delegates all args directly to `aura-preview`.
fn cmd_preview(args: &[String]) -> ExitCode {
    let root = match aura_root() {
        Ok(r) => r,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::FAILURE;
        }
    };

    let (slint_path, rest): (Option<String>, &[String]) =
        if args.first().map(String::as_str) == Some("-plug") {
            let Some(name) = args.get(1) else {
                eprintln!("error: -plug needs a plugin name");
                return ExitCode::FAILURE;
            };
            match find_plugin_slint(name) {
                Ok(p) => (Some(p.to_string_lossy().into_owned()), &args[2..]),
                Err(e) => {
                    eprintln!("error: {e}");
                    return ExitCode::FAILURE;
                }
            }
        } else {
            (None, args)
        };

    let mut cmd = Command::new("cargo");
    cmd.arg("run")
        .arg("-p")
        .arg("aura-preview")
        .arg("--manifest-path")
        .arg(root.join("Cargo.toml"))
        .arg("--");
    if let Some(p) = &slint_path {
        cmd.arg(p);
    }
    cmd.args(rest);

    match cmd.status() {
        Ok(s) if s.success() => ExitCode::SUCCESS,
        Ok(s) => ExitCode::from(u8::try_from(s.code().unwrap_or(1)).unwrap_or(1)),
        Err(e) => {
            eprintln!("failed to run cargo: {e}");
            ExitCode::FAILURE
        }
    }
}

/// Locate `ui/main.slint` for a plugin crate by name.
///
/// Search order:
/// 1. Current dir is the plugin (`./Cargo.toml` name matches).
/// 2. `plugins/<name>/ui/main.slint` — multi-plugin workspace convention.
/// 3. Workspace member scan: read `./Cargo.toml` members, match by package name.
fn find_plugin_slint(name: &str) -> Result<PathBuf, String> {
    // 1. Running from inside the plugin directory.
    if let Ok(t) = fs::read_to_string("Cargo.toml")
        && cargo_pkg_name(&t).as_deref() == Some(name)
    {
        let p = PathBuf::from("ui/main.slint");
        if p.exists() {
            return Ok(p);
        }
    }
    // 2. Explicit multi-plugin convention.
    let by_conv = PathBuf::from(format!("plugins/{name}/ui/main.slint"));
    if by_conv.exists() {
        return Ok(by_conv);
    }
    // 3. Scan workspace members in the current directory's Cargo.toml.
    if let Ok(ws) = fs::read_to_string("Cargo.toml") {
        for member in workspace_members(&ws) {
            let slint = PathBuf::from(&member).join("ui/main.slint");
            if !slint.exists() {
                continue;
            }
            let cargo = PathBuf::from(&member).join("Cargo.toml");
            if let Ok(t) = fs::read_to_string(&cargo)
                && cargo_pkg_name(&t).as_deref() == Some(name)
            {
                return Ok(slint);
            }
        }
    }
    Err(format!(
        "no ui/main.slint found for {name:?} — pass the path explicitly or run from inside the plugin directory"
    ))
}

/// Extract `[package] name = "..."` from a Cargo.toml string.
fn cargo_pkg_name(toml: &str) -> Option<String> {
    let mut in_package = false;
    for line in toml.lines() {
        let line = line.split('#').next().unwrap_or("").trim();
        if line.starts_with("[package]") {
            in_package = true;
            continue;
        }
        if line.starts_with('[') {
            in_package = false;
            continue;
        }
        if in_package
            && let Some(rest) = line.strip_prefix("name")
            && let Some(val) = rest.trim().strip_prefix('=')
        {
            return Some(val.trim().trim_matches('"').trim_matches('\'').to_string());
        }
    }
    None
}

/// Extract `[workspace] members = [...]` paths from a Cargo.toml string.
fn workspace_members(toml: &str) -> Vec<String> {
    let mut in_ws = false;
    let mut in_members = false;
    let mut acc = String::new();
    for line in toml.lines() {
        let line = line.split('#').next().unwrap_or("").trim();
        if line.starts_with("[workspace]") {
            in_ws = true;
            continue;
        }
        if in_ws && line.starts_with('[') {
            in_ws = false;
            in_members = false;
            continue;
        }
        if in_ws && !in_members && line.starts_with("members") {
            if let Some(rest) = line.split_once('[').map(|x| x.1) {
                in_members = true;
                acc.push_str(rest);
                if rest.contains(']') {
                    in_members = false;
                }
            }
            continue;
        }
        if in_members {
            acc.push_str(line);
            if line.contains(']') {
                in_members = false;
            }
        }
    }
    // Pull out double-quoted strings.
    let mut members = Vec::new();
    let mut in_str = false;
    let mut cur = String::new();
    for ch in acc.chars() {
        match ch {
            '"' if !in_str => {
                in_str = true;
                cur.clear();
            }
            '"' => {
                in_str = false;
                if !cur.is_empty() {
                    members.push(cur.clone());
                }
            }
            _ if in_str => cur.push(ch),
            _ => {}
        }
    }
    members
}

/// `cargo aura watch` — rebuild (+ install) when plugin sources change.
/// Slint-only preview stays `cargo aura preview`. This loop is for DSP/Rust.
fn cmd_watch(args: &[String]) -> ExitCode {
    let mut no_install = false;
    let mut filtered = Vec::new();
    for a in args {
        if a == "--no-install" {
            no_install = true;
        } else {
            filtered.push(a.clone());
        }
    }

    let mut parsed = match parse_build_args(&filtered) {
        Ok(p) => p,
        Err(e) => {
            eprintln!("error: {e}");
            eprintln!(
                "usage: cargo aura watch [--clap|--vst3|--lv2] [--backend wgpu|gl] [--release] [-plug <crate>…] [--no-install] [--hot]"
            );
            return ExitCode::FAILURE;
        }
    };
    if parsed.formats.is_empty() {
        parsed.formats.push("clap".into());
    }

    let cwd = match env::current_dir() {
        Ok(p) => p,
        Err(e) => {
            eprintln!("cwd: {e}");
            return ExitCode::FAILURE;
        }
    };

    eprintln!(
        "watching {} — Ctrl+C to stop ({})",
        cwd.display(),
        if no_install {
            "build only"
        } else {
            "build + install"
        }
    );
    if parsed.hot {
        eprintln!(
            "hot: host keeps Name.clap; watch replaces Name.impl.* — re-add the instance to swap DSP"
        );
    } else {
        eprintln!(
            "note: if a host already loaded the plugin, unload it so the copy can replace the file."
        );
        eprintln!("hint: cargo aura watch --hot avoids the Windows file lock (proxy + .impl)");
    }

    let mut stamp = watch_stamp(&cwd);
    let mut first = true;
    loop {
        if first || watch_stamp(&cwd) != stamp {
            if !first {
                // debounce burst saves (rust-analyzer + editor)
                std::thread::sleep(Duration::from_millis(250));
            }
            first = false;
            let pass = rebuild_args(&parsed);
            let code = if no_install {
                cmd_build(&pass)
            } else {
                cmd_install(&pass)
            };
            if code == ExitCode::SUCCESS {
                eprintln!("watch: ready");
            } else {
                eprintln!("watch: build failed — still watching");
            }
            stamp = watch_stamp(&cwd);
        }
        std::thread::sleep(Duration::from_millis(400));
    }
}

fn rebuild_args(p: &BuildArgs) -> Vec<String> {
    let mut a = Vec::new();
    for f in &p.formats {
        // --web already implies clap; avoid duplicating --clap in rebuild lines.
        if p.web && f == "clap" {
            continue;
        }
        a.push(format!("--{f}"));
    }
    if p.web {
        a.push("--web".into());
    }
    if p.release {
        a.push("--release".into());
    }
    if p.hot {
        a.push("--hot".into());
    }
    if let Some(backend) = p.backend {
        a.push("--backend".into());
        a.push(backend.as_flag().into());
    }
    if !p.plugins.is_empty() {
        a.push("-plug".into());
        a.extend(p.plugins.iter().cloned());
    }
    a.extend(p.rest.iter().cloned());
    a
}

/// FNV-1a-ish mix of watched file (path, size, mtime).
fn watch_stamp(root: &Path) -> u64 {
    let mut acc = 2_166_136_261u64;
    visit_watch(root, &mut acc);
    acc
}

fn visit_watch(dir: &Path, acc: &mut u64) {
    let Ok(rd) = fs::read_dir(dir) else {
        return;
    };
    for ent in rd.flatten() {
        let name = ent.file_name();
        let name = name.to_string_lossy();
        if skip_watch_dir(&name) {
            continue;
        }
        let path = ent.path();
        let Ok(meta) = ent.metadata() else {
            continue;
        };
        if meta.is_dir() {
            visit_watch(&path, acc);
            continue;
        }
        if !watch_file(&path) {
            continue;
        }
        let ms = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map_or(0, |d| d.as_secs().saturating_mul(1000));
        mix(acc, path.to_string_lossy().as_bytes());
        mix(acc, &meta.len().to_le_bytes());
        mix(acc, &ms.to_le_bytes());
    }
}

fn skip_watch_dir(name: &str) -> bool {
    matches!(
        name,
        "target" | ".git" | "node_modules" | ".idea" | ".vscode"
    ) || name.starts_with("target-")
}

fn watch_file(path: &Path) -> bool {
    let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
        return false;
    };
    if matches!(
        name,
        "Cargo.toml" | "Cargo.lock" | "aura.toml" | "build.rs" | "lib.rs" | "main.rs"
    ) {
        return true;
    }
    matches!(
        path.extension().and_then(|e| e.to_str()),
        Some("rs" | "slint" | "toml" | "ttl" | "ttf")
    )
}

fn mix(acc: &mut u64, bytes: &[u8]) {
    for &b in bytes {
        *acc ^= u64::from(b);
        *acc = acc.wrapping_mul(16_777_619);
    }
}

// ---------------------------------------------------------------------------
// build / install
// ---------------------------------------------------------------------------

fn cmd_build(args: &[String]) -> ExitCode {
    let parsed = match parse_build_args(args) {
        Ok(p) => p,
        Err(e) => {
            eprintln!("error: {e}");
            eprintln!(
                "usage: cargo aura build [--clap|--vst3|--lv2|--web] [--backend wgpu|gl] [--release] [-plug <crate> [<crate>...]] [cargo options]"
            );
            return ExitCode::FAILURE;
        }
    };

    if parsed.formats.is_empty() && !parsed.web {
        eprintln!("note: no --clap/--vst3/--lv2/--web; building default features");
    }

    if parsed.plugins.is_empty() {
        build_one(
            None,
            &parsed.formats,
            parsed.backend,
            parsed.release,
            parsed.web,
            &parsed.rest,
        )
    } else {
        for plugin in &parsed.plugins {
            if build_one(
                Some(plugin),
                &parsed.formats,
                parsed.backend,
                parsed.release,
                parsed.web,
                &parsed.rest,
            ) != ExitCode::SUCCESS
            {
                return ExitCode::FAILURE;
            }
        }
        ExitCode::SUCCESS
    }
}

fn build_one(
    plugin: Option<&str>,
    features: &[String],
    backend: Option<RendererBackend>,
    release: bool,
    web: bool,
    rest: &[String],
) -> ExitCode {
    let mut cmd = Command::new("cargo");
    cmd.arg("build");
    cmd.args(cargo_profile_args(release, web));
    if let Some(p) = plugin {
        cmd.arg("-p").arg(p);
    }
    cmd.args(cargo_feature_args(features, backend, web));
    if web && !rest_has_target(rest) {
        cmd.arg("--target").arg(WEBCLAP_TARGET);
    }
    cmd.args(rest);

    let profile_note = if web && release {
        "--profile release-webclap "
    } else if release {
        "--profile release-plugin "
    } else if web {
        "--target wasm32-unknown-unknown "
    } else {
        ""
    };
    eprintln!(
        "--- cargo build {}{}---",
        plugin.map_or(String::new(), |p| format!("-p {p} ")),
        profile_note
    );
    match cmd.status() {
        Ok(s) if s.success() => ExitCode::SUCCESS,
        Ok(s) => ExitCode::from(u8::try_from(s.code().unwrap_or(1)).unwrap_or(1)),
        Err(e) => {
            eprintln!("failed to run cargo: {e}");
            ExitCode::FAILURE
        }
    }
}

fn rest_has_target(rest: &[String]) -> bool {
    rest.iter()
        .any(|a| a == "--target" || a.starts_with("--target="))
}

fn cmd_install(args: &[String]) -> ExitCode {
    let parsed = match parse_build_args(args) {
        Ok(p) => p,
        Err(e) => {
            eprintln!("error: {e}");
            eprintln!(
                "usage: cargo aura install --clap|--vst3|--lv2|--web [--backend wgpu|gl] [--release] [-plug <crate> [<crate>...]]"
            );
            return ExitCode::FAILURE;
        }
    };

    if parsed.formats.is_empty() && !parsed.web {
        eprintln!(
            "usage: cargo aura install --clap|--vst3|--lv2|--web [--backend wgpu|gl] [--release] [-plug <crate> [<crate>...]]"
        );
        return ExitCode::FAILURE;
    }

    let profile = cargo_profile_dir(parsed.release, parsed.web);
    let target_dir = if parsed.web {
        project_target_dir().join(WEBCLAP_TARGET)
    } else {
        project_target_dir()
    };

    // If no `-plug` is given, install every plugin declared in aura.toml.
    // Fall back to legacy single-crate behaviour only when there is no aura.toml
    // or no [[plugin]] entries (e.g. inside a single plugin crate).
    let plugins = if parsed.plugins.is_empty() {
        let workspace_plugins = workspace_plugin_crates();
        if workspace_plugins.is_empty() {
            // Legacy single-crate behaviour: build the current crate.
            let mut build_args: Vec<String> =
                parsed.formats.iter().map(|f| format!("--{f}")).collect();
            if parsed.web {
                build_args.push("--web".into());
            }
            if parsed.release {
                build_args.push("--release".into());
            }
            if let Some(backend) = parsed.backend {
                build_args.push("--backend".into());
                build_args.push(backend.as_flag().into());
            }
            build_args.extend(parsed.rest.clone());
            if cmd_build(&build_args) != ExitCode::SUCCESS {
                return ExitCode::FAILURE;
            }

            let Some(pkg) = package_name() else {
                eprintln!("error: could not read [package] name from ./Cargo.toml");
                eprintln!("hint: run from a plugin crate, or use -plug <crate> [<crate>...]");
                return ExitCode::FAILURE;
            };
            return install_formats(
                &pkg,
                &target_dir,
                profile,
                &parsed.formats,
                parsed.backend,
                parsed.hot,
                parsed.web,
            );
        }
        workspace_plugins
    } else {
        parsed.plugins.clone()
    };

    for plugin in &plugins {
        let mut build_args = vec!["-plug".to_string(), plugin.clone()];
        for f in &parsed.formats {
            build_args.push(format!("--{f}"));
        }
        if parsed.web {
            build_args.push("--web".into());
        }
        if parsed.release {
            build_args.push("--release".into());
        }
        if let Some(backend) = parsed.backend {
            build_args.push("--backend".into());
            build_args.push(backend.as_flag().into());
        }
        build_args.extend(parsed.rest.clone());
        if cmd_build(&build_args) != ExitCode::SUCCESS {
            return ExitCode::FAILURE;
        }
        if install_formats(
            plugin,
            &target_dir,
            profile,
            &parsed.formats,
            parsed.backend,
            parsed.hot,
            parsed.web,
        ) != ExitCode::SUCCESS
        {
            return ExitCode::FAILURE;
        }
    }
    ExitCode::SUCCESS
}

fn install_formats(
    pkg: &str,
    target_dir: &Path,
    profile: &str,
    features: &[String],
    backend: Option<RendererBackend>,
    hot: bool,
    web: bool,
) -> ExitCode {
    if web {
        if let Err(e) = install_webclap(pkg, target_dir, profile) {
            eprintln!("install --web for {pkg}: {e}");
            return ExitCode::FAILURE;
        }
        return ExitCode::SUCCESS;
    }
    for feat in features {
        let res = match feat.as_str() {
            "clap" => install_clap(pkg, target_dir, profile, backend, hot),
            "vst3" => install_vst3(pkg, target_dir, profile, backend),
            "lv2" => install_lv2(pkg, target_dir, profile, backend),
            _ => Ok(()),
        };
        if let Err(e) = res {
            eprintln!("install --{feat} for {pkg}: {e}");
            return ExitCode::FAILURE;
        }
    }
    ExitCode::SUCCESS
}

/// Package `{pkg}.wasm` as `{display}.wclap/` + `{display}.wclap.tar.gz`.
///
/// Bundle: `module.wasm`, `index.html`, optional kit + Open UI extras, `LICENSE`.
/// When the plugin crate has `web/index.html`, pack that page + kit assets;
/// else stub unless sources declare `web_device_panel` (then error).
/// Open UI: packs `editor.html` + optional `ui.js`/`ui.wasm`/`ui_bg.wasm`;
/// fail-hard if sources declare `web_editor` without `web/editor.html`.
fn install_webclap(pkg: &str, target_dir: &Path, profile: &str) -> Result<(), String> {
    let dir = target_dir.join(profile);
    if !dir.is_dir() {
        return Err(format!("no build dir {}", dir.display()));
    }
    let crate_name = pkg.replace('-', "_");
    let candidates = find_plugin_artifacts(&dir)?;
    let src = candidates
        .iter()
        .find(|p| artifact_stem(p) == Some(crate_name.as_str()))
        .ok_or_else(|| {
            format!(
                "no built .wasm for `{pkg}` in {} — crate-type cdylib + `cargo aura build --web` first",
                dir.display()
            )
        })?;

    let display = plugin_display_name(pkg);
    let dest_root = resolve_webclap_install_dir();
    fs::create_dir_all(&dest_root).map_err(|e| e.to_string())?;

    let bundle = dest_root.join(format!("{display}.wclap"));
    if bundle.exists() {
        remove_path_all(&bundle)?;
    }
    fs::create_dir_all(&bundle).map_err(|e| e.to_string())?;

    let plugin_dir = find_plugin_crate_dir(pkg).unwrap_or_else(|| PathBuf::from("."));
    let kit_dir = aura_root()?.join("crates/aura-webclap/assets");
    pack_webclap_bundle(src, &plugin_dir, &kit_dir, &bundle, &display)?;

    let archive = dest_root.join(webclap_archive_name(&display));
    write_webclap_tar_gz(&bundle, &archive)?;

    println!("installed {}", bundle.display());
    println!("archived  {}", archive.display());
    Ok(())
}

/// Resolve the plugin crate directory (cwd / `plugins/<name>` / workspace members).
fn find_plugin_crate_dir(name: &str) -> Option<PathBuf> {
    if let Ok(t) = fs::read_to_string("Cargo.toml")
        && cargo_pkg_name(&t).as_deref() == Some(name)
    {
        return Some(PathBuf::from("."));
    }
    let by_conv = PathBuf::from(format!("plugins/{name}"));
    if by_conv.join("Cargo.toml").is_file()
        && let Ok(t) = fs::read_to_string(by_conv.join("Cargo.toml"))
        && cargo_pkg_name(&t).as_deref() == Some(name)
    {
        return Some(by_conv);
    }
    if let Ok(ws) = fs::read_to_string("Cargo.toml") {
        for member in workspace_members(&ws) {
            let cargo = PathBuf::from(&member).join("Cargo.toml");
            if let Ok(t) = fs::read_to_string(&cargo)
                && cargo_pkg_name(&t).as_deref() == Some(name)
            {
                return Some(PathBuf::from(member));
            }
        }
    }
    None
}

/// Pack wasm + page into an existing `bundle/` directory.
///
/// If `plugin_dir/web/index.html` exists, copy it and kit `panel.js`/`panel.css`.
/// Else if sources declare `web_device_panel`, fail (no stub). Else write the
/// headless stub `index.html`.
fn pack_webclap_bundle(
    wasm_src: &Path,
    plugin_dir: &Path,
    kit_dir: &Path,
    bundle: &Path,
    display: &str,
) -> Result<(), String> {
    copy_replace(wasm_src, &bundle.join("module.wasm"))?;
    let page = plugin_dir.join("web/index.html");
    if page.is_file() {
        copy_replace(&page, &bundle.join("index.html"))?;
        for name in ["panel.js", "panel.css"] {
            let src = kit_dir.join(name);
            if !src.is_file() {
                return Err(format!(
                    "webclap kit missing {name} under {} — need crates/aura-webclap/assets",
                    kit_dir.display()
                ));
            }
            copy_replace(&src, &bundle.join(name))?;
        }
    } else if webclap_sources_declare_panel(plugin_dir) {
        return Err(format!(
            "`{display}` declares web_device_panel but has no web/index.html — \
             add web/index.html or drop web_device_panel for a headless stub pack"
        ));
    } else {
        eprintln!("warning: packing WebCLAP stub for `{display}` — no web/index.html");
        fs::write(bundle.join("index.html"), webclap_stub_index_html(display))
            .map_err(|e| e.to_string())?;
    }
    pack_webclap_editor(plugin_dir, bundle, display)?;
    write_webclap_license(bundle)?;
    Ok(())
}

/// Copy Open UI extras (`editor.html`, optional `ui.wasm`/`ui.js`).
/// Fail-hard if sources declare `web_editor` without `web/editor.html`.
fn pack_webclap_editor(plugin_dir: &Path, bundle: &Path, display: &str) -> Result<(), String> {
    let editor_page = plugin_dir.join("web/editor.html");
    if editor_page.is_file() {
        copy_replace(&editor_page, &bundle.join("editor.html"))?;
        for name in ["ui.wasm", "ui.js", "ui_bg.wasm"] {
            let src = plugin_dir.join("web").join(name);
            if src.is_file() {
                copy_replace(&src, &bundle.join(name))?;
            }
        }
        return Ok(());
    }
    if webclap_sources_declare_editor(plugin_dir) {
        return Err(format!(
            "`{display}` declares web_editor but has no web/editor.html — \
             add web/editor.html or drop web_editor"
        ));
    }
    Ok(())
}

/// True if `src/lib.rs` or crate-root `lib.rs` contains `web_device_panel`.
fn webclap_sources_declare_panel(plugin_dir: &Path) -> bool {
    webclap_sources_contain(plugin_dir, "web_device_panel")
}

/// True if `src/lib.rs` or crate-root `lib.rs` contains `web_editor`.
fn webclap_sources_declare_editor(plugin_dir: &Path) -> bool {
    webclap_sources_contain(plugin_dir, "web_editor")
}

fn webclap_sources_contain(plugin_dir: &Path, needle: &str) -> bool {
    for rel in ["src/lib.rs", "lib.rs"] {
        if let Ok(src) = fs::read_to_string(plugin_dir.join(rel))
            && src.contains(needle)
        {
            return true;
        }
    }
    false
}

fn webclap_archive_name(display: &str) -> String {
    format!("{display}.wclap.tar.gz")
}

/// Headless placeholder when the plugin has no `web/index.html`.
/// Local notes: `docs/webclap.md`.
fn webclap_stub_index_html(display: &str) -> String {
    format!(
        r#"<!DOCTYPE html>
<html lang="en">
<head>
<meta charset="utf-8">
<title>{display} (AURA WebCLAP)</title>
<meta name="viewport" content="width=device-width, initial-scale=1">
<style>
  html,body {{ margin:0; height:100%; background:#111; color:#bbb;
    font:14px/1.4 system-ui,sans-serif; display:grid; place-items:center; }}
  main {{ max-width:28rem; padding:1.5rem; text-align:center; }}
  code {{ color:#9cf; }}
</style>
</head>
<body>
<main>
  <h1>{display}</h1>
  <p>AURA WebCLAP bundle — <strong>headless DSP</strong> (no UI yet).</p>
  <p><code>module.wasm</code> exports <code>clap_entry</code>,
     <code>malloc</code>, <code>free</code>.</p>
</main>
</body>
</html>
"#
    )
}

fn write_webclap_license(bundle: &Path) -> Result<(), String> {
    let dest = bundle.join("LICENSE");
    // Prefer workspace LICENSE next to aura root; fall back to SPDX id.
    if let Ok(root) = aura_root() {
        let src = root.join("LICENSE");
        if src.is_file() {
            return copy_replace(&src, &dest);
        }
    }
    fs::write(&dest, "GPL-3.0-or-later\n").map_err(|e| e.to_string())
}

/// `tar -czf archive -C parent dirname` — needs system `tar` (GNU/bsdtar).
fn write_webclap_tar_gz(bundle: &Path, archive: &Path) -> Result<(), String> {
    let parent = bundle
        .parent()
        .ok_or_else(|| format!("bundle has no parent: {}", bundle.display()))?;
    let name = bundle
        .file_name()
        .and_then(|s| s.to_str())
        .ok_or_else(|| format!("bundle has no name: {}", bundle.display()))?;
    if archive.exists() {
        fs::remove_file(archive).map_err(|e| e.to_string())?;
    }
    let status = Command::new("tar")
        .args(["-czf"])
        .arg(archive)
        .arg("-C")
        .arg(parent)
        .arg(name)
        .status()
        .map_err(|e| {
            format!("failed to run tar (need GNU/bsdtar on PATH to make .wclap.tar.gz): {e}")
        })?;
    if !status.success() {
        return Err(format!(
            "tar -czf failed with status {status} for {}",
            archive.display()
        ));
    }
    Ok(())
}

fn resolve_webclap_install_dir() -> PathBuf {
    if let Ok(p) = env::var("WEBCLAPINS") {
        return PathBuf::from(p);
    }
    if let Ok(p) = env::var("WEBCLAP_PATH") {
        return PathBuf::from(p);
    }
    // Local default: next to target/ so CI/dev builds stay in-tree.
    project_target_dir().join("webclap")
}

fn install_clap(
    pkg: &str,
    target_dir: &Path,
    profile: &str,
    backend: Option<RendererBackend>,
    hot: bool,
) -> Result<(), String> {
    let dir = target_dir.join(profile);
    if !dir.is_dir() {
        return Err(format!("no build dir {}", dir.display()));
    }

    // Ship exactly this package's cdylib as `<package>.clap` — never a
    // random dependency artifact that happens to sit in the target dir.
    let crate_name = pkg.replace('-', "_");
    let candidates = find_plugin_artifacts(&dir)?;
    let src = candidates
        .iter()
        .find(|p| artifact_stem(p) == Some(crate_name.as_str()))
        .ok_or_else(|| {
            format!(
                "no built artifact for `{pkg}` in {} — crate-type cdylib + `cargo aura build --clap` first",
                dir.display()
            )
        })?;

    let dest_root = resolve_install_dir(InstallFormat::Clap)?;
    fs::create_dir_all(&dest_root).map_err(|e| {
        format!(
            "create_dir_all {}: {e} (resolved install dir — check aura.toml [install])",
            dest_root.display()
        )
    })?;

    let display = plugin_artifact_name(&plugin_display_name(pkg), backend);

    if hot {
        return install_clap_hot(src, &dest_root, &display, profile);
    }

    let dest = dest_root.join(format!("{display}.clap"));

    // macOS hosts / clap-validator load CLAP via CFBundle ("Could not open bundle"
    // if we ship a flat Mach-O). Linux/Windows use a single file named `*.clap`.
    #[cfg(target_os = "macos")]
    {
        remove_path_all(&dest)?;
        let macos_dir = dest.join("Contents").join("MacOS");
        fs::create_dir_all(&macos_dir)
            .map_err(|e| format!("create_dir_all {}: {e}", macos_dir.display()))?;
        let binary = macos_dir.join(&display);
        fs::copy(src, &binary)
            .map_err(|e| format!("copy {} → {}: {e}", src.display(), binary.display()))?;
        // Ensure the bundle executable is +x (copy can drop mode on some FS).
        {
            use std::os::unix::fs::PermissionsExt;
            let meta = fs::metadata(&binary).map_err(|e| e.to_string())?;
            let mut perms = meta.permissions();
            perms.set_mode(0o755);
            fs::set_permissions(&binary, perms).map_err(|e| e.to_string())?;
        }
        let plist = clap_macos_info_plist(&display);
        let plist_path = dest.join("Contents").join("Info.plist");
        fs::write(&plist_path, plist)
            .map_err(|e| format!("write {}: {e}", plist_path.display()))?;
        println!("installed {} (macOS bundle)", dest.display());
        return Ok(());
    }

    #[cfg(not(target_os = "macos"))]
    {
        // Replacing a previous macOS-style directory with a file (cross-compile
        // edge case / shared install dir).
        if dest.is_dir() {
            remove_path_all(&dest)?;
        }
        copy_replace(src, &dest)?;
        println!("installed {}", dest.display());
        Ok(())
    }
}

/// Copy `src` over `dest`, retrying if the host still has the binary mapped
/// (common on Windows while a DAW holds the .clap).
fn copy_replace(src: &Path, dest: &Path) -> Result<(), String> {
    const TRIES: u32 = 8;
    let mut last = String::new();
    for i in 0..TRIES {
        match fs::copy(src, dest) {
            Ok(_) => return Ok(()),
            Err(e) => {
                last = format!("copy {} → {}: {e}", src.display(), dest.display());
                if i + 1 < TRIES {
                    std::thread::sleep(std::time::Duration::from_millis(250));
                }
            }
        }
    }
    Err(format!(
        "{last} — host probably still has the plugin loaded; unload or retry"
    ))
}

/// Host-mapped proxy + sibling impl. Watch overwrites the impl; re-add the
/// instance in the DAW to pick up new DSP (existing instances keep their gen).
fn install_clap_hot(
    src: &Path,
    dest_root: &Path,
    display: &str,
    profile: &str,
) -> Result<(), String> {
    let impl_dest = dest_root.join(format!("{display}{}", hot_impl_suffix()));
    if impl_dest.is_dir() {
        remove_path_all(&impl_dest)?;
    }
    copy_replace(src, &impl_dest)?;
    println!("installed impl {}", impl_dest.display());

    let proxy_src = build_aura_hot(is_release_profile(profile))?;
    let dest = dest_root.join(format!("{display}.clap"));

    #[cfg(target_os = "macos")]
    {
        remove_path_all(&dest)?;
        let macos_dir = dest.join("Contents").join("MacOS");
        fs::create_dir_all(&macos_dir)
            .map_err(|e| format!("create_dir_all {}: {e}", macos_dir.display()))?;
        let binary = macos_dir.join(display);
        fs::copy(&proxy_src, &binary)
            .map_err(|e| format!("copy {} → {}: {e}", proxy_src.display(), binary.display()))?;
        {
            use std::os::unix::fs::PermissionsExt;
            let meta = fs::metadata(&binary).map_err(|e| e.to_string())?;
            let mut perms = meta.permissions();
            perms.set_mode(0o755);
            fs::set_permissions(&binary, perms).map_err(|e| e.to_string())?;
        }
        let plist = clap_macos_info_plist(display);
        let plist_path = dest.join("Contents").join("Info.plist");
        fs::write(&plist_path, plist)
            .map_err(|e| format!("write {}: {e}", plist_path.display()))?;
        println!("installed proxy {} (macOS bundle)", dest.display());
        return Ok(());
    }

    #[cfg(not(target_os = "macos"))]
    {
        if dest.is_dir() {
            remove_path_all(&dest)?;
        }
        copy_replace(&proxy_src, &dest)?;
        println!("installed proxy {}", dest.display());
        Ok(())
    }
}

fn hot_impl_suffix() -> &'static str {
    if cfg!(windows) {
        ".impl.dll"
    } else if cfg!(target_os = "macos") {
        ".impl.dylib"
    } else {
        ".impl.so"
    }
}

fn build_aura_hot(release: bool) -> Result<PathBuf, String> {
    let root = aura_root()?;
    let mut cmd = Command::new("cargo");
    cmd.arg("build")
        .arg("-p")
        .arg("aura-hot")
        .arg("--manifest-path")
        .arg(root.join("Cargo.toml"));
    // Hot proxy is tiny; plain --release is enough (no ship LTO needed).
    if release {
        cmd.arg("--release");
    }
    eprintln!("--- cargo build -p aura-hot ---");
    let st = cmd
        .status()
        .map_err(|e| format!("failed to run cargo: {e}"))?;
    if !st.success() {
        return Err("cargo build -p aura-hot failed".into());
    }
    let profile = if release { "release" } else { "debug" };
    let dir = root.join("target").join(profile);
    for name in [
        "aura_hot.dll",
        "libaura_hot.so",
        "libaura_hot.dylib",
        "aura_hot.so",
        "aura_hot.dylib",
    ] {
        let p = dir.join(name);
        if p.is_file() {
            return Ok(p);
        }
    }
    Err(format!(
        "aura-hot artifact missing in {} — crate-type cdylib",
        dir.display()
    ))
}

/// Minimal loadable-bundle Info.plist for a macOS `.clap`.
///
/// `CFBundleExecutable` must match the binary name under `Contents/MacOS/`.
/// Built on all hosts so unit tests cover the template; only `install_clap`
/// on macOS writes it to disk.
#[cfg(any(target_os = "macos", test))]
fn clap_macos_info_plist(display_name: &str) -> String {
    // Escape XML special chars in the display name (plugins are usually
    // [A-Za-z0-9._-], but don't corrupt plist on odd names).
    let esc = |s: &str| {
        s.replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;")
            .replace('"', "&quot;")
    };
    let name = esc(display_name);
    let id = esc(&format!("com.lx-audiolabs.{display_name}"));
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
	<key>CFBundleDevelopmentRegion</key>
	<string>English</string>
	<key>CFBundleExecutable</key>
	<string>{name}</string>
	<key>CFBundleIdentifier</key>
	<string>{id}</string>
	<key>CFBundleInfoDictionaryVersion</key>
	<string>6.0</string>
	<key>CFBundleName</key>
	<string>{name}</string>
	<key>CFBundlePackageType</key>
	<string>BNDL</string>
	<key>CFBundleVersion</key>
	<string>1.0</string>
	<key>CFBundleShortVersionString</key>
	<string>1.0</string>
</dict>
</plist>
"#
    )
}

fn remove_path_all(path: &Path) -> Result<(), String> {
    if !path.exists() {
        return Ok(());
    }
    if path.is_dir() {
        fs::remove_dir_all(path).map_err(|e| format!("remove_dir_all {}: {e}", path.display()))
    } else {
        fs::remove_file(path).map_err(|e| format!("remove_file {}: {e}", path.display()))
    }
}

/// Install as a VST3 module bundle:
/// ```text
/// <name>.vst3/Contents/<arch>/<name>.vst3   # renamed cdylib
/// ```
/// Arch folder follows Steinberg: `x86_64-win`, `x86_64-linux`, `MacOS`, …
fn install_vst3(
    pkg: &str,
    target_dir: &Path,
    profile: &str,
    backend: Option<RendererBackend>,
) -> Result<(), String> {
    let dir = target_dir.join(profile);
    if !dir.is_dir() {
        return Err(format!("no build dir {}", dir.display()));
    }

    let crate_name = pkg.replace('-', "_");
    let candidates = find_plugin_artifacts(&dir)?;
    let src = candidates
        .iter()
        .find(|p| artifact_stem(p) == Some(crate_name.as_str()))
        .ok_or_else(|| {
            format!(
                "no built artifact for `{pkg}` in {} — crate-type cdylib + `cargo aura build --vst3` first",
                dir.display()
            )
        })?;

    let display = plugin_artifact_name(&plugin_display_name(pkg), backend);
    let dest_root = resolve_install_dir(InstallFormat::Vst3)?;
    let bundle = dest_root.join(format!("{display}.vst3"));
    let arch_dir = bundle.join("Contents").join(vst3_arch_folder());
    fs::create_dir_all(&arch_dir).map_err(|e| {
        format!(
            "create_dir_all {}: {e} (resolved install dir — check aura.toml [install])",
            arch_dir.display()
        )
    })?;

    // Binary inside the bundle uses the `.vst3` extension (still a PE/ELF/Mach-O).
    let dest = arch_dir.join(format!("{display}.vst3"));
    fs::copy(src, &dest)
        .map_err(|e| format!("copy {} → {}: {e}", src.display(), dest.display()))?;
    println!("installed {}", bundle.display());
    Ok(())
}

/// Install as an LV2 bundle:
/// ```text
/// <name>.lv2/
///   manifest.ttl
///   plugin.ttl
///   <binary>          # package stem, platform library name
/// ```
fn install_lv2(
    pkg: &str,
    target_dir: &Path,
    profile: &str,
    backend: Option<RendererBackend>,
) -> Result<(), String> {
    let dir = target_dir.join(profile);
    if !dir.is_dir() {
        return Err(format!("no build dir {}", dir.display()));
    }

    let crate_name = pkg.replace('-', "_");
    let candidates = find_plugin_artifacts(&dir)?;
    let src = candidates
        .iter()
        .find(|p| artifact_stem(p) == Some(crate_name.as_str()))
        .ok_or_else(|| {
            format!(
                "no built artifact for `{pkg}` in {} — crate-type cdylib + `cargo aura build --lv2` first",
                dir.display()
            )
        })?;

    // TTL: prefer calling into aura-lv2 helpers via a tiny generated sidecar
    // written by the plugin feature would be ideal; for install we regenerate
    // from aura.toml plugin name + a minimal default if smoke-style.
    // Real TTL comes from `aura_lv2::bundle_ttl` when we can link it — cargo-aura
    // is a tool without plugin monomorphization. Generate a workable stereo
    // gain-style TTL from package metadata; plugins with more params should
    // ship prebuilt TTL later or we grow a build-script emit.
    //
    // For now: write TTL using package name + generic stereo+1 control "gain"
    // only when aura.toml lacks ports — actually better: shell out is wrong.
    // Install copies binary + writes TTL from a JSON sidecar if present, else
    // invokes the well-known layout for smoke-gain-class plugins.
    //
    // Practical v1: regenerate via `aura_lv2` types by embedding a small
    // template. smoke-gain has gain id=1 -24..24. Multi-param plugins get
    // ports listed in aura.toml later.
    let display = plugin_artifact_name(&plugin_display_name(pkg), backend);
    let dest_root = resolve_install_dir(InstallFormat::Lv2)?;
    let bundle = dest_root.join(format!("{display}.lv2"));
    fs::create_dir_all(&bundle).map_err(|e| e.to_string())?;

    let binary_name = src
        .file_name()
        .and_then(|s| s.to_str())
        .ok_or("artifact has no file name")?
        .to_string();

    // Prefer TTL produced at build time if the plugin left one next to the artifact.
    let ttl_dir = dir.join(format!("{pkg}-lv2-ttl"));
    let (manifest, plugin_ttl) = if ttl_dir.join("manifest.ttl").is_file() {
        (
            fs::read_to_string(ttl_dir.join("manifest.ttl")).map_err(|e| e.to_string())?,
            fs::read_to_string(ttl_dir.join("plugin.ttl")).map_err(|e| e.to_string())?,
        )
    } else {
        // Fallback template (stereo FX + optional gain control) — good enough
        // for smoke-gain; authors can place `{pkg}-lv2-ttl/` after a future
        // `cargo aura lv2-ttl` command.
        lv2_fallback_ttl(pkg, &plugin_artifact_name(pkg, backend), &binary_name)
    };

    // Rewrite binary name in manifest if the fallback used a placeholder.
    let manifest = manifest.replace("BINARY_PLACEHOLDER", &binary_name);

    fs::write(bundle.join("manifest.ttl"), manifest).map_err(|e| e.to_string())?;
    fs::write(bundle.join("plugin.ttl"), plugin_ttl).map_err(|e| e.to_string())?;

    let dest_bin = bundle.join(&binary_name);
    fs::copy(src, &dest_bin)
        .map_err(|e| format!("copy {} → {}: {e}", src.display(), dest_bin.display()))?;
    println!("installed {}", bundle.display());
    Ok(())
}

/// Minimal stereo-FX TTL when no build-time sidecar exists.
#[allow(clippy::needless_raw_string_hashes, clippy::uninlined_format_args)]
fn lv2_fallback_ttl(name: &str, uri_id: &str, binary_name: &str) -> (String, String) {
    let uri = format!("https://lx-audiolabs.dev/lv2/{uri_id}");
    let manifest = format!(
        "\
@prefix lv2:  <http://lv2plug.in/ns/lv2core#> .
@prefix rdfs: <http://www.w3.org/2000/01/rdf-schema#> .

<{uri}>
    a lv2:Plugin ;
    lv2:binary <{binary_name}> ;
    rdfs:seeAlso <plugin.ttl> .
"
    );
    let plugin = format!(
        "\
@prefix doap:  <http://usefulinc.com/ns/doap#> .
@prefix lv2:   <http://lv2plug.in/ns/lv2core#> .
@prefix rdfs:  <http://www.w3.org/2000/01/rdf-schema#> .
@prefix state: <http://lv2plug.in/ns/ext/state#> .
@prefix ui:    <http://lv2plug.in/ns/extensions/ui#> .

<{uri}>
    a lv2:Plugin, lv2:AmplifierPlugin ;
    doap:name \"{name}\" ;
    doap:license <https://spdx.org/licenses/GPL-3.0-or-later> ;
    lv2:optionalFeature lv2:hardRTCapable ;
    lv2:extensionData state:interface ;
    ui:ui <{uri}#ui> ;
    lv2:port [
        a lv2:InputPort, lv2:AudioPort ;
        lv2:index 0 ;
        lv2:symbol \"in_l\" ;
        lv2:name \"Input L\" ;
    ] , [
        a lv2:InputPort, lv2:AudioPort ;
        lv2:index 1 ;
        lv2:symbol \"in_r\" ;
        lv2:name \"Input R\" ;
    ] , [
        a lv2:OutputPort, lv2:AudioPort ;
        lv2:index 2 ;
        lv2:symbol \"out_l\" ;
        lv2:name \"Output L\" ;
    ] , [
        a lv2:OutputPort, lv2:AudioPort ;
        lv2:index 3 ;
        lv2:symbol \"out_r\" ;
        lv2:name \"Output R\" ;
    ] , [
        a lv2:InputPort, lv2:ControlPort ;
        lv2:index 4 ;
        lv2:symbol \"gain\" ;
        lv2:name \"Gain\" ;
        lv2:default 0.0 ;
        lv2:minimum -24.0 ;
        lv2:maximum 24.0 ;
    ] .

<{uri}#ui>
    a ui:X11UI, ui:WindowsUI, ui:CocoaUI ;
    ui:binary <{binary_name}> ;
    lv2:extensionData ui:idleInterface .
"
    );
    (manifest, plugin)
}

fn vst3_arch_folder() -> &'static str {
    #[cfg(all(target_os = "windows", target_arch = "x86_64"))]
    {
        "x86_64-win"
    }
    #[cfg(all(target_os = "windows", target_arch = "aarch64"))]
    {
        "arm64-win"
    }
    #[cfg(all(target_os = "windows", target_arch = "x86"))]
    {
        "x86-win"
    }
    #[cfg(target_os = "macos")]
    {
        // Universal / host-default layout hosts expect under Contents/MacOS.
        "MacOS"
    }
    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    {
        "x86_64-linux"
    }
    #[cfg(all(target_os = "linux", target_arch = "aarch64"))]
    {
        "aarch64-linux"
    }
    #[cfg(not(any(
        all(target_os = "windows", target_arch = "x86_64"),
        all(target_os = "windows", target_arch = "aarch64"),
        all(target_os = "windows", target_arch = "x86"),
        target_os = "macos",
        all(target_os = "linux", target_arch = "x86_64"),
        all(target_os = "linux", target_arch = "aarch64"),
    )))]
    {
        "unknown-arch"
    }
}

/// Format-specific install destination.
#[derive(Clone, Copy)]
enum InstallFormat {
    Clap,
    Vst3,
    #[allow(dead_code)] // used when LV2 install lands
    Lv2,
}

impl InstallFormat {
    fn env_keys(self) -> &'static [&'static str] {
        match self {
            Self::Clap => &["CLAPINS", "CLAP_PATH"],
            Self::Vst3 => &["VST3INS", "VST3_PATH"],
            Self::Lv2 => &["LV2INS", "LV2_PATH"],
        }
    }

    fn toml_key(self) -> &'static str {
        match self {
            Self::Clap => "clap",
            Self::Vst3 => "vst3",
            Self::Lv2 => "lv2",
        }
    }

    fn subdir(self) -> &'static str {
        match self {
            Self::Clap => "CLAP",
            Self::Vst3 => "VST3",
            Self::Lv2 => "LV2",
        }
    }
}

/// Resolve install root for a format.
///
/// Order: env override → `aura.toml` per-format path → `aura.toml` `[install].dir`
/// + format subdir → OS host default.
fn resolve_install_dir(fmt: InstallFormat) -> Result<PathBuf, String> {
    for key in fmt.env_keys() {
        if let Ok(p) = env::var(key)
            && !p.trim().is_empty()
        {
            return expand_path(p.trim());
        }
    }

    let cfg = read_aura_install_config();
    if let Some(p) = cfg.get(fmt.toml_key()) {
        return expand_path(p);
    }
    if let Some(base) = cfg.get("dir").or_else(|| cfg.get("installdir")) {
        return Ok(expand_path(base)?.join(fmt.subdir()));
    }

    default_install_dir(fmt)
}

/// Line-scan `./aura.toml` `[install]` table — no toml crate needed.
/// Keys: `dir`, `installdir`, `clap`, `vst3`, `lv2`.
fn read_aura_install_config() -> std::collections::HashMap<String, String> {
    let mut out = std::collections::HashMap::new();
    let Ok(text) = fs::read_to_string("aura.toml") else {
        return out;
    };
    let mut in_install = false;
    for line in text.lines() {
        let line = line.split('#').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        if line.starts_with('[') {
            in_install = line == "[install]";
            continue;
        }
        if !in_install {
            continue;
        }
        let Some((key, val)) = line.split_once('=') else {
            continue;
        };
        let key = key.trim().to_ascii_lowercase();
        let val = val.trim().trim_matches('"').trim_matches('\'').to_string();
        if matches!(key.as_str(), "dir" | "installdir" | "clap" | "vst3" | "lv2") && !val.is_empty()
        {
            out.insert(key, val);
        }
    }
    out
}

/// Look up an environment variable; on Windows, match case-insensitively.
fn env_lookup(name: &str) -> Option<String> {
    if let Ok(v) = env::var(name) {
        return Some(v);
    }
    // Windows env block is case-insensitive; some hosts only expose mixed case.
    let want = name.to_ascii_uppercase();
    env::vars()
        .find(|(k, _)| k.to_ascii_uppercase() == want)
        .map(|(_, v)| v)
}

/// Expand `%VAR%`, `$VAR` / `${VAR}`, and leading `~` in install paths.
///
/// Unresolved `%VAR%` segments are **not** left in place (that created
/// relative folders literally named `%LOCALAPPDATA%` under the project).
fn expand_path(raw: &str) -> Result<PathBuf, String> {
    let mut s = raw.to_string();

    // Normalize TOML-style doubled backslashes from line-scan reads.
    s = s.replace("\\\\", "\\");

    // Windows-style %VAR% — replace until none left.
    while let Some(start) = s.find('%') {
        let rest = &s[start + 1..];
        let Some(end_rel) = rest.find('%') else {
            return Err(format!(
                "install path has unclosed %…%: {raw:?} (after partial expand: {s:?})"
            ));
        };
        if end_rel == 0 {
            return Err(format!("install path has empty %…%: {raw:?}"));
        }
        let name = &rest[..end_rel];
        if !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
            return Err(format!(
                "install path has invalid env name %{name}% in {raw:?}"
            ));
        }
        let Some(repl) = env_lookup(name) else {
            return Err(format!(
                "install path env %{name}% is not set (from {raw:?}). \
                 Set the variable or use a concrete path in aura.toml [install]"
            ));
        };
        let end = start + 1 + end_rel + 1; // inclusive of closing %
        s.replace_range(start..end, &repl);
    }

    // $VAR or ${VAR}
    let mut out = String::with_capacity(s.len());
    let chars: Vec<char> = s.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '$' && i + 1 < chars.len() {
            if chars[i + 1] == '{' {
                if let Some(close) = chars[i + 2..].iter().position(|&c| c == '}') {
                    let name: String = chars[i + 2..i + 2 + close].iter().collect();
                    let repl = env_lookup(&name).ok_or_else(|| {
                        format!("install path env ${{{name}}} is not set (from {raw:?})")
                    })?;
                    out.push_str(&repl);
                    i += 3 + close;
                    continue;
                }
            } else if chars[i + 1].is_ascii_alphabetic() || chars[i + 1] == '_' {
                let mut j = i + 1;
                while j < chars.len() && (chars[j].is_ascii_alphanumeric() || chars[j] == '_') {
                    j += 1;
                }
                let name: String = chars[i + 1..j].iter().collect();
                let repl = env_lookup(&name)
                    .ok_or_else(|| format!("install path env ${name} is not set (from {raw:?})"))?;
                out.push_str(&repl);
                i = j;
                continue;
            }
        }
        out.push(chars[i]);
        i += 1;
    }
    s = out;

    if s.starts_with("~/") || s.starts_with("~\\") {
        let home = env_lookup("HOME")
            .or_else(|| env_lookup("USERPROFILE"))
            .ok_or_else(|| "cannot expand ~: HOME/USERPROFILE not set".to_string())?;
        s = format!("{home}{}", &s[1..]);
    } else if s == "~" {
        s = env_lookup("HOME")
            .or_else(|| env_lookup("USERPROFILE"))
            .ok_or_else(|| "cannot expand ~: HOME/USERPROFILE not set".to_string())?;
    }

    if s.contains('%') {
        return Err(format!(
            "install path still contains % after expand: {s:?} (from {raw:?})"
        ));
    }

    Ok(PathBuf::from(s))
}

fn default_install_dir(fmt: InstallFormat) -> Result<PathBuf, String> {
    match fmt {
        InstallFormat::Clap => default_clap_install_dir(),
        InstallFormat::Vst3 => default_vst3_install_dir(),
        InstallFormat::Lv2 => default_lv2_install_dir(),
    }
}

#[allow(clippy::unnecessary_wraps)]
fn default_vst3_install_dir() -> Result<PathBuf, String> {
    #[cfg(target_os = "windows")]
    {
        if let Ok(cf) = env::var("COMMONPROGRAMFILES") {
            return Ok(PathBuf::from(cf).join("VST3"));
        }
        Ok(PathBuf::from(r"C:\Program Files\Common Files\VST3"))
    }
    #[cfg(target_os = "macos")]
    {
        if let Ok(home) = env::var("HOME") {
            return Ok(PathBuf::from(home).join("Library/Audio/Plug-Ins/VST3"));
        }
        Err("HOME not set".into())
    }
    #[cfg(target_os = "linux")]
    {
        if let Ok(home) = env::var("HOME") {
            return Ok(PathBuf::from(home).join(".vst3"));
        }
        Err("HOME not set".into())
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos", target_os = "linux")))]
    {
        Err("unsupported OS for default VST3 path; set VST3INS or [install] in aura.toml".into())
    }
}

#[allow(clippy::unnecessary_wraps)]
fn default_lv2_install_dir() -> Result<PathBuf, String> {
    #[cfg(target_os = "windows")]
    {
        if let Ok(local) = env::var("LOCALAPPDATA") {
            return Ok(PathBuf::from(local).join("LV2"));
        }
        Ok(PathBuf::from(r"C:\Program Files\Common Files\LV2"))
    }
    #[cfg(target_os = "macos")]
    {
        if let Ok(home) = env::var("HOME") {
            return Ok(PathBuf::from(home).join("Library/Audio/Plug-Ins/LV2"));
        }
        Err("HOME not set".into())
    }
    #[cfg(target_os = "linux")]
    {
        if let Ok(home) = env::var("HOME") {
            return Ok(PathBuf::from(home).join(".lv2"));
        }
        Err("HOME not set".into())
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos", target_os = "linux")))]
    {
        Err("unsupported OS for default LV2 path; set LV2INS or [install] in aura.toml".into())
    }
}

/// `[package] name` from ./Cargo.toml (line scan — no toml dep needed).
fn package_name() -> Option<String> {
    let text = fs::read_to_string("Cargo.toml").ok()?;
    let mut in_package = false;
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            in_package = line == "[package]";
            continue;
        }
        if in_package && line.starts_with("name") {
            let val = line.split('=').nth(1)?.trim();
            return Some(val.trim_matches('"').to_string());
        }
    }
    None
}

/// Display `name` for the `[[plugin]]` entry whose `crate` matches `pkg`.
/// Falls back to `pkg` if no aura.toml or no matching entry is found.
fn plugin_display_name(pkg: &str) -> String {
    match fs::read_to_string("aura.toml") {
        Ok(text) => plugin_display_name_from_text(&text, pkg),
        Err(_) => pkg.to_string(),
    }
}

fn plugin_display_name_from_text(text: &str, pkg: &str) -> String {
    let mut in_plugin = false;
    let mut current_crate: Option<String> = None;
    let mut current_name: Option<String> = None;
    for line in text.lines() {
        let line = line.split('#').next().unwrap_or("").trim();
        if line.starts_with("[[plugin]]") {
            if current_crate.as_deref() == Some(pkg)
                && let Some(name) = current_name
            {
                return name;
            }
            in_plugin = true;
            current_crate = None;
            current_name = None;
            continue;
        }
        if line.starts_with('[') && !line.starts_with("[[") {
            in_plugin = false;
            continue;
        }
        if !in_plugin {
            continue;
        }
        if let Some((key, val)) = line.split_once('=') {
            let key = key.trim();
            let val = val.trim().trim_matches('"').trim_matches('\'').to_string();
            match key {
                "crate" => current_crate = Some(val),
                "name" => current_name = Some(val),
                _ => {}
            }
        }
    }
    if current_crate.as_deref() == Some(pkg)
        && let Some(name) = current_name
    {
        return name;
    }
    pkg.to_string()
}

/// List the `crate = "..."` values from every `[[plugin]]` block in `./aura.toml`.
/// Returns an empty vec when there is no aura.toml or no plugin entries.
fn workspace_plugin_crates() -> Vec<String> {
    let Ok(text) = fs::read_to_string("aura.toml") else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let mut in_plugin = false;
    for line in text.lines() {
        let line = line.split('#').next().unwrap_or("").trim();
        if line.starts_with("[[plugin]]") {
            in_plugin = true;
            continue;
        }
        if line.starts_with('[') && !line.starts_with("[[") {
            in_plugin = false;
            continue;
        }
        if !in_plugin {
            continue;
        }
        if let Some((key, val)) = line.split_once('=')
            && key.trim() == "crate"
        {
            out.push(val.trim().trim_matches('"').trim_matches('\'').to_string());
        }
    }
    out
}

fn artifact_stem(path: &Path) -> Option<&str> {
    let name = path.file_name()?.to_str()?;
    let stem = name.split('.').next()?;
    Some(stem.strip_prefix("lib").unwrap_or(stem))
}

fn find_plugin_artifacts(dir: &Path) -> Result<Vec<PathBuf>, String> {
    let mut out = Vec::new();
    let rd = fs::read_dir(dir).map_err(|e| e.to_string())?;
    for ent in rd.flatten() {
        let p = ent.path();
        if !p.is_file() {
            continue;
        }
        let name = p.file_name().and_then(|s| s.to_str()).unwrap_or("");
        let ext = p
            .extension()
            .and_then(|e| e.to_str())
            .map(str::to_ascii_lowercase);
        // Skip deps, build scripts, cargo-aura itself, rlibs
        if matches!(ext.as_deref(), Some("d" | "rlib" | "rmeta")) {
            continue;
        }
        if matches!(
            ext.as_deref(),
            Some("clap" | "dll" | "so" | "dylib" | "wasm")
        ) {
            // Heuristic: skip known non-plugin names
            let lower = name.to_ascii_lowercase();
            if lower.contains("cargo_aura")
                || lower.contains("aura_hot")
                || lower.starts_with("std-")
            {
                continue;
            }
            out.push(p);
        }
    }
    out.sort();
    Ok(out)
}

// Windows has no fallible path; macOS/Linux do — hence the Result.
#[allow(clippy::unnecessary_wraps)]
fn default_clap_install_dir() -> Result<PathBuf, String> {
    #[cfg(target_os = "windows")]
    {
        if let Ok(cf) = env::var("COMMONPROGRAMFILES") {
            return Ok(PathBuf::from(cf).join("CLAP"));
        }
        Ok(PathBuf::from(r"C:\Program Files\Common Files\CLAP"))
    }
    #[cfg(target_os = "macos")]
    {
        if let Ok(home) = env::var("HOME") {
            return Ok(PathBuf::from(home).join("Library/Audio/Plug-Ins/CLAP"));
        }
        Err("HOME not set".into())
    }
    #[cfg(target_os = "linux")]
    {
        if let Ok(home) = env::var("HOME") {
            return Ok(PathBuf::from(home).join(".clap"));
        }
        Err("HOME not set".into())
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos", target_os = "linux")))]
    {
        Err("unsupported OS for default CLAP path; set CLAPINS or [install] in aura.toml".into())
    }
}

fn project_target_dir() -> PathBuf {
    // Respect CARGO_TARGET_DIR; else ask cargo — a plugin that is a workspace
    // member builds into the *workspace root's* target/, not ./target.
    if let Some(dir) = env::var_os("CARGO_TARGET_DIR") {
        return PathBuf::from(dir);
    }
    metadata_target_dir().unwrap_or_else(|| PathBuf::from("target"))
}

/// `target_directory` from `cargo metadata` (string scan — no json dep needed).
fn metadata_target_dir() -> Option<PathBuf> {
    let out = Command::new("cargo")
        .args(["metadata", "--no-deps", "--format-version", "1"])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let text = String::from_utf8(out.stdout).ok()?;
    let key = "\"target_directory\":\"";
    let start = text.find(key)? + key.len();
    let rest = &text[start..];
    let end = rest.find('"')?;
    // JSON escapes backslashes on Windows ("C:\\foo") — collapse \\\\ pairs.
    Some(PathBuf::from(rest[..end].replace("\\\\", "\\")))
}

/// `FemtoVG` renderer compiled into a plugin (exactly one per binary).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RendererBackend {
    Wgpu,
    Gl,
}

impl RendererBackend {
    fn parse(s: &str) -> Result<Self, String> {
        match s {
            "wgpu" | "femtovg-wgpu" | "gpu" => Ok(Self::Wgpu),
            "gl" | "opengl" | "femtovg-gl" | "femtovg" => Ok(Self::Gl),
            other => Err(format!(
                "unknown renderer backend '{other}' (supported: wgpu, gl)"
            )),
        }
    }

    fn as_flag(self) -> &'static str {
        match self {
            Self::Wgpu => "wgpu",
            Self::Gl => "gl",
        }
    }

    fn feature(self) -> &'static str {
        match self {
            Self::Wgpu => "backend-wgpu",
            Self::Gl => "backend-gl",
        }
    }
}

/// Parsed `build` / `install` args.
#[derive(Debug, Clone, PartialEq, Eq)]
struct BuildArgs {
    formats: Vec<String>,
    release: bool,
    /// CLAP proxy + sibling `.impl` so watch can replace DSP while the host
    /// keeps `Name.clap` mapped.
    hot: bool,
    /// `wasm32-unknown-unknown` CLAP (`WebCLAP`). HTML panel when `web_device_panel` opts in.
    web: bool,
    /// Plugins selected via `-plug <name> [<name> ...]`. Empty means
    /// "current crate" (legacy single-crate behaviour).
    plugins: Vec<String>,
    /// Compile-time renderer. `None` = crate defaults (wgpu for new UI plugins).
    backend: Option<RendererBackend>,
    /// Anything else left over.
    rest: Vec<String>,
}

/// Directory under `target/` for `--release` plugin builds.
const RELEASE_PLUGIN_PROFILE: &str = "release-plugin";
/// `WebCLAP` release profile (`cargo aura build --web --release`).
const RELEASE_WEBCLAP_PROFILE: &str = "release-webclap";
/// Cargo target triple for `WebCLAP` modules.
const WEBCLAP_TARGET: &str = "wasm32-unknown-unknown";

fn cargo_profile_dir(release: bool, web: bool) -> &'static str {
    if release && web {
        RELEASE_WEBCLAP_PROFILE
    } else if release {
        RELEASE_PLUGIN_PROFILE
    } else {
        "debug"
    }
}

fn is_release_profile(profile: &str) -> bool {
    profile == "release" || profile == RELEASE_PLUGIN_PROFILE || profile == RELEASE_WEBCLAP_PROFILE
}

/// `--release` → cargo `--profile release-plugin` (or `release-webclap` with
/// `--web`) plus inline profile so external plugin workspaces still build.
fn cargo_profile_args(release: bool, web: bool) -> Vec<String> {
    if !release {
        return Vec::new();
    }
    if web {
        return vec![
            "--profile".into(),
            RELEASE_WEBCLAP_PROFILE.into(),
            "--config".into(),
            "profile.release-webclap.inherits=\"release\"".into(),
            "--config".into(),
            "profile.release-webclap.opt-level=\"s\"".into(),
            "--config".into(),
            "profile.release-webclap.lto=\"thin\"".into(),
            "--config".into(),
            "profile.release-webclap.codegen-units=1".into(),
            "--config".into(),
            "profile.release-webclap.strip=\"symbols\"".into(),
            "--config".into(),
            "profile.release-webclap.debug=false".into(),
            "--config".into(),
            "profile.release-webclap.panic=\"abort\"".into(),
        ];
    }
    vec![
        "--profile".into(),
        RELEASE_PLUGIN_PROFILE.into(),
        // Define the custom profile even when the plugin crate is not in the
        // AURA workspace (path-dep consumers / `cargo aura` from product repos).
        "--config".into(),
        "profile.release-plugin.inherits=\"release\"".into(),
        "--config".into(),
        "profile.release-plugin.lto=\"thin\"".into(),
        "--config".into(),
        "profile.release-plugin.codegen-units=1".into(),
        "--config".into(),
        "profile.release-plugin.strip=\"symbols\"".into(),
        "--config".into(),
        "profile.release-plugin.debug=false".into(),
    ]
}

fn cargo_feature_args(
    formats: &[String],
    backend: Option<RendererBackend>,
    web: bool,
) -> Vec<String> {
    let mut feats: Vec<String> = formats.to_vec();
    if let Some(backend) = backend {
        // `--backend gl` uses --no-default-features, so keep clap if the caller
        // omitted --clap/--vst3/--lv2.
        if feats.is_empty() {
            feats.push("clap".into());
        }
        feats.push(backend.feature().into());
    }
    if web && feats.is_empty() {
        feats.push("clap".into());
    }
    if feats.is_empty() {
        return Vec::new();
    }
    let joined = feats.join(",");
    // WebCLAP and GL both drop defaults (native GUI backends stay off).
    if web || backend == Some(RendererBackend::Gl) {
        vec!["--no-default-features".into(), "--features".into(), joined]
    } else {
        vec!["--features".into(), joined]
    }
}

fn plugin_artifact_name(display: &str, backend: Option<RendererBackend>) -> String {
    if backend == Some(RendererBackend::Gl) && !display.ends_with("-gl") {
        format!("{display}-gl")
    } else {
        display.to_string()
    }
}

/// Parse `build` / `install` flags plus the `-plug <crate> [<crate>...]`
/// multi-plugin selector. `-plug` consumes every following positional arg
/// until the next flag (`-` prefix). Use `--` to stop option parsing if a
/// crate name starts with `-`.
fn parse_build_args(args: &[String]) -> Result<BuildArgs, String> {
    let mut formats = Vec::new();
    let mut release = false;
    let mut hot = false;
    let mut web = false;
    let mut plugins = Vec::new();
    let mut backend = None;
    let mut rest = Vec::new();

    let mut i = 0;
    while i < args.len() {
        let a = &args[i];
        match a.as_str() {
            "--clap" => formats.push("clap".into()),
            "--vst3" => formats.push("vst3".into()),
            "--lv2" => formats.push("lv2".into()),
            "--web" | "--webclap" => web = true,
            "--release" => release = true,
            "--hot" => hot = true,
            "--backend" => {
                i += 1;
                let value = args
                    .get(i)
                    .ok_or_else(|| "--backend needs wgpu or gl".to_string())?;
                if backend.is_some() {
                    return Err("--backend given more than once".into());
                }
                backend = Some(RendererBackend::parse(value)?);
            }
            "-plug" => {
                i += 1;
                let start = i;
                while i < args.len() && !args[i].starts_with('-') {
                    plugins.push(args[i].clone());
                    i += 1;
                }
                if plugins.is_empty() || i == start {
                    return Err("-plug needs at least one crate name".into());
                }
                continue;
            }
            other if other.starts_with("--backend=") => {
                let value = other.trim_start_matches("--backend=");
                if backend.is_some() {
                    return Err("--backend given more than once".into());
                }
                backend = Some(RendererBackend::parse(value)?);
            }
            other => rest.push(other.to_string()),
        }
        i += 1;
    }

    if web {
        if hot {
            return Err("--web and --hot cannot be combined".into());
        }
        if backend.is_some() {
            return Err("--web has no native renderer backend (headless DSP)".into());
        }
        if formats.iter().any(|f| f == "vst3" || f == "lv2") {
            return Err("--web is CLAP-only (drop --vst3/--lv2)".into());
        }
        if !formats.iter().any(|f| f == "clap") {
            formats.push("clap".into());
        }
    }

    Ok(BuildArgs {
        formats,
        release,
        hot,
        web,
        plugins,
        backend,
        rest,
    })
}

// ---------------------------------------------------------------------------
// paths / utils
// ---------------------------------------------------------------------------

fn aura_root() -> Result<PathBuf, String> {
    if let Ok(p) = env::var("AURA_PATH") {
        let pb = PathBuf::from(p);
        if pb.join("crates").is_dir() {
            return pb.canonicalize().map_err(|e| e.to_string());
        }
        return Err(format!(
            "AURA_PATH={} has no crates/ directory",
            pb.display()
        ));
    }

    // tools/cargo-aura → AURA root
    let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let cand = manifest.join("../..");
    if cand.join("crates/aura-core").exists() || cand.join("crates/aura").exists() {
        return cand.canonicalize().map_err(|e| e.to_string());
    }

    // Walk from cwd upward
    let mut dir = env::current_dir().map_err(|e| e.to_string())?;
    loop {
        if dir.join("crates/aura-core").exists() || dir.join("crates/aura").exists() {
            return Ok(dir);
        }
        if !dir.pop() {
            break;
        }
    }

    Err("could not find AURA root — set AURA_PATH or run from inside the AURA repo".into())
}

fn which(bin: &str) -> Option<PathBuf> {
    let path = env::var_os("PATH")?;
    for dir in env::split_paths(&path) {
        let cand = dir.join(bin);
        if cand.is_file() {
            return Some(cand);
        }
        #[cfg(windows)]
        {
            let cand = dir.join(format!("{bin}.exe"));
            if cand.is_file() {
                return Some(cand);
            }
        }
    }
    None
}

/// Drop Windows extended-length prefix (`\\?\`) so path deps work in Cargo.toml.
fn strip_verbatim_prefix(path: &Path) -> PathBuf {
    let s = path.to_string_lossy();
    if let Some(rest) = s.strip_prefix(r"\\?\") {
        PathBuf::from(rest)
    } else {
        path.to_path_buf()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expand_path_percent_vars() {
        // SAFETY: test-only env; single-threaded unit test.
        unsafe { env::set_var("AURA_TEST_INSTALL", r"C:\Users\test\AppData\Local") };
        let p = expand_path(r"%AURA_TEST_INSTALL%\Programs\Common").unwrap();
        assert_eq!(
            p,
            PathBuf::from(r"C:\Users\test\AppData\Local\Programs\Common")
        );
        // Double backslashes as written in aura.toml line-scan values.
        let p2 = expand_path(r"%AURA_TEST_INSTALL%\\Programs\\Common").unwrap();
        assert_eq!(
            p2,
            PathBuf::from(r"C:\Users\test\AppData\Local\Programs\Common")
        );
        unsafe { env::remove_var("AURA_TEST_INSTALL") };
    }

    #[test]
    fn expand_path_dollar_and_tilde() {
        unsafe { env::set_var("AURA_TEST_HOME", "/home/dev") };
        let p = expand_path("$AURA_TEST_HOME/.clap").unwrap();
        assert_eq!(p, PathBuf::from("/home/dev/.clap"));
        let p2 = expand_path("${AURA_TEST_HOME}/.vst3").unwrap();
        assert_eq!(p2, PathBuf::from("/home/dev/.vst3"));
        unsafe { env::remove_var("AURA_TEST_HOME") };
    }

    #[test]
    fn expand_path_unknown_var_errors() {
        let err = expand_path(r"%AURA_SURELY_UNSET_XYZ%\foo").unwrap_err();
        assert!(err.contains("AURA_SURELY_UNSET_XYZ"), "{err}");
    }

    #[test]
    fn expand_localappdata_if_present() {
        if env::var("LOCALAPPDATA").is_err() {
            return;
        }
        // Exact scaffold default shape.
        let p = expand_path(r"%LOCALAPPDATA%\\Programs\\Common").unwrap();
        let s = p.to_string_lossy();
        assert!(!s.contains('%'), "{s}");
        assert!(
            s.ends_with(r"Programs\Common") || s.ends_with("Programs/Common"),
            "{s}"
        );
    }

    #[test]
    fn parse_scaffold_args_web() {
        let (formats, kind, web, pos) =
            parse_scaffold_args(&["my-plug".into(), "--web".into()]).unwrap();
        assert!(web);
        assert_eq!(formats, [] as [String; 0]);
        assert_eq!(kind, Kind::Effect);
        assert_eq!(pos, vec!["my-plug"]);
    }

    #[test]
    fn parse_scaffold_args_webclap_alias() {
        let (_, _, web, _) = parse_scaffold_args(&["--webclap".into(), "x".into()]).unwrap();
        assert!(web);
    }

    #[test]
    fn parse_scaffold_args_unknown_mentions_web() {
        let err = parse_scaffold_args(&["--nope".into()]).unwrap_err();
        assert!(err.contains("--web"), "{err}");
        assert!(err.contains("--webclap"), "{err}");
    }

    #[test]
    fn parse_build_args_formats_and_release() {
        let args = vec!["--clap".into(), "--vst3".into(), "--release".into()];
        let p = parse_build_args(&args).unwrap();
        assert_eq!(p.formats, vec!["clap", "vst3"]);
        assert!(p.release);
        assert_eq!(p.plugins.len(), 0);
        assert_eq!(p.rest.len(), 0);
    }

    #[test]
    fn release_maps_to_release_plugin_profile() {
        assert_eq!(cargo_profile_dir(false, false), "debug");
        assert_eq!(cargo_profile_dir(true, false), "release-plugin");
        assert_eq!(cargo_profile_dir(true, true), "release-webclap");
        assert_eq!(cargo_profile_dir(false, true), "debug");
        assert!(is_release_profile("release-plugin"));
        assert!(is_release_profile("release-webclap"));
        assert!(is_release_profile("release"));
        assert!(!is_release_profile("debug"));

        let args = cargo_profile_args(true, false);
        assert!(
            args.windows(2)
                .any(|w| w[0] == "--profile" && w[1] == "release-plugin")
        );
        assert!(
            args.iter()
                .any(|a| a.contains("profile.release-plugin.lto"))
        );
        assert_eq!(cargo_profile_args(false, false), [] as [String; 0]);

        let web = cargo_profile_args(true, true);
        assert!(
            web.windows(2)
                .any(|w| w[0] == "--profile" && w[1] == "release-webclap")
        );
        assert!(web.iter().any(|a| a.contains("opt-level=\"s\"")), "{web:?}");
        assert!(web.iter().any(|a| a.contains("panic=\"abort\"")), "{web:?}");
    }

    #[test]
    fn parse_build_args_web() {
        let p = parse_build_args(&[
            "--web".into(),
            "--release".into(),
            "-plug".into(),
            "smoke-gain".into(),
        ])
        .unwrap();
        assert!(p.web);
        assert!(p.release);
        assert_eq!(p.formats, vec!["clap"]);
        assert_eq!(p.plugins, vec!["smoke-gain"]);
        assert!(p.backend.is_none());
    }

    #[test]
    fn parse_build_args_webclap_alias() {
        let p = parse_build_args(&["--webclap".into()]).unwrap();
        assert!(p.web);
        assert_eq!(p.formats, vec!["clap"]);
    }

    #[test]
    fn webclap_stub_index_html_is_headless() {
        let html = webclap_stub_index_html("smoke-gain");
        assert!(html.contains("smoke-gain"), "{html}");
        assert!(
            html.contains("headless") || html.contains("no UI"),
            "{html}"
        );
        assert!(
            !html.contains("<script src="),
            "no external scripts: {html}"
        );
    }

    #[test]
    fn pack_webclap_bundle_copies_web_and_kit() {
        let root = env::temp_dir().join(format!(
            "aura-webclap-pack-{}-{}",
            std::process::id(),
            "real"
        ));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("plugin/web")).unwrap();
        fs::create_dir_all(root.join("kit")).unwrap();
        fs::create_dir_all(root.join("out")).unwrap();
        fs::write(
            root.join("plugin/web/index.html"),
            "<html>real panel</html>\n",
        )
        .unwrap();
        fs::write(root.join("kit/panel.js"), "export const PAGE_POLL = 1;\n").unwrap();
        fs::write(root.join("kit/panel.css"), ":root{}\n").unwrap();
        fs::write(root.join("module.wasm"), b"\0asm").unwrap();

        let bundle = root.join("out/Test.wclap");
        fs::create_dir_all(&bundle).unwrap();
        pack_webclap_bundle(
            &root.join("module.wasm"),
            &root.join("plugin"),
            &root.join("kit"),
            &bundle,
            "Test",
        )
        .unwrap();

        assert_eq!(
            fs::read_to_string(bundle.join("index.html")).unwrap(),
            "<html>real panel</html>\n"
        );
        assert_eq!(
            fs::read_to_string(bundle.join("panel.js")).unwrap(),
            "export const PAGE_POLL = 1;\n"
        );
        assert_eq!(
            fs::read_to_string(bundle.join("panel.css")).unwrap(),
            ":root{}\n"
        );
        assert_eq!(fs::read(bundle.join("module.wasm")).unwrap(), b"\0asm");
        assert!(bundle.join("LICENSE").is_file());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn pack_webclap_bundle_stubs_without_web() {
        let root = env::temp_dir().join(format!(
            "aura-webclap-pack-{}-{}",
            std::process::id(),
            "stub"
        ));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("plugin/src")).unwrap();
        fs::create_dir_all(root.join("kit")).unwrap();
        fs::create_dir_all(root.join("out")).unwrap();
        fs::write(root.join("plugin/src/lib.rs"), "fn process() {}\n").unwrap();
        fs::write(root.join("kit/panel.js"), "export const PAGE_POLL = 1;\n").unwrap();
        fs::write(root.join("kit/panel.css"), ":root{}\n").unwrap();
        fs::write(root.join("module.wasm"), b"\0asm").unwrap();

        let bundle = root.join("out/Stub.wclap");
        fs::create_dir_all(&bundle).unwrap();
        pack_webclap_bundle(
            &root.join("module.wasm"),
            &root.join("plugin"),
            &root.join("kit"),
            &bundle,
            "StubPlug",
        )
        .unwrap();

        let html = fs::read_to_string(bundle.join("index.html")).unwrap();
        assert!(html.contains("StubPlug"), "{html}");
        assert!(
            html.contains("headless") || html.contains("no UI"),
            "{html}"
        );
        assert!(!bundle.join("panel.js").exists(), "stub must not copy kit");
        assert!(!bundle.join("panel.css").exists(), "stub must not copy kit");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn pack_webclap_bundle_copies_editor_and_ui_wasm() {
        let root = env::temp_dir().join(format!(
            "aura-webclap-pack-{}-{}",
            std::process::id(),
            "editor"
        ));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("plugin/web")).unwrap();
        fs::create_dir_all(root.join("kit")).unwrap();
        fs::create_dir_all(root.join("out")).unwrap();
        fs::write(root.join("plugin/web/index.html"), "<html>panel</html>\n").unwrap();
        fs::write(root.join("plugin/web/editor.html"), "<html>editor</html>\n").unwrap();
        fs::write(root.join("plugin/web/ui.wasm"), b"\0asm-ui").unwrap();
        fs::write(root.join("plugin/web/ui.js"), "export {}").unwrap();
        fs::write(root.join("plugin/web/ui_bg.wasm"), b"\0asm-bg").unwrap();
        fs::write(root.join("plugin/web/foo.bin"), b"nope").unwrap();
        fs::write(root.join("kit/panel.js"), "export const PAGE_POLL = 1;\n").unwrap();
        fs::write(root.join("kit/panel.css"), ":root{}\n").unwrap();
        fs::write(root.join("module.wasm"), b"\0asm").unwrap();

        let bundle = root.join("out/Test.wclap");
        fs::create_dir_all(&bundle).unwrap();
        pack_webclap_bundle(
            &root.join("module.wasm"),
            &root.join("plugin"),
            &root.join("kit"),
            &bundle,
            "Test",
        )
        .unwrap();

        assert_eq!(
            fs::read_to_string(bundle.join("editor.html")).unwrap(),
            "<html>editor</html>\n"
        );
        assert_eq!(fs::read(bundle.join("ui.wasm")).unwrap(), b"\0asm-ui");
        assert_eq!(
            fs::read_to_string(bundle.join("ui.js")).unwrap(),
            "export {}"
        );
        assert_eq!(fs::read(bundle.join("ui_bg.wasm")).unwrap(), b"\0asm-bg");
        assert!(
            !bundle.join("foo.bin").exists(),
            "must not copy random web extras"
        );
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn pack_webclap_bundle_errors_when_editor_declared_without_page() {
        let root = env::temp_dir().join(format!(
            "aura-webclap-pack-{}-{}",
            std::process::id(),
            "fail-editor"
        ));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("plugin/src")).unwrap();
        fs::create_dir_all(root.join("kit")).unwrap();
        fs::create_dir_all(root.join("out")).unwrap();
        fs::write(
            root.join("plugin/src/lib.rs"),
            "fn web_editor() -> Option<WebEditor> { None }\n",
        )
        .unwrap();
        fs::write(root.join("module.wasm"), b"\0asm").unwrap();

        let bundle = root.join("out/Fail.wclap");
        fs::create_dir_all(&bundle).unwrap();
        let err = pack_webclap_bundle(
            &root.join("module.wasm"),
            &root.join("plugin"),
            &root.join("kit"),
            &bundle,
            "FailPlug",
        )
        .unwrap_err();
        assert!(err.contains("web_editor"), "{err}");
        assert!(err.contains("web/editor.html"), "{err}");
        assert!(
            !bundle.join("editor.html").is_file(),
            "must not write editor.html"
        );
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn pack_webclap_bundle_errors_when_panel_declared_without_web() {
        let root = env::temp_dir().join(format!(
            "aura-webclap-pack-{}-{}",
            std::process::id(),
            "fail-panel"
        ));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("plugin/src")).unwrap();
        fs::create_dir_all(root.join("kit")).unwrap();
        fs::create_dir_all(root.join("out")).unwrap();
        fs::write(
            root.join("plugin/src/lib.rs"),
            "fn web_device_panel() -> Option<WebDevicePanel> { None }\n",
        )
        .unwrap();
        fs::write(root.join("module.wasm"), b"\0asm").unwrap();

        let bundle = root.join("out/Fail.wclap");
        fs::create_dir_all(&bundle).unwrap();
        let err = pack_webclap_bundle(
            &root.join("module.wasm"),
            &root.join("plugin"),
            &root.join("kit"),
            &bundle,
            "FailPlug",
        )
        .unwrap_err();
        assert!(err.contains("web_device_panel"), "{err}");
        assert!(err.contains("web/index.html"), "{err}");
        assert!(
            !bundle.join("index.html").is_file(),
            "must not write stub index.html"
        );
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn webclap_tar_gz_name() {
        assert_eq!(
            webclap_archive_name("Smoke Gain"),
            "Smoke Gain.wclap.tar.gz"
        );
    }

    #[test]
    fn parse_build_args_web_rejects_vst3() {
        let err = parse_build_args(&["--web".into(), "--vst3".into()]).unwrap_err();
        assert!(err.contains("CLAP-only"), "{err}");
    }

    #[test]
    fn parse_build_args_web_rejects_backend() {
        let err = parse_build_args(&["--web".into(), "--backend".into(), "gl".into()]).unwrap_err();
        assert!(err.contains("headless"), "{err}");
    }

    #[test]
    fn parse_build_args_web_rejects_hot() {
        let err = parse_build_args(&["--web".into(), "--hot".into()]).unwrap_err();
        assert!(err.contains("--hot"), "{err}");
    }

    #[test]
    fn parse_build_args_single_plug() {
        let args = vec!["--clap".into(), "-plug".into(), "aether".into()];
        let p = parse_build_args(&args).unwrap();
        assert_eq!(p.formats, vec!["clap"]);
        assert_eq!(p.plugins, vec!["aether"]);
        assert!(!p.release);
    }

    #[test]
    fn parse_build_args_multi_plug() {
        let args = vec![
            "--clap".into(),
            "--vst3".into(),
            "-plug".into(),
            "aether".into(),
            "meridian".into(),
            "equilibrium".into(),
            "--release".into(),
        ];
        let p = parse_build_args(&args).unwrap();
        assert_eq!(p.formats, vec!["clap", "vst3"]);
        assert!(p.release);
        assert_eq!(p.plugins, vec!["aether", "meridian", "equilibrium"]);
        assert_eq!(p.rest.len(), 0);
    }

    #[test]
    fn parse_build_args_plug_stops_at_next_flag() {
        let args = vec![
            "-plug".into(),
            "aether".into(),
            "meridian".into(),
            "--clap".into(),
        ];
        let p = parse_build_args(&args).unwrap();
        assert_eq!(p.plugins, vec!["aether", "meridian"]);
        assert_eq!(p.formats, vec!["clap"]);
    }

    #[test]
    fn parse_build_args_plug_without_name_errors() {
        let args = vec!["--clap".into(), "-plug".into()];
        assert!(parse_build_args(&args).is_err());
    }

    #[test]
    fn parse_build_args_passes_through_cargo_options() {
        let args = vec![
            "--clap".into(),
            "-plug".into(),
            "aether".into(),
            "--target".into(),
            "x86_64-unknown-linux-gnu".into(),
        ];
        let p = parse_build_args(&args).unwrap();
        assert_eq!(p.formats, vec!["clap"]);
        assert_eq!(p.plugins, vec!["aether"]);
        assert_eq!(p.rest, vec!["--target", "x86_64-unknown-linux-gnu"]);
        assert_eq!(p.backend, None);
    }

    #[test]
    fn parse_build_args_backend_gl() {
        let p = parse_build_args(&["--clap".into(), "--backend".into(), "gl".into()]).unwrap();
        assert_eq!(p.backend, Some(RendererBackend::Gl));
        assert_eq!(p.formats, vec!["clap"]);
        assert_eq!(p.rest, Vec::<String>::new());
    }

    #[test]
    fn parse_build_args_backend_equals_and_aliases() {
        let p = parse_build_args(&["--backend=opengl".into()]).unwrap();
        assert_eq!(p.backend, Some(RendererBackend::Gl));
        let p = parse_build_args(&["--backend".into(), "femtovg-wgpu".into()]).unwrap();
        assert_eq!(p.backend, Some(RendererBackend::Wgpu));
    }

    #[test]
    fn parse_build_args_unknown_backend_errors() {
        let err = parse_build_args(&["--backend".into(), "skia".into()]).unwrap_err();
        assert!(err.contains("skia"), "{err}");
    }

    #[test]
    fn parse_build_args_backend_needs_value() {
        assert!(parse_build_args(&["--backend".into()]).is_err());
    }

    #[test]
    fn plugin_artifact_name_gl_suffix() {
        assert_eq!(plugin_artifact_name("Smoke Gain", None), "Smoke Gain");
        assert_eq!(
            plugin_artifact_name("Smoke Gain", Some(RendererBackend::Wgpu)),
            "Smoke Gain"
        );
        assert_eq!(
            plugin_artifact_name("Smoke Gain", Some(RendererBackend::Gl)),
            "Smoke Gain-gl"
        );
        assert_eq!(
            plugin_artifact_name("Smoke Gain-gl", Some(RendererBackend::Gl)),
            "Smoke Gain-gl"
        );
    }

    #[test]
    fn cargo_feature_args_gl_disables_defaults() {
        let args = cargo_feature_args(&["clap".into()], Some(RendererBackend::Gl), false);
        assert_eq!(
            args,
            vec!["--no-default-features", "--features", "clap,backend-gl"]
        );
    }

    #[test]
    fn cargo_feature_args_wgpu_keeps_defaults() {
        let args = cargo_feature_args(&["clap".into()], Some(RendererBackend::Wgpu), false);
        assert_eq!(args, vec!["--features", "clap,backend-wgpu"]);
    }

    #[test]
    fn cargo_feature_args_none_is_formats_only() {
        let args = cargo_feature_args(&["clap".into(), "vst3".into()], None, false);
        assert_eq!(args, vec!["--features", "clap,vst3"]);
    }

    #[test]
    fn cargo_feature_args_gl_without_format_keeps_clap() {
        let args = cargo_feature_args(&[], Some(RendererBackend::Gl), false);
        assert_eq!(
            args,
            vec!["--no-default-features", "--features", "clap,backend-gl"]
        );
    }

    #[test]
    fn cargo_feature_args_web_is_headless_clap() {
        let args = cargo_feature_args(&["clap".into()], None, true);
        assert_eq!(args, vec!["--no-default-features", "--features", "clap"]);
    }

    #[test]
    fn plugin_display_name_from_aura_toml() {
        let text = r#"
[[plugin]]
name = "Aether"
bundle_id = "aether"
crate = "aether"
category = "effect"

[[plugin]]
name = "Lucent Relay"
bundle_id = "lucentrelay"
crate = "lucent-relay"
category = "analyzer"
"#;
        assert_eq!(plugin_display_name_from_text(text, "aether"), "Aether");
        assert_eq!(
            plugin_display_name_from_text(text, "lucent-relay"),
            "Lucent Relay"
        );
        assert_eq!(plugin_display_name_from_text(text, "unknown"), "unknown");
    }

    #[test]
    fn clap_macos_plist_has_bundle_keys() {
        let p = clap_macos_info_plist("smoke-gain");
        assert!(p.contains("CFBundleExecutable"), "{p}");
        assert!(p.contains("<string>smoke-gain</string>"), "{p}");
        assert!(p.contains("CFBundlePackageType"), "{p}");
        assert!(p.contains("<string>BNDL</string>"), "{p}");
        assert!(p.contains("com.lx-audiolabs.smoke-gain"), "{p}");
    }

    #[test]
    fn clap_macos_plist_escapes_xml() {
        let p = clap_macos_info_plist("a&b<c>");
        assert!(p.contains("a&amp;b&lt;c&gt;"), "{p}");
        assert!(!p.contains("a&b<c>"), "{p}");
    }

    #[test]
    fn watch_file_picks_rust_and_slint() {
        assert!(watch_file(Path::new("src/lib.rs")));
        assert!(watch_file(Path::new("ui/main.slint")));
        assert!(watch_file(Path::new("Cargo.toml")));
        assert!(!watch_file(Path::new("README.md")));
        assert!(skip_watch_dir("target"));
        assert!(skip_watch_dir("target-check"));
        assert!(!skip_watch_dir("src"));
    }

    #[test]
    fn rebuild_args_roundtrip() {
        let p = parse_build_args(&[
            "--clap".into(),
            "--release".into(),
            "--hot".into(),
            "-plug".into(),
            "smoke-gain".into(),
        ])
        .unwrap();
        assert!(p.hot);
        assert_eq!(
            rebuild_args(&p),
            vec!["--clap", "--release", "--hot", "-plug", "smoke-gain"]
        );
    }

    #[test]
    fn rebuild_args_includes_backend() {
        let p = parse_build_args(&[
            "--clap".into(),
            "--backend".into(),
            "gl".into(),
            "-plug".into(),
            "smoke-gain".into(),
        ])
        .unwrap();
        assert_eq!(
            rebuild_args(&p),
            vec!["--clap", "--backend", "gl", "-plug", "smoke-gain"]
        );
    }
}
