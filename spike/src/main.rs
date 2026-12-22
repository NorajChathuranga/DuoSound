//! DuoSound Milestone 0A feasibility spike CLI.
//!
//! Throwaway standalone diagnostic (no Tauri, no UI) that answers one question:
//! can this Windows machine run two independent shared-mode, event-driven
//! WASAPI render streams on two chosen output endpoints at the same time,
//! stably, for at least 10 minutes?
//!
//! Commands:
//!   list      enumerate render endpoints + environment/Bluetooth/LE Audio probes
//!   run       run one experiment on two chosen endpoints (interactive human prompts)
//!   gate      full Milestone 0A protocol: two-Bluetooth run + control run
//!   selftest  automated sanity checks that need no audio hardware
//!
//! Evidence labels: VERIFIED-HW, AUTOMATED, SIMULATED, UNVERIFIED.

mod endpoints;
mod engine;
mod env;
mod report;
mod tone;

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use anyhow::{anyhow, Context, Result};
use wasapi::{deinitialize, initialize_mta};

use crate::endpoints::{
    classify_bus, enumerate_render_endpoints, find_device, resolve_selector, AudioDevice,
    BtProfile, BusType, EndpointSnapshot, EndpointState,
};
use crate::engine::{run_two_streams, RunConfig, StreamSpec, DEFAULT_BUFFER_MS};
use crate::env::{collect_environment, EnvironmentInfo};
use crate::report::{
    assess, collect_human_observations, ensure_dir, experiment_type, pair_warnings,
    render_endpoint_table, render_environment, timestamp_slug, write_report_files,
    ExperimentReport, SCHEMA_VERSION,
};

const DEFAULT_DURATION_S: f64 = 600.0; // 10 minutes (Milestone 0A minimum)

fn main() -> ExitCode {
    // COM is initialized once on the main thread (MTA) and kept alive for the
    // whole process; audio threads and the device monitor initialize their own
    // apartments. Endpoint enumeration and the poll enumerator use this one.
    let hr = initialize_mta();
    if hr.is_err() {
        eprintln!(
            "fatal: CoInitializeEx(MTA) failed on main thread: 0x{:08X}",
            hr.0
        );
        return ExitCode::from(1);
    }
    let code = real_main();
    // SAFETY: balances the initialize_mta() call above on the main thread.
    unsafe { deinitialize() };
    code
}

fn real_main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match dispatch(&args) {
        Ok(code) => code,
        Err(e) => {
            eprintln!("error: {e:#}");
            ExitCode::from(1)
        }
    }
}

fn print_usage() {
    println!(
        r#"duosound-spike {} - DuoSound Milestone 0A feasibility spike

USAGE:
  duosound-spike list [--report-dir <dir>]
      Enumerate render endpoints (MMDevice, all states) and probe OS, Bluetooth
      adapters/drivers and LE Audio indicators. Writes JSON + text snapshots.

  duosound-spike run --a <sel> --b <sel> [options]
      Run two independent shared-mode event-driven WASAPI render streams:
      phase 1 plays tone A on output A and tone B on output B, phase 2 plays
      tone A on both. Afterwards the human observer is prompted for audible
      results (skipped with --auto). Writes a JSON + text report.

  duosound-spike gate [options]
      Full Milestone 0A protocol: (1) two active Bluetooth Stereo endpoints
      (A2DP) for 10 minutes, then (2) a control run of one Bluetooth endpoint
      plus one non-Bluetooth endpoint. Prompts for human observations after
      each run. Writes a summary report plus one JSON/text report per run.

  duosound-spike selftest
      Automated checks that need no audio hardware (tone generator only).

SELECTORS (<sel>):
  endpoint index from `list` (e.g. 3), the full MMDevice ID, or a unique
  case-insensitive substring of the endpoint name / adapter name / ID.

OPTIONS:
  --a <sel>                 Output A endpoint selector (run; optional override for gate)
  --b <sel>                 Output B endpoint selector (run; optional override for gate)
  --control-b <sel>         Non-Bluetooth endpoint for the gate control run
  --minutes <M>             Duration in minutes (default 10 for gate; 10 for run)
  --seconds <S>             Duration in seconds (overrides --minutes)
  --control-minutes <M>     Control-run duration in minutes (default: same as --minutes)
  --control-seconds <S>     Control-run duration in seconds (overrides --control-minutes)
  --tone-a <Hz>             Tone on output A (default 440)
  --tone-b <Hz>             Tone on output B in phase 1 (default 660)
  --same-tone-after <S>     Seconds of distinct tones before both play tone A
                            (default: half of the run)
  --buffer-ms <MS>          Requested shared-mode buffer duration (default 100)
  --report-dir <dir>        Where to write reports (default: <spike>/reports)
  --auto                    Do not prompt the human; audibility stays UNVERIFIED
  --label <text>            Prefix for report file names
  -h, --help                Show this help
  -V, --version             Show version

EVIDENCE LABELS: VERIFIED-HW | AUTOMATED | SIMULATED | UNVERIFIED
"#,
        env!("CARGO_PKG_VERSION")
    );
}

