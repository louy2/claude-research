//! Command-line front end.
//!
//! ```text
//! hexpat parse <pattern.hexpat> [-I dir]...          check syntax, print statement summary
//! hexpat run <pattern.hexpat> <data> [-I dir]... [--json [-m]] [--tree-json] [--format] [--hidden] [--max-entries N]
//! hexpat format -p <pattern.hexpat> -i <data> [-I dir]... [-f json] [-m] [-o out.json]
//! hexpat emit-vest <pattern.hexpat> [-I dir]... [-o out.vest]
//! hexpat emit-asn1 <pattern.hexpat> [-I dir]... [-o dir] [--module NAME] [--max-len N] [--twos-complement] [--inline-enums] [--root TYPE]
//!
//! `--json` and `format -f json` produce the same JSON as the reference
//! implementation's `plcli format -f json`; `-m` adds its metadata fields.
//! ```

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use hexpat::interp::dump::DumpOptions;
use hexpat::{Runtime, Value};

fn usage() -> ExitCode {
    eprintln!("usage:\n  hexpat parse <pattern> [-I dir]...\n  hexpat run <pattern> <data> [-I dir]... [--json [-m]] [--tree-json] [--format] [--hidden] [--max-entries N] [--in name=value]... [--no-measure-checks]\n  hexpat format -p <pattern> -i <data> [-I dir]... [-f json] [-m] [-o file]\n  hexpat emit-vest <pattern> [-I dir]... [-o file] [--root TYPE]\n  hexpat termination <pattern> [-I dir]... [--all]\n  hexpat lint <pattern> [data] [-I dir]... [--all]\n  hexpat emit-asn1 <pattern> [-I dir]... [-o dir] [--module NAME] [--max-len N] [--twos-complement] [--inline-enums] [--root TYPE]\n  hexpat version");
    ExitCode::from(2)
}

struct Args {
    positional: Vec<String>,
    includes: Vec<PathBuf>,
    json: bool,
    tree_json: bool,
    meta: bool,
    pattern_opt: Option<String>,
    input_opt: Option<String>,
    formatter: String,
    format: bool,
    hidden: bool,
    max_entries: usize,
    output: Option<PathBuf>,
    root: Option<String>,
    in_vars: Vec<(String, String)>,
    quiet: bool,
    module: Option<String>,
    max_len: Option<u64>,
    twos_complement: bool,
    inline_enums: bool,
    all: bool,
    no_measure_checks: bool,
}

fn parse_args() -> Option<Args> {
    let mut a = Args {
        positional: Vec::new(),
        includes: Vec::new(),
        json: false,
        tree_json: false,
        meta: false,
        pattern_opt: None,
        input_opt: None,
        formatter: "json".to_string(),
        format: false,
        hidden: false,
        max_entries: 64,
        output: None,
        root: None,
        in_vars: Vec::new(),
        quiet: false,
        module: None,
        max_len: None,
        twos_complement: false,
        inline_enums: false,
        all: false,
        no_measure_checks: false,
    };
    let mut it = std::env::args().skip(1);
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "-I" | "--include" => a.includes.push(PathBuf::from(it.next()?)),
            "--json" => a.json = true,
            "--tree-json" => a.tree_json = true,
            "-m" | "--meta" | "--metadata" => a.meta = true,
            "-p" | "--pattern" => a.pattern_opt = Some(it.next()?),
            "-i" | "--input" => a.input_opt = Some(it.next()?),
            "-f" | "--formatter" => a.formatter = it.next()?,
            "--format" => a.format = true,
            "--hidden" => a.hidden = true,
            "--all" => a.all = true,
            "--no-measure-checks" => a.no_measure_checks = true,
            "--quiet" | "-q" => a.quiet = true,
            "--max-entries" => a.max_entries = it.next()?.parse().ok()?,
            "-o" | "--output" => a.output = Some(PathBuf::from(it.next()?)),
            "--root" => a.root = Some(it.next()?),
            "--module" => a.module = Some(it.next()?),
            "--max-len" => a.max_len = Some(it.next()?.parse().ok()?),
            "--twos-complement" => a.twos_complement = true,
            "--inline-enums" => a.inline_enums = true,
            "--in" => {
                let kv = it.next()?;
                let (k, v) = kv.split_once('=')?;
                a.in_vars.push((k.to_string(), v.to_string()));
            }
            s if s.starts_with("-I") => a.includes.push(PathBuf::from(&s[2..])),
            _ => a.positional.push(arg),
        }
    }
    Some(a)
}

