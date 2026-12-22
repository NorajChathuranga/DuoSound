//! Report models, human-observation prompts, assessment and text/JSON output.

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

use crate::endpoints::{AudioDevice, EndpointSnapshot};
use crate::engine::{RunOutcome, StreamStats};
use crate::env::EnvironmentInfo;

pub const SCHEMA_VERSION: &str = "1.0";

// ---------------------------------------------------------------------------
// Human observations
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct QaPair {
    pub question: String,
    pub answer: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct HumanObservations {
    pub collected: bool,
    pub mode: String,
    pub collected_at: Option<String>,
    /// "yes" | "no" | "unsure"
    pub a_audible_distinct_tone: Option<String>,
    pub b_audible_distinct_tone: Option<String>,
    /// "yes" | "no" | "unsure"
    pub both_audible_same_tone: Option<String>,
    /// "none" | "occasional" | "frequent" | "constant" | "unsure"
    pub stutter_a: Option<String>,
    pub stutter_b: Option<String>,
    /// "none" | "occasional" | "frequent" | "constant" | "unsure"
    pub dropouts_a: Option<String>,
    pub dropouts_b: Option<String>,
    /// "in_sync" | "a_ahead" | "b_ahead" | "unsure"
    pub relative_sync: Option<String>,
    /// "stereo" | "hands_free" | "unsure" | free text
    pub profile_observed_a: Option<String>,
    pub profile_observed_b: Option<String>,
    /// "yes" | "no" | "unsure"
    pub both_playback_simultaneously: Option<String>,
    pub other_notes: String,
    pub raw: Vec<QaPair>,
}

impl HumanObservations {
    pub fn skipped(reason: &str) -> Self {
        Self {
            collected: false,
            mode: format!("not_collected: {reason}"),
            ..Default::default()
        }
    }
}

fn prompt_choice(question: &str, choices: &[&str]) -> Option<String> {
    loop {
        print!("{question}\n  [{}]: ", choices.join(" / "));
        let _ = io::stdout().flush();
        let mut line = String::new();
        match io::stdin().read_line(&mut line) {
            Ok(0) | Err(_) => {
                println!();
                return None; // EOF: caller stops prompting.
            }
            Ok(_) => {}
        }
        let ans = line.trim().to_ascii_lowercase();
        if ans.is_empty() {
            continue;
        }
        if let Some(exact) = choices.iter().find(|c| **c == ans) {
            return Some((*exact).to_string());
        }
        // Allow unambiguous prefixes (e.g. "y" -> "yes", "occ" -> "occasional").
        if ans.len() >= 2 {
            let matches: Vec<&&str> = choices.iter().filter(|c| c.starts_with(&ans)).collect();
            if matches.len() == 1 {
                return Some((*matches[0]).to_string());
            }
        }
        println!("  Please answer with one of: {}", choices.join(", "));
    }
}

fn prompt_free_text(question: &str) -> Option<String> {
    print!("{question}\n  > ");
    let _ = io::stdout().flush();
    let mut line = String::new();
    match io::stdin().read_line(&mut line) {
        Ok(0) | Err(_) => {
            println!();
            None
        }
        Ok(_) => Some(line.trim().to_string()),
    }
}

/// Interactively ask the human observer the required questions. Questions about
/// phase 2 (same tone on both) and relative sync are only asked when phase 2
/// actually played. If stdin ends early (EOF), the remaining answers stay
/// `None` and `collected` is false unless the key questions were answered.
pub fn collect_human_observations(
    a_label: &str,
    b_label: &str,
    tone_a: f64,
    tone_b: f64,
    auto: bool,
    run: &RunOutcome,
) -> HumanObservations {
    if auto {
        return HumanObservations::skipped("--auto flag: non-interactive run");
    }
    let p2 = phase_2_played(run);
    println!();
    println!("============================================================");
    println!(" HUMAN OBSERVATION PROMPT");
    println!("============================================================");
    println!("Output A: {a_label}");
    println!("Output B: {b_label}");
    println!(
        "Run lasted {:.1} s of {:.1} s planned (stop: {}).",
        run.actual_duration_s, run.planned_duration_s, run.stop_reason
    );
    if p2 {
        println!("Phase 1 played {tone_a:.0} Hz on A and {tone_b:.0} Hz on B; phase 2 played {tone_a:.0} Hz on both.");
    } else {
        println!("Phase 1 played {tone_a:.0} Hz on A and {tone_b:.0} Hz on B.");
        println!("Phase 2 (same tone on both) did NOT play because the run ended first; questions about it are skipped.");
    }
    println!("Answer for what you actually heard. Enter 'u' for unsure at any question.");
    println!();

    let mut obs = HumanObservations {
        collected: false,
        mode: "interactive".into(),
        collected_at: Some(chrono::Local::now().to_rfc3339()),
        ..Default::default()
    };
    let mut raw: Vec<QaPair> = Vec::new();
    let mut eof = false;

    macro_rules! ask {
        ($field:ident, $question:expr, $choices:expr) => {
            if !eof {
                let q = $question.to_string();
                match prompt_choice(&q, $choices) {
                    Some(ans) => {
                        raw.push(QaPair {
                            question: q,
                            answer: ans.clone(),
                        });
                        obs.$field = Some(ans);
                    }
                    None => eof = true,
                }
            }
        };
    }

    ask!(
        a_audible_distinct_tone,
        &format!(
            "1. Phase 1: was the {tone_a:.0} Hz tone clearly audible in output A ({a_label})?"
        ),
        &["yes", "no", "unsure"]
    );
    ask!(
        b_audible_distinct_tone,
        &format!(
            "2. Phase 1: was the {tone_b:.0} Hz tone clearly audible in output B ({b_label})?"
        ),
        &["yes", "no", "unsure"]
    );
    if p2 {
        ask!(
            both_audible_same_tone,
            &format!(
                "3. Phase 2: could you hear the {tone_a:.0} Hz tone in BOTH outputs at the same time?"
            ),
            &["yes", "no", "unsure"]
        );
        ask!(
            both_playback_simultaneously,
            "4. Overall: did both outputs appear to play simultaneously for the whole test (not one after the other)?",
            &["yes", "no", "unsure"]
        );
    } else {
        ask!(
            both_playback_simultaneously,
            "4. Overall: during phase 1, were the two tones audible at the same time (not one after the other)?",
            &["yes", "no", "unsure"]
        );
    }
    ask!(
        stutter_a,
        &format!("5. Did output A ({a_label}) stutter, crackle or glitch?"),
        &["none", "occasional", "frequent", "constant", "unsure"]
    );
    ask!(
        stutter_b,
        &format!("6. Did output B ({b_label}) stutter, crackle or glitch?"),
        &["none", "occasional", "frequent", "constant", "unsure"]
    );
    ask!(
        dropouts_a,
        &format!("7. Did output A ({a_label}) have audible dropouts (brief silences)?"),
        &["none", "occasional", "frequent", "constant", "unsure"]
    );
    ask!(
        dropouts_b,
        &format!("8. Did output B ({b_label}) have audible dropouts (brief silences)?"),
        &["none", "occasional", "frequent", "constant", "unsure"]
    );
    if p2 {
        ask!(
            relative_sync,
            "9. Phase 2: did the two outputs sound roughly in sync? (in_sync / a_ahead / b_ahead / unsure)",
            &["in_sync", "a_ahead", "b_ahead", "unsure"]
        );
    }
    ask!(
        profile_observed_a,
        &format!("10. Which Bluetooth profile did output A ({a_label}) appear to use in Windows Sound settings?"),
        &["stereo", "hands_free", "unsure"]
    );
    ask!(
        profile_observed_b,
        &format!("11. Which Bluetooth profile did output B ({b_label}) appear to use in Windows Sound settings?"),
        &["stereo", "hands_free", "unsure"]
    );
    if !eof {
        if let Some(text) =
            prompt_free_text("12. Any other observations? (optional; press Enter to skip)")
        {
            obs.other_notes = text;
        }
    }

    obs.raw = raw;
    // "Collected" only when the key audibility questions for the phases that
    // actually played were answered.
    obs.collected = obs.a_audible_distinct_tone.is_some()
        && obs.b_audible_distinct_tone.is_some()
        && if p2 {
            obs.both_audible_same_tone.is_some()
        } else {
            obs.both_playback_simultaneously.is_some()
        };
    if eof && !obs.collected {
        obs.mode = "interactive_incomplete_eof".into();
    }
    obs
}

// ---------------------------------------------------------------------------
// Assessment
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Assessment {
    pub experiment_type: String,
    pub both_streams_started: bool,
    pub technical_stable: Option<bool>,
    pub technical_evidence_label: String,
    pub audible_evidence_label: String,
    /// Headline: simultaneous playback + stability during the run + audibility,
    /// with duration/phase-2 caveats spelled out.
    pub simultaneous_streams_claim: String,
    /// Tool-observed stability only (counters + device loss).
    pub stability_claim: String,
    /// Human listening result only.
    pub audibility_claim: String,
    /// True when the run reached its planned duration (`duration_elapsed`).
    pub planned_duration_met: bool,
    /// True when the run completed and lasted at least 600 s (Milestone 0A).
    pub endurance_10min_met: bool,
    /// True when the same-tone phase (phase 2) actually played.
    pub phase_2_played: bool,
    pub suggested_gate: String,
    pub suggested_gate_reason: String,
    pub warnings: Vec<String>,
    pub notes: Vec<String>,
}

fn bad(level: &Option<String>) -> bool {
    matches!(level.as_deref(), Some("frequent") | Some("constant"))
}

fn any_bad(level: &Option<String>) -> bool {
    matches!(
        level.as_deref(),
        Some("occasional") | Some("frequent") | Some("constant")
    )
}

fn stream_hard_failures(s: &StreamStats) -> u64 {
    s.underruns + s.event_timeouts + s.write_errors + s.wait_errors + u64::from(s.device_lost)
}

fn hard_failure_breakdown(s: &StreamStats) -> String {
    let mut parts: Vec<String> = Vec::new();
    if s.underruns > 0 {
        parts.push(format!("{} underrun(s)", s.underruns));
    }
    if s.event_timeouts > 0 {
        parts.push(format!("{} event timeout(s)", s.event_timeouts));
    }
    if s.write_errors > 0 {
        parts.push(format!("{} write error(s)", s.write_errors));
    }
    if s.wait_errors > 0 {
        parts.push(format!("{} wait error(s)", s.wait_errors));
    }
    if s.device_lost {
        parts.push("device lost".to_string());
    }
    if parts.is_empty() {
        "none".to_string()
    } else {
        parts.join(", ")
    }
}

/// True when the same-tone phase was actually recorded in the run outcome.
pub fn phase_2_played(run: &RunOutcome) -> bool {
    run.phases
        .iter()
        .any(|p| p.name == "phase_2_same_tone" && p.duration_s > 0.0)
}

pub fn assess(
    experiment_type: &str,
    run: &RunOutcome,
    obs: &HumanObservations,
    warnings_in: Vec<String>,
) -> Assessment {
    let mut warnings = warnings_in;
    let mut notes = Vec::new();
    let a = run.streams.first();
    let b = run.streams.get(1);
    let both_ok = a.map(|s| s.ok).unwrap_or(false) && b.map(|s| s.ok).unwrap_or(false);
    let hard: u64 = run.streams.iter().map(stream_hard_failures).sum();
    let late: u64 = run.streams.iter().map(|s| s.late_events).sum();
    let coalesced: u64 = run.streams.iter().map(|s| s.coalesced_wakeups).sum();
    let planned = run.planned_duration_s;
    let actual = run.actual_duration_s;
    let p2 = phase_2_played(run);
    let planned_duration_met = run.stop_reason == "duration_elapsed" && actual + 1.0 >= planned;
    let endurance_10min_met = planned_duration_met && actual >= 600.0 - 1.0;

    for s in &run.streams {
        if !s.ok {
            notes.push(format!(
                "Stream {} ({}) did not start: {}",
                s.role,
                s.endpoint_name,
                s.init_error
                    .clone()
                    .unwrap_or_else(|| "unknown error".into())
            ));
        }
        if s.ok {
            let deficit = actual - s.seconds_rendered;
            if deficit > 0.75 {
                notes.push(format!(
                    "Stream {} rendered {:.2} s of audio in a {:.2} s run ({:.2} s short of real time).",
                    s.role, s.seconds_rendered, actual, deficit
                ));
            }
        }
        if !s.mmcss_registered {
            warnings.push(format!(
                "Stream {}: MMCSS registration failed ({}); playback continued without it.",
                s.role,
                s.mmcss_error.clone().unwrap_or_default()
            ));
        }
        if s.device_lost {
            notes.push(format!(
                "Stream {} -> [{}] {}: device lost - the endpoint left the Active state during the run (device-side disconnect, removal or sleep).",
                s.role, s.endpoint_index, s.endpoint_name
            ));
        }
    }
    if late > 0 {
        warnings.push(format!(
            "{late} render-event gap(s) longer than 25 ms were observed (coalesced wakeups: {coalesced}). This can indicate scheduling pressure; correlate with the human stutter/dropout report."
        ));
    }
    if both_ok && !planned_duration_met {
        notes.push(format!(
            "Run ended after {:.1} s of {:.1} s planned (stop reason: {}); the planned duration was not completed.",
            actual, planned, run.stop_reason
        ));
    }
    if both_ok && !endurance_10min_met {
        notes.push(format!(
            "Endurance criterion NOT met: the Milestone 0 gate requires at least 600 s (10 min) of continuous two-output playback; this run lasted {:.1} s{}. The run can still show that both streams work together, but it cannot establish 10-minute stability.",
            actual,
            if planned_duration_met {
                " (planned duration was shorter than 10 minutes)"
            } else {
                " and ended early"
            }
        ));
    }
    if both_ok && !p2 {
        notes.push("Phase 2 (same tone on both outputs) did not play before the run ended; same-tone audibility and relative-sync questions were not tested by this run.".into());
    }
    if run.stop_reason == "interrupted_by_user" {
        notes.push(
            "The run was stopped by the operator (Ctrl+C) before the planned duration.".into(),
        );
    }
    if run.stop_reason == "stream_ended_early" {
        notes.push("At least one stream thread ended before the planned duration (e.g. device removal or wait error).".into());
    }

    let technical_stable = if both_ok { Some(hard == 0) } else { None };

    let failures_desc = run
        .streams
        .iter()
        .filter(|s| stream_hard_failures(s) > 0)
        .map(|s| {
            format!(
                "stream {} ({}): {}",
                s.role,
                s.endpoint_name,
                hard_failure_breakdown(s)
            )
        })
        .collect::<Vec<_>>()
        .join("; ");

    let a_yes = obs.a_audible_distinct_tone.as_deref() == Some("yes");
    let b_yes = obs.b_audible_distinct_tone.as_deref() == Some("yes");
    let same_yes = obs.both_audible_same_tone.as_deref() == Some("yes");
    let together_yes = obs.both_playback_simultaneously.as_deref() == Some("yes");
    let audible_ok = obs.collected && a_yes && b_yes && together_yes && (!p2 || same_yes);
    let human_no = obs.collected
        && (obs.a_audible_distinct_tone.as_deref() == Some("no")
            || obs.b_audible_distinct_tone.as_deref() == Some("no")
            || (p2 && obs.both_audible_same_tone.as_deref() == Some("no"))
            || obs.both_playback_simultaneously.as_deref() == Some("no"));

    let audible_label = if obs.collected {
        if audible_ok {
            "VERIFIED-HW".to_string()
        } else {
            "VERIFIED-HW (observed negative/inconclusive: see human observations)".to_string()
        }
    } else {
        "UNVERIFIED".to_string()
    };

    let technical_label = if both_ok {
        "VERIFIED-HW".to_string()
    } else {
        "VERIFIED-HW (negative: see notes)".to_string()
    };

    let stability_claim = if !both_ok {
        "NOT ESTABLISHED - not both streams started.".to_string()
    } else if hard == 0 {
        format!(
            "STABLE during this run - 0 underruns, 0 event timeouts, 0 write/wait errors and 0 device loss over {:.1} s ({:.1} s rendered on A, {:.1} s on B). [VERIFIED-HW]",
            actual,
            a.map(|s| s.seconds_rendered).unwrap_or(0.0),
            b.map(|s| s.seconds_rendered).unwrap_or(0.0),
        )
    } else {
        format!("NOT STABLE - {hard} hard failure(s) recorded ({failures_desc}). [VERIFIED-HW]")
    };

    let audibility_claim = if !obs.collected {
        "UNVERIFIED - no human listening report was collected (--auto or prompt skipped)."
            .to_string()
    } else if audible_ok {
        if p2 {
            "Human confirmed: phase 1 tones audible in A and B, phase 2 same tone audible in both, both outputs played simultaneously. [VERIFIED-HW]".to_string()
        } else {
            "Human confirmed: phase 1 tones audible in A and B and both outputs played simultaneously (phase 2 same-tone did not play in this run). [VERIFIED-HW]".to_string()
        }
    } else {
        format!(
            "Human reported a negative or inconclusive result: phase 1 audible A={}, B={}; phase 2 both audible={}; simultaneous={}; stutter A={}, B={}; dropouts A={}, B={}. [VERIFIED-HW]",
            fmt_opt(&obs.a_audible_distinct_tone),
            fmt_opt(&obs.b_audible_distinct_tone),
            fmt_opt(&obs.both_audible_same_tone),
            fmt_opt(&obs.both_playback_simultaneously),
            fmt_opt(&obs.stutter_a),
            fmt_opt(&obs.stutter_b),
            fmt_opt(&obs.dropouts_a),
            fmt_opt(&obs.dropouts_b),
        )
    };

    let audible_short = if obs.collected {
        if audible_ok {
            if p2 {
                "and the human observer confirmed both outputs were audible at the same time"
            } else {
                "and the human observer confirmed both tones were audible at the same time in phase 1"
            }
        } else {
            "but the human observer did not confirm both outputs were audible together"
        }
    } else {
        "no human listening report was collected (audibility UNVERIFIED)"
    };
    let duration_tail = if !endurance_10min_met {
        format!(
            " Planned duration {:.1} s, actual {:.1} s (stop: {}); the >= 600 s endurance criterion is NOT met by this run.",
            planned, actual, run.stop_reason
        )
    } else {
        format!(
            " Planned/actual duration {:.1} s / {:.1} s (stop: {}).",
            planned, actual, run.stop_reason
        )
    };
    let p2_tail = if both_ok && !p2 {
        " Phase 2 (same tone on both) did not play."
    } else {
        ""
    };

    let claim = if !both_ok {
        format!(
            "NO / NOT BOTH - the pair did not run with both streams active (stop reason: {}). [tool-observed: {technical_label}]",
            run.stop_reason
        )
    } else if hard == 0 {
        format!(
            "{} - two independent shared-mode event-driven WASAPI render streams ran simultaneously for {:.1} s with 0 underruns, 0 event timeouts, 0 write/wait errors and 0 device loss, {}. [{technical_label} / {audible_label}]{p2_tail}{duration_tail}",
            if audible_ok {
                "YES"
            } else if obs.collected {
                "TECHNICAL YES, AUDIBLE NOT CONFIRMED"
            } else {
                "TECHNICAL YES, AUDIBLE UNVERIFIED"
            },
            actual,
            audible_short
        )
    } else {
        format!(
            "SIMULTANEOUS YES, NOT STABLE - both streams opened and rendered together for {:.1} s, but {hard} hard failure(s) were recorded ({failures_desc}); {}. [{technical_label} / {audible_label}]{p2_tail}{duration_tail}",
            actual, audible_short
        )
    };

    let sync_concern = matches!(
        obs.relative_sync.as_deref(),
        Some("unsure") | Some("a_ahead") | Some("b_ahead")
    );
    let unsure_audible = obs.a_audible_distinct_tone.as_deref() == Some("unsure")
        || obs.b_audible_distinct_tone.as_deref() == Some("unsure")
        || (p2 && obs.both_audible_same_tone.as_deref() == Some("unsure"))
        || obs.both_playback_simultaneously.as_deref() == Some("unsure");
    let occasional = any_bad(&obs.stutter_a)
        || any_bad(&obs.stutter_b)
        || any_bad(&obs.dropouts_a)
        || any_bad(&obs.dropouts_b);

    let (suggested_gate, reason) = if experiment_type == "two_bluetooth" {
        if !both_ok {
            (
                "PIVOT (suggested)".to_string(),
                "One or both Bluetooth streams failed to start or ended early. Review the init errors and device events before deciding; if the second stream is refused by the stack this is direct PIVOT evidence."
                    .to_string(),
            )
        } else if hard > 0 {
            let device_side = run.streams.iter().any(|s| s.device_lost);
            (
                "CONDITIONAL GO / PIVOT (suggested - review)".to_string(),
                format!(
                    "Both streams started but {hard} hard failure(s) were recorded: {failures_desc}. Not stable under the spike's criteria.{}",
                    if device_side {
                        " At least one failure is a device-side disconnect (the endpoint left the Active state), not a render underrun/timeout: check whether the earbud slept, was switched off or went out of range, then retest."
                    } else {
                        ""
                    }
                ),
            )
        } else if !obs.collected {
            (
                "PENDING_HUMAN_OBSERVATION".to_string(),
                "Both streams started and ran without tool-observed hard failures, but audibility/stutter can only be judged by a human. Run the interactive gate (not --auto) and listen.".to_string(),
            )
        } else if human_no {
            (
                "PIVOT (suggested)".to_string(),
                "The human observer reported that at least one output was not audible (or both did not play together) even though both streams ran technically. This points to a hardware/stack limitation or a routing/volume problem on the machine."
                    .to_string(),
            )
        } else if bad(&obs.stutter_a)
            || bad(&obs.stutter_b)
            || bad(&obs.dropouts_a)
            || bad(&obs.dropouts_b)
        {
            (
                "PIVOT (suggested)".to_string(),
                "Frequent or constant stutter/dropouts were reported by the human observer. Two simultaneous Bluetooth audio streams are not usable on this hardware as tested."
                    .to_string(),
            )
        } else if occasional || unsure_audible || sync_concern {
            let mut r = "Both outputs were audible together but the observer reported occasional stutter/dropouts, uncertainty, or sync concerns. Record the exact conditions and limitations before relying on this hardware.".to_string();
            if !endurance_10min_met {
                r.push_str(&format!(
                    " NOTE: this run lasted {:.1} s of {:.1} s planned; the >= 600 s endurance criterion is not yet met - complete the full interactive gate before relying on the outcome.",
                    actual, planned
                ));
            }
            ("CONDITIONAL GO (suggested)".to_string(), r)
        } else if !planned_duration_met || !endurance_10min_met {
            (
                "INCOMPLETE RUN - rerun for the full 10-minute gate (suggested - review)".to_string(),
                format!(
                    "No hard failures were recorded and the observer confirmed both outputs were audible together, but the run lasted {:.1} s of {:.1} s planned (stop reason: {}). The gate requires a continuous run of at least 600 s; rerun the interactive gate and let it complete without interruption.",
                    actual, planned, run.stop_reason
                ),
            )
        } else if !p2 {
            (
                "INCOMPLETE RUN - phase 2 did not play (suggested - review)".to_string(),
                "The same-tone phase never ran; rerun so both phases are exercised.".to_string(),
            )
        } else {
            (
                "GO (suggested)".to_string(),
                "Both streams ran for the full planned duration without tool-observed hard failures and the human observer confirmed both outputs were audible together with no stutter or dropouts. Confirm with the control experiment and record the tested adapter/driver.".to_string(),
            )
        }
    } else if experiment_type == "control_bluetooth_plus_non_bluetooth" {
        (
            "N/A - control experiment".to_string(),
            "Control experiment: if this pair is stable while the two-Bluetooth pair is not, the limitation is in the Bluetooth stack/radio rather than the spike code. If this pair is also unstable, investigate the code or the non-Bluetooth endpoint first."
                .to_string(),
        )
    } else {
        (
            "N/A - non-Bluetooth pair".to_string(),
            "This run did not involve two Bluetooth endpoints and cannot establish the Milestone 0 gate on its own.".to_string(),
        )
    };

    Assessment {
        experiment_type: experiment_type.to_string(),
        both_streams_started: both_ok,
        technical_stable,
        technical_evidence_label: technical_label,
        audible_evidence_label: audible_label,
        simultaneous_streams_claim: claim,
        stability_claim,
        audibility_claim,
        planned_duration_met,
        endurance_10min_met,
        phase_2_played: p2,
        suggested_gate,
        suggested_gate_reason: reason,
        warnings,
        notes,
    }
}

/// Infer the experiment type from the two selected endpoints' bus types.
pub fn experiment_type(a: &AudioDevice, b: &AudioDevice) -> &'static str {
    match (a.is_bluetooth(), b.is_bluetooth()) {
        (true, true) => "two_bluetooth",
        (true, false) | (false, true) => "control_bluetooth_plus_non_bluetooth",
        (false, false) => "two_non_bluetooth",
    }
}