fn default_report_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("reports")
}

fn dispatch(args: &[String]) -> Result<ExitCode> {
    if args.is_empty() || args[0] == "-h" || args[0] == "--help" || args[0] == "help" {
        print_usage();
        return Ok(ExitCode::SUCCESS);
    }
    if args[0] == "-V" || args[0] == "--version" {
        println!("duosound-spike {}", env!("CARGO_PKG_VERSION"));
        return Ok(ExitCode::SUCCESS);
    }
    let rest = &args[1..];
    match args[0].as_str() {
        "list" => cmd_list(rest),
        "run" => cmd_run(rest),
        "gate" => cmd_gate(rest),
        "selftest" => cmd_selftest(),
        other => Err(anyhow!(
            "unknown command '{other}'. Run 'duosound-spike --help' for usage."
        )),
    }
}

// ---------------------------------------------------------------------------
// Small argument parser
// ---------------------------------------------------------------------------

struct ParsedArgs {
    flags: Vec<String>,
    values: Vec<(String, String)>,
}

impl ParsedArgs {
    fn parse(args: &[String], value_flags: &[&str], bool_flags: &[&str]) -> Result<Self> {
        let mut flags = Vec::new();
        let mut values: Vec<(String, String)> = Vec::new();
        let mut i = 0;
        while i < args.len() {
            let a = &args[i];
            if bool_flags.contains(&a.as_str()) {
                flags.push(a.clone());
                i += 1;
            } else if value_flags.contains(&a.as_str()) {
                let v = args
                    .get(i + 1)
                    .ok_or_else(|| anyhow!("flag {a} requires a value"))?;
                values.push((a.clone(), v.clone()));
                i += 2;
            } else {
                return Err(anyhow!("unexpected argument '{a}' (see --help)"));
            }
        }
        Ok(Self { flags, values })
    }

    fn has(&self, flag: &str) -> bool {
        self.flags.iter().any(|f| f == flag)
    }

    fn get(&self, flag: &str) -> Option<&str> {
        self.values
            .iter()
            .rev()
            .find(|(k, _)| k == flag)
            .map(|(_, v)| v.as_str())
    }

    fn f64(&self, flag: &str) -> Result<Option<f64>> {
        match self.get(flag) {
            None => Ok(None),
            Some(v) => v
                .trim()
                .parse::<f64>()
                .ok()
                .filter(|x| x.is_finite())
                .map(Some)
                .ok_or_else(|| anyhow!("{flag}: '{v}' is not a number")),
        }
    }
}

// ---------------------------------------------------------------------------
// Shared helpers
// ---------------------------------------------------------------------------

fn collect_snapshot_and_env() -> Result<(EndpointSnapshot, EnvironmentInfo)> {
    let snap = enumerate_render_endpoints().context("enumerating render endpoints")?;
    let env = collect_environment(
        snap.counts.active_bluetooth_le,
        snap.counts.active_bluetooth_stereo,
        snap.counts.active_bluetooth_hands_free,
    );
    Ok((snap, env))
}

fn write_text_file(dir: &Path, name: &str, content: &str) -> Result<PathBuf> {
    ensure_dir(dir)?;
    let path = dir.join(name);
    std::fs::write(&path, content).with_context(|| format!("writing {}", path.display()))?;
    Ok(path)
}

fn active_bt_stereo(snap: &EndpointSnapshot) -> Vec<&AudioDevice> {
    snap.endpoints
        .iter()
        .filter(|e| {
            e.is_available && e.bus == BusType::Bluetooth && e.profile == Some(BtProfile::Stereo)
        })
        .collect()
}

fn pick_control_non_bluetooth(snap: &EndpointSnapshot) -> Option<&AudioDevice> {
    let candidates: Vec<&AudioDevice> = snap
        .endpoints
        .iter()
        .filter(|e| e.is_available && !e.is_bluetooth())
        .collect();
    // Prefer physical endpoints (wired / USB) over virtual ones for the control.
    candidates
        .iter()
        .copied()
        .find(|e| matches!(e.bus, BusType::Wired | BusType::Usb))
        .or_else(|| candidates.first().copied())
}