/// Writes to stdout, ignoring a closed pipe (for example `| head`).
fn emit(text: &str) {
    use std::io::Write;
    let mut out = std::io::stdout().lock();
    let _ = out.write_all(text.as_bytes());
    let _ = out.flush();
}

fn main() -> ExitCode {
    // Pattern evaluation recurses per nesting level; give it a large stack.
    let child = std::thread::Builder::new().stack_size(1 << 30).spawn(real_main).expect("spawn main thread");
    child.join().unwrap_or(ExitCode::from(1))
}

fn real_main() -> ExitCode {
    let Some(args) = parse_args() else { return usage() };
    if args.positional.is_empty() {
        return usage();
    }
    match args.positional[0].as_str() {
        "parse" => cmd_parse(&args),
        "run" => cmd_run(&args),
        "format" => cmd_format(&args),
        "emit-vest" => cmd_emit(&args),
        "emit-asn1" => cmd_emit_asn1(&args),
        "termination" => cmd_termination(&args),
        "lint" => cmd_lint(&args),
        "version" | "--version" | "-V" => cmd_version(),
        _ => usage(),
    }
}

/// Prints the version of this program and which Z3 solver it would use.
fn cmd_version() -> ExitCode {
    use hexpat::smt::{has_embedded, solver, Origin};
    let solver = match solver() {
        Some(s) => {
            let origin = match s.origin {
                Origin::Variable => "named by HEXPAT_Z3",
                Origin::Embedded => "embedded",
                Origin::BesideProgram => "next to this program",
                Origin::Path => "on the PATH",
                Origin::Verus => "from scripts/setup-verus.sh",
            };
            format!("{} ({}): {}", s.version, origin, s.path.display())
        }
        None if std::env::var_os("HEXPAT_Z3").is_some() => "none (HEXPAT_Z3 is `off` or does not name a Z3 binary that starts)".to_string(),
        None if has_embedded() => "none (the embedded Z3 could not be unpacked or does not start on this system, and there is no `z3` next to this program or on the PATH; HEXPAT_Z3 can name one)".to_string(),
        None => "none (no `z3` that starts next to this program or on the PATH; HEXPAT_Z3 can name one)".to_string(),
    };
    emit(&format!("hexpat {}\nsolver: {}\n", env!("CARGO_PKG_VERSION"), solver));
    ExitCode::SUCCESS
}

/// Prints the termination verdict of every loop, unsized array and cycle
/// in a pattern. `--all` also lists the proven ones.
/// Exit code 0: all proven; 3: the rest is decided by run-time checks;
/// 2: something is not proven.
fn cmd_termination(args: &Args) -> ExitCode {
    use hexpat::termination::{analyze, Verdict};
    let Some(pattern) = args.positional.get(1) else { return usage() };
    let path = Path::new(pattern);
    let source = match read_pattern(path) {
        Ok(s) => s,
        Err(c) => return c,
    };
    let report = match analyze(&source, path, &args.includes) {
        Ok(r) => r,
        Err(e) => {
            eprintln!("{}: {}", path.display(), e);
            return ExitCode::from(1);
        }
    };
    for o in &report.obligations {
        let (tag, why) = match &o.verdict {
            Verdict::Proven(w) => ("proven", w),
            Verdict::RuntimeCheck(w) => ("run-time check", w),
            Verdict::NotProven(w) => ("not proven", w),
        };
        if args.all || tag != "proven" {
            println!("{}:{}: {}: {}: {}", o.file, o.line, o.what, tag, why);
        }
    }
    for n in &report.notes {
        println!("note: {}", n);
    }
    if !report.solver {
        println!("note: no Z3 solver could be started; the arguments that need it were not tried (`hexpat version` shows what was looked for)");
    }
    let (proven, runtime, open) = report.count();
    println!(
        "{} type(s) and {} function(s) reachable; {} obligation(s): {} proven, {} need a run-time check, {} not proven",
        report.reachable_types,
        report.reachable_functions,
        report.obligations.len(),
        proven,
        runtime,
        open
    );
    // 0: every obligation is proven. 3: the rest is decided by the
    // run-time measure checks. 2: something only the limits stop.
    if report.all_proven() {
        ExitCode::SUCCESS
    } else if report.guarded() {
        ExitCode::from(3)
    } else {
        ExitCode::from(2)
    }
}