/// Pre-flight warnings for a chosen pair.
pub fn pair_warnings(a: &AudioDevice, b: &AudioDevice) -> Vec<String> {
    let mut w = Vec::new();
    if a.id == b.id || a.index == b.index {
        w.push("A and B are the same endpoint; the test requires two distinct outputs.".into());
    }
    for ep in [a, b] {
        if !ep.is_available {
            w.push(format!(
                "Endpoint {} '{}' is not active (state {:?}); the stream is expected to fail to open.",
                ep.index, ep.name, ep.state
            ));
        }
        for ew in &ep.warnings {
            w.push(format!("Endpoint {} '{}': {ew}", ep.index, ep.name));
        }
        if ep.is_bluetooth() && ep.profile.is_none() {
            w.push(format!(
                "Endpoint {} '{}' is a Bluetooth endpoint whose profile could not be classified (enumerator '{}'); check whether it is an LE Audio endpoint before interpreting results.",
                ep.index, ep.name, ep.enumerator
            ));
        }
    }
    if a.is_bluetooth() && b.is_bluetooth() {
        let a_bt_addr = bt_address_hint(a);
        let b_bt_addr = bt_address_hint(b);
        if let (Some(x), Some(y)) = (&a_bt_addr, &b_bt_addr) {
            if x == y {
                w.push(format!(
                    "A and B look like two profiles (A2DP/HFP) of the SAME Bluetooth device (Bluetooth address {x}); this is not a true two-earbuds test."
                ));
            }
        }
        let same_container = match (&a.container_id, &b.container_id) {
            (Some(x), Some(y)) => {
                crate::endpoints::is_meaningful_container(x)
                    && crate::endpoints::is_meaningful_container(y)
                    && x == y
            }
            _ => false,
        };
        if same_container {
            w.push(
                "A and B share the same container ID; they may be the same physical device.".into(),
            );
        }
    }
    w
}