fn describe_endpoint(e: &AudioDevice) -> String {
    format!(
        "[{}] {} ({:?}, profile {:?}, enumerator '{}')",
        e.index, e.name, e.bus, e.profile, e.enumerator
    )
}

fn stream_spec(role: &str, ep: &AudioDevice, tone_hz: f64) -> StreamSpec {
    StreamSpec {
        role: role.to_string(),
        endpoint_index: ep.index,
        endpoint_id: ep.id.clone(),
        endpoint_name: ep.name.clone(),
        bus: format!("{:?}", ep.bus),
        profile: ep.profile.map(|p| format!("{p:?}")),
        initial_tone_hz: tone_hz,
    }
}

// ---------------------------------------------------------------------------
// list
// ---------------------------------------------------------------------------

fn cmd_list(args: &[String]) -> Result<ExitCode> {
    let parsed = ParsedArgs::parse(args, &["--report-dir"], &[])?;
    let dir = parsed
        .get("--report-dir")
        .map(PathBuf::from)
        .unwrap_or_else(default_report_dir);
    let (snap, env) = collect_snapshot_and_env()?;

    println!("{}", render_environment(&env));
    println!();
    println!("{}", render_endpoint_table(&snap));

    ensure_dir(&dir)?;
    let ts = timestamp_slug();
    let json_path = dir.join(format!("endpoints-{ts}.json"));
    let txt_path = dir.join(format!("endpoints-{ts}.txt"));
    let mut text = String::new();
    text.push_str(&render_environment(&env));
    text.push('\n');
    text.push_str(&render_endpoint_table(&snap));
    std::fs::write(
        &json_path,
        serde_json::to_string_pretty(&serde_json::json!({
            "generated_at": snap.generated_at,
            "evidence_label": "VERIFIED-HW",
            "environment": env,
            "endpoints": snap,
        }))?,
    )?;
    std::fs::write(&txt_path, &text)?;
    println!(
        "\nReports written:\n  {}\n  {}",
        txt_path.display(),
        json_path.display()
    );

    if snap.counts.active_bluetooth_stereo < 2 {
        println!(
            "\nNOTE: {} active Bluetooth Stereo (A2DP) render endpoint(s) found. The gate needs TWO active Bluetooth Stereo endpoints; connect/pair both earbuds and make sure they are enabled in Windows Sound settings, then run `duosound-spike gate`.",
            snap.counts.active_bluetooth_stereo
        );
    }
    Ok(ExitCode::SUCCESS)
}

// ---------------------------------------------------------------------------
// run / gate experiment execution
// ---------------------------------------------------------------------------

struct ExperimentParams {
    duration_s: f64,
    distinct_phase_s: f64,
    tone_a: f64,
    tone_b: f64,
    buffer_ms: f64,
    auto: bool,
    report_dir: PathBuf,
    label: Option<String>,
}

