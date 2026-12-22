//! Process snapshot helpers (ToolHelp32) used for process-loopback sources.
//!
//! These helpers never depend on audio APIs. They resolve process names, check
//! that a PID is alive and walk parent chains so the feedback guard can refuse
//! to capture DuoSound's own process tree or a child of the target process.

use std::collections::HashMap;

use windows::Win32::Foundation::CloseHandle;
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};

/// One process entry from a ToolHelp snapshot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProcessEntry {
    pub pid: u32,
    pub parent_pid: u32,
    pub name: String,
}

fn wide_to_string(wide: &[u16]) -> String {
    let len = wide.iter().position(|c| *c == 0).unwrap_or(wide.len());
    String::from_utf16_lossy(&wide[..len])
}

/// Take a snapshot of every running process. Returns an empty list when the
/// snapshot cannot be created (never panics).
pub fn snapshot_processes() -> Vec<ProcessEntry> {
    let mut entries = Vec::new();
    // SAFETY: the snapshot handle is checked and always closed; the entry
    // structure is initialized with its `dwSize` before each call.
    unsafe {
        let Ok(snapshot) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
            return entries;
        };
        let mut entry = PROCESSENTRY32W {
            dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        if Process32FirstW(snapshot, &mut entry).is_ok() {
            loop {
                entries.push(ProcessEntry {
                    pid: entry.th32ProcessID,
                    parent_pid: entry.th32ParentProcessID,
                    name: wide_to_string(&entry.szExeFile),
                });
                entry.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
                if Process32NextW(snapshot, &mut entry).is_err() {
                    break;
                }
            }
        }
        let _ = CloseHandle(snapshot);
    }
    entries
}

/// The executable name for `pid`, if the process exists.
pub fn process_name(entries: &[ProcessEntry], pid: u32) -> Option<String> {
    entries
        .iter()
        .find(|entry| entry.pid == pid)
        .map(|entry| entry.name.clone())
}

/// True when the process exists in the snapshot.
pub fn process_exists(entries: &[ProcessEntry], pid: u32) -> bool {
    entries.iter().any(|entry| entry.pid == pid)
}

/// Resolve a helper process to the topmost ancestor that has the same
/// executable name (for example a Chrome/Edge audio helper to the browser
/// process). Process loopback includes the target's process tree, so
/// capturing the top-level process also captures its helpers.
pub fn resolve_top_level_pid(entries: &[ProcessEntry], pid: u32) -> u32 {
    let by_pid: HashMap<u32, &ProcessEntry> = entries.iter().map(|e| (e.pid, e)).collect();
    let Some(start) = by_pid.get(&pid) else {
        return pid;
    };
    let root_name = start.name.to_ascii_lowercase();
    let mut current = pid;
    for _ in 0..32 {
        let Some(entry) = by_pid.get(&current) else {
            break;
        };
        let parent = entry.parent_pid;
        if parent == 0 || parent == current || parent <= 4 {
            break;
        }
        let Some(parent_entry) = by_pid.get(&parent) else {
            break;
        };
        if parent_entry.name.to_ascii_lowercase() != root_name {
            break;
        }
        current = parent;
    }
    current
}

/// True when `pid` is `ancestor` itself or one of its descendants.
/// The walk is bounded to 64 hops and stops on cycles.
pub fn is_descendant_or_self(entries: &[ProcessEntry], ancestor: u32, pid: u32) -> bool {
    if ancestor == pid {
        return true;
    }
    if ancestor == 0 || pid == 0 {
        return false;
    }
    let parents: HashMap<u32, u32> = entries
        .iter()
        .map(|entry| (entry.pid, entry.parent_pid))
        .collect();
    let mut current = pid;
    for _ in 0..64 {
        let Some(&parent) = parents.get(&current) else {
            return false;
        };
        if parent == 0 || parent == current {
            return false;
        }
        if parent == ancestor {
            return true;
        }
        current = parent;
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entries() -> Vec<ProcessEntry> {
        vec![
            ProcessEntry {
                pid: 1,
                parent_pid: 0,
                name: "System".into(),
            },
            ProcessEntry {
                pid: 100,
                parent_pid: 1,
                name: "explorer.exe".into(),
            },
            ProcessEntry {
                pid: 200,
                parent_pid: 100,
                name: "duosound.exe".into(),
            },
            ProcessEntry {
                pid: 300,
                parent_pid: 200,
                name: "msedgewebview2.exe".into(),
            },
            ProcessEntry {
                pid: 400,
                parent_pid: 100,
                name: "app.exe".into(),
            },
        ]
    }

    #[test]
    fn descendant_walk_follows_the_parent_chain() {
        let entries = entries();
        assert!(is_descendant_or_self(&entries, 200, 200));
        assert!(is_descendant_or_self(&entries, 200, 300));
        assert!(is_descendant_or_self(&entries, 100, 300));
        assert!(!is_descendant_or_self(&entries, 200, 400));
        assert!(!is_descendant_or_self(&entries, 200, 999));
        assert!(!is_descendant_or_self(&entries, 0, 200));
    }

    #[test]
    fn cycles_do_not_loop_forever() {
        let cyclic = vec![
            ProcessEntry {
                pid: 10,
                parent_pid: 20,
                name: "a".into(),
            },
            ProcessEntry {
                pid: 20,
                parent_pid: 10,
                name: "b".into(),
            },
        ];
        assert!(!is_descendant_or_self(&cyclic, 30, 10));
    }

    #[test]
    fn names_and_existence_come_from_the_snapshot() {
        let entries = entries();
        assert_eq!(process_name(&entries, 200).as_deref(), Some("duosound.exe"));
        assert_eq!(process_name(&entries, 999), None);
        assert!(process_exists(&entries, 400));
        assert!(!process_exists(&entries, 401));
    }

    #[test]
    fn helper_processes_resolve_to_the_same_name_ancestor() {
        let entries = vec![
            ProcessEntry {
                pid: 1,
                parent_pid: 0,
                name: "System".into(),
            },
            ProcessEntry {
                pid: 100,
                parent_pid: 1,
                name: "explorer.exe".into(),
            },
            ProcessEntry {
                pid: 500,
                parent_pid: 100,
                name: "msedge.exe".into(),
            },
            ProcessEntry {
                pid: 510,
                parent_pid: 500,
                name: "msedge.exe".into(),
            },
            ProcessEntry {
                pid: 520,
                parent_pid: 510,
                name: "msedge.exe".into(),
            },
            ProcessEntry {
                pid: 530,
                parent_pid: 500,
                name: "msedgewebview2.exe".into(),
            },
        ];
        assert_eq!(resolve_top_level_pid(&entries, 520), 500);
        assert_eq!(resolve_top_level_pid(&entries, 500), 500);
        // A differently named helper is not merged into the browser root.
        assert_eq!(resolve_top_level_pid(&entries, 530), 530);
        // Unknown PIDs are returned unchanged.
        assert_eq!(resolve_top_level_pid(&entries, 999), 999);
    }

    #[test]
    fn live_snapshot_contains_this_process() {
        let entries = snapshot_processes();
        if entries.is_empty() {
            return; // ToolHelp unavailable in this environment
        }
        let me = std::process::id();
        assert!(
            process_exists(&entries, me),
            "current process missing from snapshot"
        );
        assert!(!process_name(&entries, me).unwrap_or_default().is_empty());
    }
}