/// Extract the Bluetooth address embedded in the MMDevices container string
/// when present (diagnostic only; never used for device classification).
pub fn bt_address_hint(ep: &AudioDevice) -> Option<String> {
    let s = ep.mmdevices_container.as_deref()?;
    let tail = s.rsplit('&').next()?;
    let addr = tail.split('_').next()?;
    if addr.len() == 12 && addr.chars().all(|c| c.is_ascii_hexdigit()) {
        Some(addr.to_ascii_uppercase())
    } else {
        None
    }
}

// ---------------------------------------------------------------------------
// Report
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExperimentReport {
    pub schema_version: String,
    pub tool: String,
    pub generated_at: String,
    pub experiment_type: String,
    pub evidence_label_overall: String,
    pub environment: EnvironmentInfo,
    pub endpoints: EndpointSnapshot,
    pub output_a: AudioDevice,
    pub output_b: AudioDevice,
    pub run: RunOutcome,
    pub human_observations: HumanObservations,
    pub assessment: Assessment,
}

fn fmt_opt(v: &Option<String>) -> &str {
    v.as_deref().unwrap_or("(not answered)")
}

fn fmt_opt_bool(v: Option<bool>) -> &'static str {
    match v {
        Some(true) => "yes",
        Some(false) => "no",
        None => "unknown",
    }
}