fn execute_experiment(
    snap: &EndpointSnapshot,
    env: &EnvironmentInfo,
    a_idx: usize,
    b_idx: usize,
    p: &ExperimentParams,
    interrupt: Arc<AtomicBool>,
) -> Result<(ExperimentReport, PathBuf, PathBuf)> {
    let a = find_device(snap, a_idx)
        .cloned()
        .ok_or_else(|| anyhow!("endpoint index {a_idx} not found"))?;
    let b = find_device(snap, b_idx)
        .cloned()
        .ok_or_else(|| anyhow!("endpoint index {b_idx} not found"))?;
    if a.id == b.id {
        return Err(anyhow!(
            "outputs A and B resolve to the same endpoint ({}); choose two distinct outputs",
            a.name
        ));
    }
    let exp_type = experiment_type(&a, &b);
    let warnings = pair_warnings(&a, &b);

    println!();
    println!("============================================================");
    println!(" EXPERIMENT: {exp_type}");
    println!("============================================================");
    println!("Output A: {}", describe_endpoint(&a));
    println!("Output B: {}", describe_endpoint(&b));
    println!(
        "Plan: {:.1} s total; phase 1 for {:.1} s plays {:.0} Hz on A and {:.0} Hz on B, then phase 2 plays {:.0} Hz on both.",
        p.duration_s, p.distinct_phase_s, p.tone_a, p.tone_b, p.tone_a
    );
    println!(
        "WASAPI: shared mode, event-driven, autoconvert PCM + SRC default quality, canonical 48 kHz stereo f32, requested buffer {:.0} ms.",
        p.buffer_ms
    );
    for w in &warnings {
        println!("WARNING: {w}");
    }
    if exp_type == "control_bluetooth_plus_non_bluetooth" {
        println!(
            "CONTROL HINT: output B is the non-Bluetooth endpoint (e.g. laptop speakers). Make sure it is unmuted and its volume is up before the run; it plays {:.0} Hz in phase 1 and {:.0} Hz in phase 2.",
            p.tone_b, p.tone_a
        );
    }
    if !p.auto {
        println!("A test tone will now play on both outputs. After the run you will be asked what you heard.");
    } else {
        println!(
            "Non-interactive run (--auto): no human prompt; audibility will be marked UNVERIFIED."
        );
    }
    println!("Press Ctrl+C to stop early (the report is still written).");
    println!();

    let cfg = RunConfig {
        duration_s: p.duration_s,
        distinct_phase_s: p.distinct_phase_s,
        tone_a: p.tone_a,
        tone_b: p.tone_b,
        buffer_ms: p.buffer_ms,
    };
    let spec_a = stream_spec("A", &a, p.tone_a);
    let spec_b = stream_spec("B", &b, p.tone_b);

    let outcome = run_two_streams(spec_a, spec_b, cfg, interrupt, |ev| {
        println!("  [run] {ev}");
    });

    println!();
    println!(
        "Run finished: stop reason '{}', actual duration {:.1} s",
        outcome.stop_reason, outcome.actual_duration_s
    );
    for st in &outcome.streams {
        if st.ok {
            println!(
                "  Stream {}: {:.1} s rendered | underruns {} | timeouts {} | write errors {} | late events {} | max gap {} ms | latency {} ms",
                st.role,
                st.seconds_rendered,
                st.underruns,
                st.event_timeouts,
                st.write_errors,
                st.late_events,
                st.max_gap_ms,
                st.stream_latency_ms.map(|v| format!("{v:.1}")).unwrap_or_else(|| "n/a".into())
            );
        } else {
            println!(
                "  Stream {}: FAILED TO START: {}",
                st.role,
                st.init_error
                    .clone()
                    .unwrap_or_else(|| "unknown error".into())
            );
        }
    }
    if !outcome.device_events.is_empty() {
        println!(
            "  Device events during run: {}",
            outcome.device_events.len()
        );
        for e in &outcome.device_events {
            println!("    +{:.1} s {} | {}", e.elapsed_s, e.kind, e.detail);
        }
    }

    let label_a = format!("[{}] {}", a.index, a.name);
    let label_b = format!("[{}] {}", b.index, b.name);
    let obs = collect_human_observations(&label_a, &label_b, p.tone_a, p.tone_b, p.auto, &outcome);

    let assessment = assess(exp_type, &outcome, &obs, warnings);
    let evidence_overall = assessment.audible_evidence_label.clone();
    let report = ExperimentReport {
        schema_version: SCHEMA_VERSION.to_string(),
        tool: format!("duosound-spike {}", env!("CARGO_PKG_VERSION")),
        generated_at: chrono::Local::now().to_rfc3339(),
        experiment_type: exp_type.to_string(),
        evidence_label_overall: evidence_overall,
        environment: env.clone(),
        endpoints: snap.clone(),
        output_a: a,
        output_b: b,
        run: outcome,
        human_observations: obs,
        assessment,
    };

    let prefix = match &p.label {
        Some(l) => format!("{l}-{exp_type}-{}", timestamp_slug()),
        None => format!("spike-{exp_type}-{}", timestamp_slug()),
    };
    let (json_path, txt_path) = write_report_files(&p.report_dir, &prefix, &report)?;

    println!();
    println!("VERDICT ({exp_type}):");
    println!("  {}", report.assessment.simultaneous_streams_claim);
    println!("  Suggested gate: {}", report.assessment.suggested_gate);
    println!("  Reason: {}", report.assessment.suggested_gate_reason);
    println!(
        "Report files:\n  {}\n  {}",
        txt_path.display(),
        json_path.display()
    );
    Ok((report, txt_path, json_path))
}

// ---------------------------------------------------------------------------
// run
// ---------------------------------------------------------------------------