/// Checks for pattern authors (`hexpat::lint`). With a data file, the
/// pattern is also evaluated on it and coverage, overlap and enum values
/// are reported. `--all` includes findings in imported files.
/// Exit code 2 if there is a warning.
fn cmd_lint(args: &Args) -> ExitCode {
    use hexpat::lint::{lint, lint_data, Level};
    let Some(pattern) = args.positional.get(1) else { return usage() };
    let path = Path::new(pattern);
    let source = match read_pattern(path) {
        Ok(s) => s,
        Err(c) => return c,
    };
    let mut findings = match lint(&source, path, &args.includes, args.all) {
        Ok(f) => f,
        Err(e) => {
            eprintln!("{}: {}", path.display(), e);
            return ExitCode::from(1);
        }
    };
    if let Some(input) = args.positional.get(2) {
        let data = match std::fs::read(input) {
            Ok(d) => d,
            Err(e) => {
                eprintln!("cannot read {}: {}", input, e);
                return ExitCode::from(1);
            }
        };
        let name = Path::new(input).file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        let mut rt = Runtime::new(data);
        rt.limit_caps.max_recursion = CLI_MAX_DEPTH;
        for inc in &args.includes {
            rt.add_include_path(inc);
        }
        if let Err(e) = rt.run_source(&source, path.parent()) {
            findings.push(hexpat::lint::Finding {
                file: name.clone(),
                line: 0,
                level: Level::Warning,
                check: "evaluation",
                message: format!("the pattern fails on this file: {}", e),
            });
        }
        findings.extend(lint_data(&rt, &name));
    }
    for f in &findings {
        println!("{}", f);
    }
    let warnings = findings.iter().filter(|f| f.level == Level::Warning).count();
    println!("{} warning(s), {} note(s)", warnings, findings.len() - warnings);
    if warnings > 0 {
        ExitCode::from(2)
    } else {
        ExitCode::SUCCESS
    }
}

/// The deepest nesting `#pragma eval_depth` can ask for on the command
/// line. A level needs up to about 32 KiB of stack in a debug build.
const CLI_MAX_DEPTH: usize = 4096;

fn read_pattern(path: &Path) -> Result<String, ExitCode> {
    std::fs::read_to_string(path).map_err(|e| {
        eprintln!("cannot read {}: {}", path.display(), e);
        ExitCode::from(1)
    })
}

fn cmd_parse(args: &Args) -> ExitCode {
    let Some(path) = args.positional.get(1) else { return usage() };
    let path = Path::new(path);
    let source = match read_pattern(path) {
        Ok(s) => s,
        Err(c) => return c,
    };
    let mut rt = Runtime::new(Vec::new());
    for inc in &args.includes {
        rt.add_include_path(inc);
    }
    match rt.load(&source, path.parent()) {
        Ok(program) => {
            if !args.quiet {
                println!("{}: {} top-level statement(s)", path.display(), program.statements.len());
                for s in &program.statements {
                    println!("  {}", describe(s));
                }
            }
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("{}: {}", path.display(), e);
            ExitCode::from(1)
        }
    }
}

fn describe(s: &hexpat::ast::Stmt) -> String {
    use hexpat::ast::Stmt::*;
    match s {
        Import { path, .. } => format!("import {}", path),
        Using { name, .. } | UsingForward { name, .. } => format!("using {}", name),
        Namespace { name, body, .. } => format!("namespace {} ({} statements)", name.join("::"), body.len()),
        Struct(d) => format!("struct {} ({} members)", d.name, d.body.len()),
        Union(d) => format!("union {}", d.name),
        Bitfield(d) => format!("bitfield {}", d.name),
        Enum(e) => format!("enum {} ({} entries)", e.name, e.entries.len()),
        Function(f) => format!("fn {}({} params)", f.name, f.params.len()),
        Var(v) => format!("{} {}{}", v.ty, v.name, if v.placement.is_some() { " @ ..." } else { "" }),
        Array(a) => format!("{} {}[...]", a.ty, a.name),
        Pointer(p) => format!("{} *{}", p.ty, p.name),
        other => format!("{:?}", std::mem::discriminant(other)),
    }
}