pub fn render_environment(env: &EnvironmentInfo) -> String {
    let mut s = String::new();
    s.push_str("ENVIRONMENT (VERIFIED-HW, read-only probes)\n");
    s.push_str("------------------------------------------------------------\n");
    s.push_str(&format!(
        "OS: {} {} (build {}) | edition {}\n",
        env.os.product_name, env.os.display_version, env.os.build_full, env.os.edition_id
    ));
    s.push_str(&format!("OS note: {}\n", env.os.caption_note));
    s.push_str(&format!(
        "Machine: {} {} | CPU: {} ({} logical CPUs) | RAM: {} MB\n",
        env.machine_manufacturer,
        env.machine_model,
        env.cpu,
        env.logical_cpus.unwrap_or(0),
        env.total_ram_mb
    ));
    s.push_str(&format!(
        "Process: {} | spike {} | rustc {}\n",
        env.process_arch,
        env.spike_version,
        env.rustc_version.as_deref().unwrap_or("unknown")
    ));
    s.push_str("\nBLUETOOTH ADAPTERS (SetupAPI class Bluetooth, present devices)\n");
    if env.bluetooth_adapters.is_empty() {
        s.push_str("  (none found)\n");
    }
    for a in &env.bluetooth_adapters {
        s.push_str(&format!(
            "  - {} | desc: {} | instance: {}\n    driver: {} | version: {} | date: {} | provider: {} | service: {}\n",
            a.friendly_name,
            a.device_desc,
            a.instance_id,
            a.driver_desc.as_deref().unwrap_or("unknown"),
            a.driver_version.as_deref().unwrap_or("unknown"),
            a.driver_date.as_deref().unwrap_or("unknown"),
            a.driver_provider.as_deref().unwrap_or("unknown"),
            if a.service.is_empty() { "unknown" } else { &a.service },
        ));
    }
    let w = &env.bluetooth_winrt;
    s.push_str("\nWINDOWS BLUETOOTH API (WinRT BluetoothAdapter)\n");
    if w.available {
        s.push_str(&format!(
            "  Classic supported: {} | LE supported: {} | Central role: {} | Peripheral role: {} | LE advertisement offload: {} | Classic secure connections: {} | LE secure connections: {}\n",
            fmt_opt_bool(w.classic_supported),
            fmt_opt_bool(w.low_energy_supported),
            fmt_opt_bool(w.central_role_supported),
            fmt_opt_bool(w.peripheral_role_supported),
            fmt_opt_bool(w.advertisement_offload_supported),
            fmt_opt_bool(w.classic_secure_connections_supported),
            fmt_opt_bool(w.low_energy_secure_connections_supported),
        ));
    } else {
        s.push_str(&format!(
            "  adapter not available via WinRT: {}\n",
            w.error.as_deref().unwrap_or("unknown")
        ));
    }
    let l = &env.le_audio;
    s.push_str("\nLE AUDIO / PROFILE PROBE\n");
    s.push_str(&format!(
        "  BthLEEnum service present: {} ({})\n  BthA2dp service present: {} | BthHFAud: {} | BthHFEnum: {}\n  Bluetooth audio profile registry keys: [{}]\n  LE Audio registry key present: {}\n  Active render endpoints: BT LE {} | BT classic stereo {} | BT hands-free {}\n",
        l.bthleenum_service_present,
        l.bthleenum_image_path.as_deref().unwrap_or("n/a"),
        l.btha2dp_service_present,
        l.bthhfaud_service_present,
        l.bthhfenum_service_present,
        l.bluetooth_audio_profile_registry_keys.join(", "),
        l.le_audio_registry_key_present,
        l.active_btle_render_endpoints,
        l.active_bt_classic_stereo_endpoints,
        l.active_bt_hands_free_endpoints,
    ));
    for n in &l.notes {
        s.push_str(&format!("  note: {n}\n"));
    }
    for n in &env.notes {
        s.push_str(&format!("  note: {n}\n"));
    }
    s
}