fn cmd_run(args: &[String]) -> Result<ExitCode> {
    let parsed = ParsedArgs::parse(
        args,
        &[
            "--a",
            "--b",
            "--minutes",
            "--seconds",
            "--tone-a",
            "--tone-b",
            "--same-tone-after",
            "--buffer-ms",
            "--report-dir",
            "--label",
        ],
        &["--auto"],
    )?;
    let a_sel = parsed
        .get("--a")
        .ok_or_else(|| anyhow!("run requires --a <selector>"))?;
    let b_sel = parsed
        .get("--b")
        .ok_or_else(|| anyhow!("run requires --b <selector>"))?;
    let duration_s = parsed
        .f64("--seconds")?
        .or(parsed.f64("--minutes")?.map(|m| m * 60.0))
        .unwrap_or(DEFAULT_DURATION_S);
    if !(duration_s.is_finite() && duration_s >= 1.0) {
        return Err(anyhow!("duration must be at least 1 second"));
    }
    let tone_a =
        tone::parse_frequency(parsed.get("--tone-a").unwrap_or("440")).map_err(|e| anyhow!(e))?;
    let tone_b =
        tone::parse_frequency(parsed.get("--tone-b").unwrap_or("660")).map_err(|e| anyhow!(e))?;
    if (tone_a - tone_b).abs() < 1.0 {
        return Err(anyhow!(
            "--tone-a and --tone-b must differ by at least 1 Hz"
        ));
    }
    let buffer_ms = parsed.f64("--buffer-ms")?.unwrap_or(DEFAULT_BUFFER_MS);
    if !(5.0..=2000.0).contains(&buffer_ms) {
        return Err(anyhow!("--buffer-ms must be between 5 and 2000"));
    }
    let distinct_phase_s = parsed
        .f64("--same-tone-after")?
        .map(|v| v.clamp(0.0, duration_s))
        .unwrap_or(duration_s / 2.0);
    if distinct_phase_s <= 0.0 || distinct_phase_s >= duration_s {
        return Err(anyhow!(
            "--same-tone-after must be greater than 0 and less than the total run duration so both phases are audible"
        ));
    }

    let (snap, env) = collect_snapshot_and_env()?;
    println!("{}", render_endpoint_table(&snap));
    let a_idx = resolve_selector(&snap, a_sel)?;
    let b_idx = resolve_selector(&snap, b_sel)?;

    let interrupt = Arc::new(AtomicBool::new(false));
    let intr = Arc::clone(&interrupt);
    let _ = ctrlc::set_handler(move || {
        intr.store(true, Ordering::Relaxed);
    });

    let params = ExperimentParams {
        duration_s,
        distinct_phase_s,
        tone_a,
        tone_b,
        buffer_ms,
        auto: parsed.has("--auto"),
        report_dir: parsed
            .get("--report-dir")
            .map(PathBuf::from)
            .unwrap_or_else(default_report_dir),
        label: parsed.get("--label").map(|s| s.to_string()),
    };
    execute_experiment(&snap, &env, a_idx, b_idx, &params, interrupt)?;
    Ok(ExitCode::SUCCESS)
}

// ---------------------------------------------------------------------------
// gate
// ---------------------------------------------------------------------------