fn cmd_run(args: &Args) -> ExitCode {
    let (Some(pattern), Some(data)) = (args.positional.get(1), args.positional.get(2)) else { return usage() };
    let path = Path::new(pattern);
    let source = match read_pattern(path) {
        Ok(s) => s,
        Err(c) => return c,
    };
    let data = match std::fs::read(data) {
        Ok(d) => d,
        Err(e) => {
            eprintln!("cannot read {}: {}", data, e);
            return ExitCode::from(1);
        }
    };
    let mut rt = Runtime::new(data);
    rt.limits.check_measures = !args.no_measure_checks;
    // This thread has a large stack (see `main`), so `#pragma eval_depth`
    // may ask for deeper nesting than a library caller gets.
    rt.limit_caps.max_recursion = CLI_MAX_DEPTH;
    for inc in &args.includes {
        rt.add_include_path(inc);
    }
    for (k, v) in &args.in_vars {
        let value = match v.parse::<i128>() {
            Ok(i) => Value::Signed(i),
            Err(_) => match v.as_str() {
                "true" => Value::Bool(true),
                "false" => Value::Bool(false),
                _ => Value::Str(v.clone()),
            },
        };
        rt.set_in_variable(k, value);
    }
    let result = rt.run_source(&source, path.parent());
    if std::env::var_os("HEXPAT_STATS").is_some() {
        eprintln!("[stats] steps={} patterns={}", rt.steps(), rt.pattern_count());
    }
    let opts = DumpOptions { formatted: args.format, show_hidden: args.hidden, max_entries: args.max_entries };
    for line in &rt.console {
        emit(&format!("[out] {}\n", line));
    }
    for w in &rt.warnings {
        eprintln!("[warn] {}", w);
    }
    if !args.quiet {
        let text = if args.json {
            hexpat::interp::dump_json_imhex(&mut rt, args.meta)
        } else if args.tree_json {
            hexpat::interp::dump_json(&mut rt, &opts)
        } else {
            hexpat::interp::dump_text(&mut rt, &opts)
        };
        emit(&text);
        if args.json || args.tree_json {
            emit("\n");
        }
    }
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {}", e);
            ExitCode::from(1)
        }
    }
}

/// `hexpat format -p PATTERN -i DATA [-f json] [-m] [-o FILE]`, mirroring
/// `plcli format`.
fn cmd_format(args: &Args) -> ExitCode {
    let pattern = args.pattern_opt.clone().or_else(|| args.positional.get(1).cloned());
    let input = args.input_opt.clone().or_else(|| args.positional.get(2).cloned());
    let (Some(pattern), Some(input)) = (pattern, input) else { return usage() };
    if args.formatter != "json" {
        eprintln!("Invalid formatter. Valid formatters are: [json]");
        return ExitCode::from(2);
    }
    let path = Path::new(&pattern);
    let source = match read_pattern(path) {
        Ok(s) => s,
        Err(c) => return c,
    };
    let data = match std::fs::read(&input) {
        Ok(d) => d,
        Err(e) => {
            eprintln!("Failed to open file '{}': {}", input, e);
            return ExitCode::from(1);
        }
    };
    let mut rt = Runtime::new(data);
    rt.limits.check_measures = !args.no_measure_checks;
    // This thread has a large stack (see `main`), so `#pragma eval_depth`
    // may ask for deeper nesting than a library caller gets.
    rt.limit_caps.max_recursion = CLI_MAX_DEPTH;
    for inc in &args.includes {
        rt.add_include_path(inc);
    }
    if let Err(e) = rt.run_source(&source, path.parent()) {
        eprintln!("error: {}", e);
        return ExitCode::from(1);
    }
    let text = hexpat::interp::dump_json_imhex(&mut rt, args.meta);
    match &args.output {
        Some(o) => {
            if let Err(e) = std::fs::write(o, &text) {
                eprintln!("Failed to create output file: {}: {}", o.display(), e);
                return ExitCode::from(1);
            }
        }
        None => emit(&text),
    }
    ExitCode::SUCCESS
}