pub fn render_endpoint_table(snap: &EndpointSnapshot) -> String {
    let mut s = String::new();
    s.push_str(&format!(
        "RENDER ENDPOINTS via MMDevice (VERIFIED-HW) - {} total, {} active, {} active BT stereo, {} active BT hands-free, {} active BT LE, {} active non-Bluetooth\n",
        snap.counts.total_render_endpoints,
        snap.counts.active,
        snap.counts.active_bluetooth_stereo,
        snap.counts.active_bluetooth_hands_free,
        snap.counts.active_bluetooth_le,
        snap.counts.active_non_bluetooth
    ));
    s.push_str("------------------------------------------------------------\n");
    for e in &snap.endpoints {
        let def = if e.is_default { " [DEFAULT]" } else { "" };
        let profile = match &e.profile {
            Some(p) => format!("{p:?}"),
            None => "-".to_string(),
        };
        s.push_str(&format!(
            "[{:>2}] {}{} | state: {:?} (raw 0x{:X}) | bus: {:?} | profile: {}\n     name: {}\n     enumerator: {} | form factor: {} ({}) | container: {}\n     id: {}\n",
            e.index,
            e.name,
            def,
            e.state,
            e.state_raw,
            e.bus,
            profile,
            e.name,
            if e.enumerator.is_empty() { "(none)" } else { &e.enumerator },
            e.form_factor,
            e.form_factor_name,
            e.container_id.as_deref().unwrap_or("(none)"),
            e.id,
        ));
        if let Some(addr) = bt_address_hint(e) {
            s.push_str(&format!(
                "     bt address (from container string): {addr}\n"
            ));
        }
        for w in &e.warnings {
            s.push_str(&format!("     warning: {w}\n"));
        }
    }
    s.push_str("\nDefaults:\n");
    s.push_str(&format!("  console:        {:?}\n", snap.defaults.console));
    s.push_str(&format!(
        "  multimedia:     {:?}\n",
        snap.defaults.multimedia
    ));
    s.push_str(&format!(
        "  communications: {:?}\n",
        snap.defaults.communications
    ));
    if !snap.container_groups.is_empty() {
        s.push_str("\nContainer ID groups (same container = likely same physical device):\n");
        for g in &snap.container_groups {
            s.push_str(&format!(
                "  {} -> endpoints {:?} ({})\n",
                g.container_id,
                g.endpoint_indices,
                g.device_names.join("; ")
            ));
        }
    }
    s
}