fn cmd_gate(args: &[String]) -> Result<ExitCode> {
    let parsed = ParsedArgs::parse(
        args,
        &[
            "--a",
            "--b",
            "--control-b",
            "--minutes",
            "--seconds",
            "--control-minutes",
            "--control-seconds",
            "--tone-a",
            "--tone-b",
            "--buffer-ms",
            "--report-dir",
            "--label",
        ],
        &["--auto"],
    )?;
    let auto = parsed.has("--auto");
    let report_dir = parsed
        .get("--report-dir")
        .map(PathBuf::from)
        .unwrap_or_else(default_report_dir);
    let ts = timestamp_slug();
    let label = parsed.get("--label").map(|s| s.to_string());

    let bt_duration = parsed
        .f64("--seconds")?
        .or(parsed.f64("--minutes")?.map(|m| m * 60.0))
        .unwrap_or(DEFAULT_DURATION_S);
    let control_duration = parsed
        .f64("--control-seconds")?
        .or(parsed.f64("--control-minutes")?.map(|m| m * 60.0))
        .unwrap_or(bt_duration);
    if bt_duration < 1.0 || control_duration < 1.0 {
        return Err(anyhow!("durations must be at least 1 second"));
    }
    let tone_a =
        tone::parse_frequency(parsed.get("--tone-a").unwrap_or("440")).map_err(|e| anyhow!(e))?;
    let tone_b =
        tone::parse_frequency(parsed.get("--tone-b").unwrap_or("660")).map_err(|e| anyhow!(e))?;
    let buffer_ms = parsed.f64("--buffer-ms")?.unwrap_or(DEFAULT_BUFFER_MS);

    let (snap, env) = collect_snapshot_and_env()?;
    println!("{}", render_environment(&env));
    println!();
    println!("{}", render_endpoint_table(&snap));

    // --- Choose the two-Bluetooth pair -----------------------------------
    let bt_pair: Option<(usize, usize)> = if parsed.get("--a").is_some()
        || parsed.get("--b").is_some()
    {
        match (parsed.get("--a"), parsed.get("--b")) {
            (Some(a), Some(b)) => Some((resolve_selector(&snap, a)?, resolve_selector(&snap, b)?)),
            _ => {
                return Err(anyhow!(
                    "when overriding the gate pair, pass both --a and --b"
                ))
            }
        }
    } else {
        let bt = active_bt_stereo(&snap);
        if bt.len() >= 2 {
            if bt.len() > 2 {
                println!(
                    "NOTE: {} active Bluetooth Stereo endpoints found; using the first two. Use --a/--b to pick different ones.",
                    bt.len()
                );
            }
            Some((bt[0].index, bt[1].index))
        } else {
            None
        }
    };

    let Some((a_idx, b_idx)) = bt_pair else {
        let mut text = String::new();
        text.push_str("DUOSOUND MILESTONE 0A GATE - BLOCKED (NOT RUN)\n");
        text.push_str("============================================================\n");
        text.push_str(&format!(
            "Generated: {}\n",
            chrono::Local::now().to_rfc3339()
        ));
        text.push_str("Gate outcome: UNVERIFIED - cannot run the two-Bluetooth experiment yet.\n");
        text.push_str(&format!(
            "Reason: {} active Bluetooth Stereo (A2DP) render endpoint(s) found; two are required.\n\n",
            snap.counts.active_bluetooth_stereo
        ));
        text.push_str("What to do:\n  1. Connect/pair both sets of earbuds (Windows Settings > Bluetooth & devices).\n  2. Open Settings > System > Sound > All sound devices and make sure BOTH earbuds appear as active output devices (Stereo / Headphones, not only Hands-Free).\n  3. Run `duosound-spike list` to confirm two active endpoints with bus Bluetooth and profile Stereo.\n  4. Run `duosound-spike gate` (interactive, no --auto) and paste back the generated reports.\n\n");
        text.push_str(&render_environment(&env));
        text.push('\n');
        text.push_str(&render_endpoint_table(&snap));
        let path = write_text_file(&report_dir, &format!("gate-blocked-{ts}.txt"), &text)?;
        println!("\nGATE BLOCKED: only {} active Bluetooth Stereo (A2DP) render endpoint(s) found; two are required.", snap.counts.active_bluetooth_stereo);
        let bt_any: Vec<&AudioDevice> =
            snap.endpoints.iter().filter(|e| e.is_bluetooth()).collect();
        if bt_any.is_empty() {
            println!("No Bluetooth render endpoints exist at all (nothing paired/installed).");
        } else {
            println!("Bluetooth render endpoints currently known to Windows (any state):");
            for e in bt_any {
                println!("  {}", describe_endpoint(e));
            }
            println!("Only endpoints in state Active can be opened. Connect the earbuds so two Stereo endpoints become Active.");
        }
        println!("Blocked report written: {}", path.display());
        return Ok(ExitCode::from(2));
    };

    let interrupt = Arc::new(AtomicBool::new(false));
    let intr = Arc::clone(&interrupt);
    let _ = ctrlc::set_handler(move || {
        intr.store(true, Ordering::Relaxed);
    });

    let mut summary = String::new();
    summary.push_str("DUOSOUND MILESTONE 0A GATE SUMMARY\n");
    summary.push_str("============================================================\n");
    summary.push_str(&format!(
        "Generated: {}\n",
        chrono::Local::now().to_rfc3339()
    ));
    summary.push_str(&format!(
        "OS: {} {} (build {}) | adapters: {}\n",
        env.os.product_name,
        env.os.display_version,
        env.os.build_full,
        env.bluetooth_adapters
            .iter()
            .map(|a| format!(
                "{} [driver {}]",
                a.friendly_name,
                a.driver_version.as_deref().unwrap_or("unknown")
            ))
            .collect::<Vec<_>>()
            .join("; ")
    ));
    summary.push_str(&format!(
        "Human observations: {}\n\n",
        if auto {
            "SKIPPED (--auto) - audible result stays UNVERIFIED"
        } else {
            "interactive prompt after each run"
        }
    ));

    // --- Experiment 1: two Bluetooth endpoints ---------------------------
    let params_bt = ExperimentParams {
        duration_s: bt_duration,
        distinct_phase_s: bt_duration / 2.0,
        tone_a,
        tone_b,
        buffer_ms,
        auto,
        report_dir: report_dir.clone(),
        label: label.clone(),
    };
    let (bt_report, bt_txt, bt_json) = execute_experiment(
        &snap,
        &env,
        a_idx,
        b_idx,
        &params_bt,
        Arc::clone(&interrupt),
    )?;

    let render_experiment_summary = |r: &crate::report::ExperimentReport| -> String {
        format!(
            "Output A: {}\nOutput B: {}\nResult: {}\nStability (tool-observed): {}\nAudibility (human observer): {}\nRun: {:.1} s of {:.1} s planned (stop: {}); planned duration met: {}; 10-minute endurance criterion met: {}; phase 2 played: {}\nSuggested gate: {}\nReason: {}\n",
            describe_endpoint(&r.output_a),
            describe_endpoint(&r.output_b),
            r.assessment.simultaneous_streams_claim,
            r.assessment.stability_claim,
            r.assessment.audibility_claim,
            r.run.actual_duration_s,
            r.run.planned_duration_s,
            r.run.stop_reason,
            if r.assessment.planned_duration_met { "yes" } else { "no" },
            if r.assessment.endurance_10min_met { "yes" } else { "no" },
            if r.assessment.phase_2_played { "yes" } else { "no" },
            r.assessment.suggested_gate,
            r.assessment.suggested_gate_reason
        )
    };

    summary.push_str("EXPERIMENT 1 - TWO BLUETOOTH ENDPOINTS\n------------------------------------------------------------\n");
    summary.push_str(&render_experiment_summary(&bt_report));
    summary.push_str(&format!(
        "Report: {}\n         {}\n\n",
        bt_txt.display(),
        bt_json.display()
    ));

    // --- Experiment 2: control (one Bluetooth + one non-Bluetooth) --------
    let control_idx: Option<usize> = if let Some(sel) = parsed.get("--control-b") {
        Some(resolve_selector(&snap, sel)?)
    } else {
        pick_control_non_bluetooth(&snap)
            .filter(|e| e.id != bt_report.output_a.id && e.id != bt_report.output_b.id)
            .map(|e| e.index)
    };

    match control_idx {
        Some(c_idx) => {
            let c = find_device(&snap, c_idx)
                .cloned()
                .ok_or_else(|| anyhow!("control endpoint not found"))?;
            if c.is_bluetooth() {
                println!("WARNING: --control-b selected a Bluetooth endpoint; this is not a valid control experiment.");
            }
            // Pair: first Bluetooth endpoint from experiment 1 + the non-Bluetooth endpoint.
            let params_ctrl = ExperimentParams {
                duration_s: control_duration,
                distinct_phase_s: control_duration / 2.0,
                tone_a,
                tone_b,
                buffer_ms,
                auto,
                report_dir: report_dir.clone(),
                label: label.clone(),
            };
            let (ctrl_report, ctrl_txt, ctrl_json) = execute_experiment(
                &snap,
                &env,
                bt_report.output_a.index,
                c_idx,
                &params_ctrl,
                Arc::clone(&interrupt),
            )?;
            summary.push_str("EXPERIMENT 2 - CONTROL: ONE BLUETOOTH + ONE NON-BLUETOOTH\n------------------------------------------------------------\n");
            summary.push_str(&render_experiment_summary(&ctrl_report));
            summary.push_str(&format!(
                "Report: {}\n         {}\n\n",
                ctrl_txt.display(),
                ctrl_json.display()
            ));
            summary.push_str(
                "INTERPRETATION GUIDE\n- Two-Bluetooth stable + control stable: the spike code path works; any two-Bluetooth failure points to the Bluetooth stack/radio.\n- Two-Bluetooth stable + control unstable: investigate the non-Bluetooth endpoint or code.\n- Two-Bluetooth unstable/failed + control stable: limitation in Bluetooth (adapter/driver/radio); the documented gate outcome should follow the two-Bluetooth result.\n- Both unstable: suspect the spike or the machine's audio stack.\n",
            );
        }
        None => {
            println!("\nNo active non-Bluetooth render endpoint is available for the control experiment; skipping it.");
            summary.push_str("EXPERIMENT 2 - CONTROL: SKIPPED (no active non-Bluetooth render endpoint available)\n\n");
        }
    }

    summary.push_str(
        "\nWHAT TO PASTE BACK\nPaste this summary and the text report(s) listed above (the .json files are optional for review).\n",
    );
    let summary_path = write_text_file(&report_dir, &format!("gate-summary-{ts}.txt"), &summary)?;
    println!("\n============================================================");
    println!("{}", summary);
    println!("============================================================");
    println!("Summary file: {}", summary_path.display());
    Ok(ExitCode::SUCCESS)
}