fn cmd_emit(args: &Args) -> ExitCode {
    let Some(pattern) = args.positional.get(1) else { return usage() };
    let path = Path::new(pattern);
    let source = match read_pattern(path) {
        Ok(s) => s,
        Err(c) => return c,
    };
    let mut rt = Runtime::new(Vec::new());
    for inc in &args.includes {
        rt.add_include_path(inc);
    }
    let program = match rt.load(&source, path.parent()) {
        Ok(p) => p,
        Err(e) => {
            eprintln!("{}: {}", path.display(), e);
            return ExitCode::from(1);
        }
    };
    match hexpat::emit::emit_vest(&program, rt.default_endian, args.root.as_deref()) {
        Ok(out) => {
            match &args.output {
                Some(o) => {
                    if let Err(e) = std::fs::write(o, &out.source) {
                        eprintln!("cannot write {}: {}", o.display(), e);
                        return ExitCode::from(1);
                    }
                }
                None => print!("{}", out.source),
            }
            for note in &out.notes {
                eprintln!("note: {}", note);
            }
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("{}: {}", path.display(), e);
            ExitCode::from(1)
        }
    }
}

/// Writes `<module>.asn`, `<module>.acn`, `<module>.map.json` and
/// `HexpatHarness.scala` into the `-o` directory, or prints the ASN.1 and
/// ACN sources without `-o`.
fn cmd_emit_asn1(args: &Args) -> ExitCode {
    let Some(pattern) = args.positional.get(1) else { return usage() };
    let path = Path::new(pattern);
    let source = match read_pattern(path) {
        Ok(s) => s,
        Err(c) => return c,
    };
    let mut rt = Runtime::new(Vec::new());
    for inc in &args.includes {
        rt.add_include_path(inc);
    }
    let program = match rt.load(&source, path.parent()) {
        Ok(p) => p,
        Err(e) => {
            eprintln!("{}: {}", path.display(), e);
            return ExitCode::from(1);
        }
    };
    let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("hexpat").to_string();
    let mut opts = hexpat::emit_asn1::Asn1Options { module: args.module.clone().unwrap_or(stem.clone()), root: args.root.clone(), twos_complement: args.twos_complement, inline_enums: args.inline_enums, ..Default::default() };
    if let Some(m) = args.max_len {
        opts.max_len = m;
    }
    let out = match hexpat::emit_asn1::emit_asn1(&program, rt.default_endian, &opts) {
        Ok(o) => o,
        Err(e) => {
            eprintln!("{}: {}", path.display(), e);
            return ExitCode::from(1);
        }
    };
    match &args.output {
        Some(dir) => {
            let file = stem.to_lowercase();
            let files = [
                (format!("{}.asn", file), out.asn.clone()),
                (format!("{}.acn", file), out.acn.clone()),
                (format!("{}.map.json", file), out.map_json()),
                ("HexpatHarness.scala".to_string(), out.scala_harness()),
            ];
            if let Err(e) = std::fs::create_dir_all(dir) {
                eprintln!("cannot create {}: {}", dir.display(), e);
                return ExitCode::from(1);
            }
            for (name, text) in files {
                let p = dir.join(name);
                if let Err(e) = std::fs::write(&p, text) {
                    eprintln!("cannot write {}: {}", p.display(), e);
                    return ExitCode::from(1);
                }
            }
        }
        None => {
            emit(&out.asn);
            emit("\n");
            emit(&out.acn);
        }
    }
    for note in &out.notes {
        eprintln!("note: {}", note);
    }
    for l in &out.lossy {
        eprintln!("lossy: {}", l);
    }
    if out.root.is_none() && out.trailing.is_none() {
        eprintln!("{}: the root type could not be emitted", path.display());
        return ExitCode::from(1);
    }
    ExitCode::SUCCESS
}