fn render_stream_stats(st: &StreamStats) -> String {
    let mut s = String::new();
    s.push_str(&format!(
        "Stream {} -> [{}] {} ({:?}, profile {:?})\n",
        st.role, st.endpoint_index, st.endpoint_name, st.bus, st.profile
    ));
    s.push_str(&format!("  endpoint id: {}\n", st.endpoint_id));
    s.push_str(&format!(
        "  started ok: {} | mmcss 'Pro Audio': {} | device lost: {}\n",
        st.ok, st.mmcss_registered, st.device_lost
    ));
    if let Some(e) = &st.init_error {
        s.push_str(&format!("  INIT ERROR: {e}\n"));
    }
    if let Some(e) = &st.mmcss_error {
        s.push_str(&format!("  MMCSS error: {e}\n"));
    }
    s.push_str(&format!(
        "  endpoint mix format: {}\n  requested: {} (autoconvert PCM + SRC default quality, event-driven shared)\n",
        st.mix_format.as_deref().unwrap_or("unknown"),
        st.requested_format
    ));
    s.push_str(&format!(
        "  buffer: {} frames ({:.1} ms; requested {:.1} ms) | device default period: {} ms | WASAPI stream latency: {} ms\n",
        st.buffer_frames,
        st.buffer_ms.unwrap_or(0.0),
        st.buffer_duration_requested_ms,
        st.device_default_period_ms.map(|v| format!("{v:.2}")).unwrap_or_else(|| "n/a".into()),
        st.stream_latency_ms.map(|v| format!("{v:.2}")).unwrap_or_else(|| "n/a".into()),
    ));
    s.push_str(&format!(
        "  frames written: {} ({:.2} s rendered; run lasted {:.2} s)\n",
        st.frames_written,
        st.seconds_rendered,
        st.run_seconds.max(0.0)
    ));
    s.push_str(&format!(
        "  underruns (buffer empty at wake): {} | event timeouts (>100 ms): {} | write errors: {} | wait errors: {}\n",
        st.underruns, st.event_timeouts, st.write_errors, st.wait_errors
    ));
    s.push_str(&format!(
        "  late events (>25 ms gap): {} | max gap: {} ms | coalesced wakeups (>half buffer free): {} | empty events: {}\n",
        st.late_events, st.max_gap_ms, st.coalesced_wakeups, st.empty_events
    ));
    s.push_str(&format!(
        "  padding (queued frames at wake): min {:?} | avg {} | max {:?} | avg {:.1} ms\n",
        st.padding_frames_min,
        st.padding_frames_avg
            .map(|v| format!("{v:.1}"))
            .unwrap_or_else(|| "n/a".into()),
        st.padding_frames_max,
        st.padding_ms_avg.unwrap_or(0.0)
    ));
    s.push_str(&format!(
        "  last error code: {}\n",
        st.last_error_code.as_deref().unwrap_or("none")
    ));
    s
}

pub fn render_report_text(r: &ExperimentReport) -> String {
    let mut s = String::new();
    s.push_str("DUOSOUND FEASIBILITY SPIKE REPORT (Milestone 0A)\n");
    s.push_str("============================================================\n");
    s.push_str(&format!("Generated: {}\n", r.generated_at));
    s.push_str(&format!("Tool: {} (schema {})\n", r.tool, r.schema_version));
    s.push_str(&format!("Experiment type: {}\n", r.experiment_type));
    s.push_str(&format!(
        "Overall evidence label (audible outcome): {}\n",
        r.evidence_label_overall
    ));
    s.push_str(&format!(
        "Technical stream evidence label (tool-observed counters): {}\n",
        r.assessment.technical_evidence_label
    ));
    s.push('\n');

    s.push_str("VERDICT\n------------------------------------------------------------\n");
    s.push_str(&format!(
        "Result: {}\n",
        r.assessment.simultaneous_streams_claim
    ));
    s.push_str(&format!(
        "Stability (tool-observed): {}\n",
        r.assessment.stability_claim
    ));
    s.push_str(&format!(
        "Audibility (human observer): {}\n",
        r.assessment.audibility_claim
    ));
    s.push_str(&format!(
        "Planned duration met: {} | 10-minute endurance criterion met: {} | phase 2 (same tone) played: {}\n",
        if r.assessment.planned_duration_met { "yes" } else { "no" },
        if r.assessment.endurance_10min_met { "yes" } else { "no" },
        if r.assessment.phase_2_played { "yes" } else { "no" },
    ));
    s.push_str(&format!("Stop reason: {}\n", r.run.stop_reason));
    s.push_str(&format!(
        "Suggested gate: {}\n  Reason: {}\n",
        r.assessment.suggested_gate, r.assessment.suggested_gate_reason
    ));
    s.push('\n');

    s.push_str(&render_environment(&r.environment));
    s.push('\n');
    s.push_str(&render_endpoint_table(&r.endpoints));
    s.push('\n');

    s.push_str("OUTPUTS TESTED\n------------------------------------------------------------\n");
    for ep in [&r.output_a, &r.output_b] {
        s.push_str(&format!(
            "[{}] {} | bus {:?} | profile {:?} | state {:?} | enumerator {} | form factor {} ({}) | container {}\n",
            ep.index,
            ep.name,
            ep.bus,
            ep.profile,
            ep.state,
            if ep.enumerator.is_empty() { "(none)" } else { &ep.enumerator },
            ep.form_factor,
            ep.form_factor_name,
            ep.container_id.as_deref().unwrap_or("(none)")
        ));
    }
    s.push('\n');

    s.push_str("RUN SUMMARY\n------------------------------------------------------------\n");
    s.push_str(&format!(
        "Started: {} | Ended: {}\nPlanned duration: {:.1} s | Actual: {:.1} s\n",
        r.run.run_started_at, r.run.run_ended_at, r.run.planned_duration_s, r.run.actual_duration_s
    ));
    for p in &r.run.phases {
        s.push_str(&format!(
            "  {}: {:.1} s - {:.1} s ({:.1} s) | A {:.0} Hz, B {:.0} Hz\n",
            p.name, p.elapsed_start_s, p.elapsed_end_s, p.duration_s, p.tone_a_hz, p.tone_b_hz
        ));
    }
    s.push_str("\nTimeline:\n");
    for t in &r.run.timeline {
        s.push_str(&format!("  +{:8.2} s  {}\n", t.elapsed_s, t.event));
    }
    s.push('\n');

    s.push_str(
        "PER-STREAM RESULTS\n------------------------------------------------------------\n",
    );
    for st in &r.run.streams {
        s.push_str(&render_stream_stats(st));
        s.push('\n');
    }

    s.push_str("DEVICE EVENTS (IMMNotificationClient + state polling)\n------------------------------------------------------------\n");
    if r.run.device_events.is_empty() {
        s.push_str("  none\n");
    } else {
        for e in &r.run.device_events {
            s.push_str(&format!(
                "  +{:8.2} s  {} | {} | related to target: {} | device: {}\n",
                e.elapsed_s,
                e.kind,
                e.detail,
                e.related_to_target,
                e.device_id.as_deref().unwrap_or("n/a")
            ));
        }
    }
    s.push('\n');

    s.push_str(
        "HUMAN OBSERVATIONS\n------------------------------------------------------------\n",
    );
    let o = &r.human_observations;
    if o.collected {
        s.push_str(&format!("Collected: yes ({})\n", o.mode));
    } else {
        s.push_str(&format!("Collected: NO ({})\n", o.mode));
    }
    s.push_str(&format!(
        "  Phase 1 audible in A: {}\n",
        fmt_opt(&o.a_audible_distinct_tone)
    ));
    s.push_str(&format!(
        "  Phase 1 audible in B: {}\n",
        fmt_opt(&o.b_audible_distinct_tone)
    ));
    let p2 = r.assessment.phase_2_played;
    let p2_field = |v: &Option<String>, what: &str| -> String {
        if p2 {
            fmt_opt(v).to_string()
        } else if let Some(ans) = v {
            format!("{ans} (note: phase 2 did not play in this run; answer refers to phase 1)")
        } else {
            format!("(not asked: {what})")
        }
    };
    s.push_str(&format!(
        "  Phase 2 audible in BOTH: {}\n",
        p2_field(&o.both_audible_same_tone, "phase 2 did not play")
    ));
    s.push_str(&format!(
        "  Both played simultaneously (overall): {}\n",
        fmt_opt(&o.both_playback_simultaneously)
    ));
    s.push_str(&format!(
        "  Stutter/glitch A: {} | B: {}\n",
        fmt_opt(&o.stutter_a),
        fmt_opt(&o.stutter_b)
    ));
    s.push_str(&format!(
        "  Dropouts A: {} | B: {}\n",
        fmt_opt(&o.dropouts_a),
        fmt_opt(&o.dropouts_b)
    ));
    s.push_str(&format!(
        "  Relative sync in phase 2: {}\n",
        p2_field(&o.relative_sync, "phase 2 did not play")
    ));
    s.push_str(&format!(
        "  Profile observed A: {} | B: {}\n",
        fmt_opt(&o.profile_observed_a),
        fmt_opt(&o.profile_observed_b)
    ));
    if !o.other_notes.is_empty() {
        s.push_str(&format!("  Other notes: {}\n", o.other_notes));
    }
    s.push('\n');

    s.push_str("ASSESSMENT NOTES & WARNINGS\n------------------------------------------------------------\n");
    if r.assessment.notes.is_empty() && r.assessment.warnings.is_empty() {
        s.push_str("  none\n");
    }
    for n in &r.assessment.notes {
        s.push_str(&format!("  note: {n}\n"));
    }
    for w in &r.assessment.warnings {
        s.push_str(&format!("  warning: {w}\n"));
    }
    s.push_str("\nEND OF REPORT\n");
    s
}