// ---------------------------------------------------------------------------
// selftest
// ---------------------------------------------------------------------------

fn cmd_selftest() -> Result<ExitCode> {
    use crate::tone::{ToneGen, FRAME_BYTES, SAMPLE_RATE};

    println!("duosound-spike selftest (AUTOMATED - no audio hardware involved)");
    let mut failures = 0usize;

    // 1. Tone frequency accuracy (zero-crossing count over one second).
    for freq in [440.0_f64, 660.0] {
        let mut gen = ToneGen::new(freq, 0.2, 1);
        let frames = SAMPLE_RATE as usize;
        let mut buf = vec![0u8; frames * FRAME_BYTES];
        gen.fill(frames, &mut buf);
        let left: Vec<f32> = buf
            .chunks_exact(FRAME_BYTES)
            .map(|f| f32::from_le_bytes([f[0], f[1], f[2], f[3]]))
            .collect();
        let mut crossings = 0i64;
        for w in left.windows(2) {
            if w[0] <= 0.0 && w[1] > 0.0 {
                crossings += 1;
            }
        }
        let ok = (crossings as i64 - freq as i64).abs() <= 1;
        println!(
            "  [{}] tone {:.0} Hz: {crossings} zero crossings in 1 s (expected ~{:.0})",
            if ok { "PASS" } else { "FAIL" },
            freq,
            freq
        );
        if !ok {
            failures += 1;
        }
    }

    // 2. Canonical frame layout: 8 bytes per stereo f32 frame, L == R.
    let mut gen = ToneGen::new(440.0, 0.2, 1);
    let mut buf = vec![0u8; 64 * FRAME_BYTES];
    gen.fill(64, &mut buf);
    let stereo_ok = buf.chunks_exact(FRAME_BYTES).all(|f| f[0..4] == f[4..8]);
    println!(
        "  [{}] canonical layout: {} bytes/frame, left == right",
        if stereo_ok { "PASS" } else { "FAIL" },
        FRAME_BYTES
    );
    if !stereo_ok {
        failures += 1;
    }

    // 3. Format constants.
    let fmt_ok = SAMPLE_RATE == 48_000 && FRAME_BYTES == 8;
    println!(
        "  [{}] canonical format constants: {} Hz, {} channels, f32 interleaved",
        if fmt_ok { "PASS" } else { "FAIL" },
        SAMPLE_RATE,
        crate::tone::CHANNELS
    );
    if !fmt_ok {
        failures += 1;
    }

    // 4. Bus classification (properties only, never names).
    let cls_ok = classify_bus("BTHENUM") == BusType::Bluetooth
        && classify_bus("BTHHFENUM") == BusType::Bluetooth
        && classify_bus("BTHLEENUM") == BusType::BluetoothLe
        && classify_bus("HDAUDIO") == BusType::Wired
        && classify_bus("ROOT") == BusType::Virtual;
    println!(
        "  [{}] endpoint bus classification by enumerator property",
        if cls_ok { "PASS" } else { "FAIL" }
    );
    if !cls_ok {
        failures += 1;
    }

    // 5. State parsing ignores upper flag bits.
    let state_ok = endpoints::parse_state(0x1) == EndpointState::Active
        && endpoints::parse_state(0x22000004) == EndpointState::NotPresent;
    println!(
        "  [{}] endpoint state parsing masks upper bits",
        if state_ok { "PASS" } else { "FAIL" }
    );
    if !state_ok {
        failures += 1;
    }

    if failures == 0 {
        println!("selftest PASSED [AUTOMATED]. This says nothing about real audio playback; run `duosound-spike gate` for hardware evidence.");
        Ok(ExitCode::SUCCESS)
    } else {
        println!("selftest FAILED: {failures} check(s) failed.");
        Ok(ExitCode::from(1))
    }
}