// ---------------------------------------------------------------------------
// File output
// ---------------------------------------------------------------------------

pub fn timestamp_slug() -> String {
    chrono::Local::now().format("%Y%m%d-%H%M%S").to_string()
}

pub fn ensure_dir(dir: &Path) -> Result<()> {
    fs::create_dir_all(dir).with_context(|| format!("creating report directory {}", dir.display()))
}

/// Write `<prefix>.json` and `<prefix>.txt` into `dir`. Returns both paths.
pub fn write_report_files(
    dir: &Path,
    prefix: &str,
    report: &ExperimentReport,
) -> Result<(PathBuf, PathBuf)> {
    ensure_dir(dir)?;
    let json_path = dir.join(format!("{prefix}.json"));
    let txt_path = dir.join(format!("{prefix}.txt"));
    let json = serde_json::to_string_pretty(report).context("serializing JSON report")?;
    fs::write(&json_path, json).with_context(|| format!("writing {}", json_path.display()))?;
    let text = render_report_text(report);
    fs::write(&txt_path, text).with_context(|| format!("writing {}", txt_path.display()))?;
    Ok((json_path, txt_path))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::{DeviceEventRecord, PhaseRecord, TimelineEvent};

    fn sample_stream(role: &str, ok: bool) -> StreamStats {
        StreamStats {
            role: role.into(),
            ok,
            started_at: if ok { Some("t".into()) } else { None },
            mmcss_registered: true,
            buffer_frames: 4800,
            buffer_ms: Some(100.0),
            seconds_rendered: 600.0,
            frames_written: 28_800_000,
            underruns: 0,
            ..Default::default()
        }
    }

    fn sample_run(a: StreamStats, b: StreamStats, stop_reason: &str) -> RunOutcome {
        let mut phases = vec![PhaseRecord {
            name: "phase_1_distinct_tones".into(),
            started_at: "s".into(),
            ended_at: "m".into(),
            elapsed_start_s: 0.0,
            elapsed_end_s: 300.0,
            duration_s: 300.0,
            tone_a_hz: 440.0,
            tone_b_hz: 660.0,
        }];
        if stop_reason == "duration_elapsed" {
            phases.push(PhaseRecord {
                name: "phase_2_same_tone".into(),
                started_at: "m".into(),
                ended_at: "e".into(),
                elapsed_start_s: 300.0,
                elapsed_end_s: 600.0,
                duration_s: 300.0,
                tone_a_hz: 440.0,
                tone_b_hz: 440.0,
            });
        }
        RunOutcome {
            run_started_at: "s".into(),
            run_ended_at: "e".into(),
            planned_duration_s: 600.0,
            actual_duration_s: 600.0,
            stop_reason: stop_reason.into(),
            phases,
            timeline: vec![TimelineEvent {
                at: "s".into(),
                elapsed_s: 0.0,
                event: "start".into(),
            }],
            device_events: vec![DeviceEventRecord {
                at: "s".into(),
                elapsed_s: 1.0,
                kind: "x".into(),
                device_id: None,
                related_to_target: false,
                detail: "d".into(),
            }],
            streams: vec![a, b],
        }
    }

    /// Truncate a sample run to `actual` seconds with the given stop reason,
    /// mirroring what the engine records when a run ends early (phase 2 is
    /// only present if it actually started before `actual`).
    fn shorten(run: &mut RunOutcome, actual: f64, stop_reason: &str) {
        run.actual_duration_s = actual;
        run.stop_reason = stop_reason.into();
        run.phases.retain(|p| p.elapsed_start_s < actual);
        for p in &mut run.phases {
            if p.elapsed_end_s > actual {
                p.elapsed_end_s = actual;
                p.duration_s = (actual - p.elapsed_start_s).max(0.0);
            }
        }
        for s in &mut run.streams {
            s.seconds_rendered = actual.min(s.seconds_rendered);
        }
    }

    fn human_yes() -> HumanObservations {
        HumanObservations {
            collected: true,
            mode: "interactive".into(),
            a_audible_distinct_tone: Some("yes".into()),
            b_audible_distinct_tone: Some("yes".into()),
            both_audible_same_tone: Some("yes".into()),
            both_playback_simultaneously: Some("yes".into()),
            stutter_a: Some("none".into()),
            stutter_b: Some("none".into()),
            dropouts_a: Some("none".into()),
            dropouts_b: Some("none".into()),
            relative_sync: Some("in_sync".into()),
            ..Default::default()
        }
    }

    #[test]
    fn two_bt_stable_with_human_yes_suggests_go() {
        let run = sample_run(
            sample_stream("A", true),
            sample_stream("B", true),
            "duration_elapsed",
        );
        let a = assess("two_bluetooth", &run, &human_yes(), vec![]);
        assert_eq!(a.technical_stable, Some(true));
        assert_eq!(a.audible_evidence_label, "VERIFIED-HW");
        assert!(a.suggested_gate.starts_with("GO"));
    }

    #[test]
    fn two_bt_stable_without_human_is_pending_and_unverified() {
        let run = sample_run(
            sample_stream("A", true),
            sample_stream("B", true),
            "duration_elapsed",
        );
        let a = assess(
            "two_bluetooth",
            &run,
            &HumanObservations::skipped("auto"),
            vec![],
        );
        assert_eq!(a.technical_stable, Some(true));
        assert_eq!(a.audible_evidence_label, "UNVERIFIED");
        assert_eq!(a.suggested_gate, "PENDING_HUMAN_OBSERVATION");
    }

    #[test]
    fn two_bt_with_underruns_is_not_stable() {
        let mut b = sample_stream("B", true);
        b.underruns = 3;
        let run = sample_run(sample_stream("A", true), b, "duration_elapsed");
        let a = assess("two_bluetooth", &run, &human_yes(), vec![]);
        assert_eq!(a.technical_stable, Some(false));
        assert!(a.suggested_gate.contains("PIVOT"));
    }

    #[test]
    fn two_bt_second_stream_refused_suggests_pivot() {
        let mut b = sample_stream("B", false);
        b.init_error = Some("initialize_client failed: 0x8889000A".into());
        let run = sample_run(sample_stream("A", true), b, "init_failed");
        let a = assess(
            "two_bluetooth",
            &run,
            &HumanObservations::skipped("auto"),
            vec![],
        );
        assert!(!a.both_streams_started);
        assert_eq!(a.technical_stable, None);
        assert!(a.suggested_gate.starts_with("PIVOT"));
        assert!(a.simultaneous_streams_claim.starts_with("NO"));
    }

    #[test]
    fn occasional_stutter_with_human_yes_is_conditional() {
        let run = sample_run(
            sample_stream("A", true),
            sample_stream("B", true),
            "duration_elapsed",
        );
        let mut h = human_yes();
        h.stutter_b = Some("occasional".into());
        let a = assess("two_bluetooth", &run, &h, vec![]);
        assert!(a.suggested_gate.starts_with("CONDITIONAL GO"));
    }

    #[test]
    fn control_experiment_is_not_a_gate() {
        let run = sample_run(
            sample_stream("A", true),
            sample_stream("B", true),
            "duration_elapsed",
        );
        let a = assess(
            "control_bluetooth_plus_non_bluetooth",
            &run,
            &human_yes(),
            vec![],
        );
        assert!(a.suggested_gate.starts_with("N/A"));
    }

    #[test]
    fn late_events_produce_warning() {
        let mut a_st = sample_stream("A", true);
        a_st.late_events = 4;
        let run = sample_run(a_st, sample_stream("B", true), "duration_elapsed");
        let a = assess("two_bluetooth", &run, &human_yes(), vec![]);
        assert!(a.warnings.iter().any(|w| w.contains("longer than 25 ms")));
        assert_eq!(a.technical_stable, Some(true));
    }

    /// Phase 1 only: the observer answers the phase-1 questions, phase 2 never
    /// played so same-tone/sync are `None`.
    fn human_phase1_yes() -> HumanObservations {
        HumanObservations {
            collected: true,
            mode: "interactive".into(),
            a_audible_distinct_tone: Some("yes".into()),
            b_audible_distinct_tone: Some("yes".into()),
            both_playback_simultaneously: Some("yes".into()),
            stutter_a: Some("none".into()),
            stutter_b: Some("none".into()),
            dropouts_a: Some("none".into()),
            dropouts_b: Some("none".into()),
            profile_observed_a: Some("stereo".into()),
            profile_observed_b: Some("stereo".into()),
            ..Default::default()
        }
    }

    #[test]
    fn short_clean_interrupted_run_is_incomplete_not_go() {
        let mut run = sample_run(
            sample_stream("A", true),
            sample_stream("B", true),
            "duration_elapsed",
        );
        shorten(&mut run, 52.1, "interrupted_by_user");
        let a = assess("two_bluetooth", &run, &human_phase1_yes(), vec![]);
        assert_eq!(a.technical_stable, Some(true));
        assert_eq!(a.audible_evidence_label, "VERIFIED-HW");
        assert!(!a.planned_duration_met);
        assert!(!a.endurance_10min_met);
        assert!(!a.phase_2_played);
        assert!(a.suggested_gate.starts_with("INCOMPLETE RUN"));
        assert!(!a.suggested_gate.starts_with("GO"));
        assert!(a
            .simultaneous_streams_claim
            .contains("endurance criterion is NOT met"));
        assert!(a
            .simultaneous_streams_claim
            .contains("Phase 2 (same tone on both) did not play"));
        assert!(a.notes.iter().any(|n| n.contains("600 s")));
        assert!(a
            .audibility_claim
            .contains("phase 2 same-tone did not play"));
    }

    #[test]
    fn device_lost_is_not_stable_and_never_claims_yes() {
        let mut b = sample_stream("B", true);
        b.device_lost = true;
        let mut run = sample_run(sample_stream("A", true), b, "stream_ended_early");
        shorten(&mut run, 31.0, "stream_ended_early");
        let a = assess("two_bluetooth", &run, &human_phase1_yes(), vec![]);
        assert_eq!(a.technical_stable, Some(false));
        assert!(a
            .simultaneous_streams_claim
            .starts_with("SIMULTANEOUS YES, NOT STABLE"));
        assert!(!a.simultaneous_streams_claim.starts_with("YES"));
        assert!(a.stability_claim.starts_with("NOT STABLE"));
        assert!(a.stability_claim.contains("device lost"));
        assert!(a.suggested_gate.contains("PIVOT"));
        assert!(a.notes.iter().any(|n| n.contains("device lost")));
        assert!(a.audible_evidence_label == "VERIFIED-HW");
    }

    #[test]
    fn short_run_with_occasional_stutter_is_conditional_with_duration_caveat() {
        let mut run = sample_run(
            sample_stream("A", true),
            sample_stream("B", true),
            "duration_elapsed",
        );
        shorten(&mut run, 52.1, "interrupted_by_user");
        let mut h = human_phase1_yes();
        h.stutter_a = Some("occasional".into());
        let a = assess("two_bluetooth", &run, &h, vec![]);
        assert!(a.suggested_gate.starts_with("CONDITIONAL GO"));
        assert!(a.suggested_gate_reason.contains("600 s"));
        assert!(!a.endurance_10min_met);
        assert!(a
            .simultaneous_streams_claim
            .contains("endurance criterion is NOT met"));
    }

    #[test]
    fn short_planned_clean_run_is_not_a_ten_minute_go() {
        let mut run = sample_run(
            sample_stream("A", true),
            sample_stream("B", true),
            "duration_elapsed",
        );
        run.planned_duration_s = 60.0;
        run.actual_duration_s = 60.0;
        run.phases = vec![
            PhaseRecord {
                name: "phase_1_distinct_tones".into(),
                started_at: "s".into(),
                ended_at: "m".into(),
                elapsed_start_s: 0.0,
                elapsed_end_s: 30.0,
                duration_s: 30.0,
                tone_a_hz: 440.0,
                tone_b_hz: 660.0,
            },
            PhaseRecord {
                name: "phase_2_same_tone".into(),
                started_at: "m".into(),
                ended_at: "e".into(),
                elapsed_start_s: 30.0,
                elapsed_end_s: 60.0,
                duration_s: 30.0,
                tone_a_hz: 440.0,
                tone_b_hz: 440.0,
            },
        ];
        for s in &mut run.streams {
            s.seconds_rendered = 60.0;
        }
        let a = assess("two_bluetooth", &run, &human_yes(), vec![]);
        assert!(a.planned_duration_met);
        assert!(!a.endurance_10min_met);
        assert!(a.phase_2_played);
        assert!(a.suggested_gate.starts_with("INCOMPLETE RUN"));
        assert!(!a.suggested_gate.starts_with("GO"));
    }

    #[test]
    fn go_requires_full_ten_minutes_and_phase_two() {
        let run = sample_run(
            sample_stream("A", true),
            sample_stream("B", true),
            "duration_elapsed",
        );
        let a = assess("two_bluetooth", &run, &human_yes(), vec![]);
        assert!(a.planned_duration_met);
        assert!(a.endurance_10min_met);
        assert!(a.phase_2_played);
        assert!(a.suggested_gate.starts_with("GO"));
    }
}
