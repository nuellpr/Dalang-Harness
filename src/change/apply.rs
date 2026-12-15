use std::fs;
use std::io::Write;

use tempfile::NamedTempFile;
use thiserror::Error;

use crate::change::proposal::ValidatedProposal;
use crate::context::policy::{sha256_hex, ContextPolicy, PolicyError};
use crate::provider::DiffDecisionRecord;
use crate::ui::review::{ReviewDecision, ReviewPanelState};

#[derive(Debug, Error)]
pub enum ApplyError {
    #[error(transparent)]
    Policy(#[from] PolicyError),

    #[error("Konflik versi pada '{path}': file berubah di disk setelah diff dibuat (snapshot {expected_sha256}, disk {actual_sha256}). Buat dan tinjau ulang usulan.")]
    Conflict {
        path: String,
        expected_sha256: String,
        actual_sha256: String,
    },

    #[error("Gagal menulis file '{path}': {source}")]
    Io {
        path: String,
        #[source]
        source: std::io::Error,
    },
}

#[derive(Debug)]
pub enum FileApplyOutcome {
    Applied {
        relative_path: String,
        new_sha256: String,
    },
    SkippedRejected {
        relative_path: String,
    },
    SkippedPending {
        relative_path: String,
    },
    Failed {
        relative_path: String,
        error: ApplyError,
    },
}

/// Aggregated per-file apply report so any single-file failure is always explicit.
#[derive(Debug, Default)]
pub struct ApplyReport {
    pub outcomes: Vec<FileApplyOutcome>,
}

/// Snapshot recorded during apply so `/undo` can safely revert without clobbering manual edits.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UndoEntry {
    pub relative_path: String,
    pub previous_content: Option<String>,
    pub applied_sha256: String,
    pub was_new_file: bool,
}

impl ApplyReport {
    pub fn all_accepted_succeeded(&self) -> bool {
        !self
            .outcomes
            .iter()
            .any(|o| matches!(o, FileApplyOutcome::Failed { .. }))
    }

    pub fn applied_files(&self) -> Vec<&str> {
        self.outcomes
            .iter()
            .filter_map(|o| match o {
                FileApplyOutcome::Applied { relative_path, .. } => Some(relative_path.as_str()),
                _ => None,
            })
            .collect()
    }

    pub fn failed_files(&self) -> Vec<(&str, &ApplyError)> {
        self.outcomes
            .iter()
            .filter_map(|o| match o {
                FileApplyOutcome::Failed {
                    relative_path,
                    error,
                } => Some((relative_path.as_str(), error)),
                _ => None,
            })
            .collect()
    }

    pub fn undo_entries(&self, panel: &ReviewPanelState) -> Vec<UndoEntry> {
        let mut entries = Vec::new();
        for o in &self.outcomes {
            if let FileApplyOutcome::Applied {
                relative_path,
                new_sha256,
            } = o
            {
                if let Some(item) = panel
                    .items
                    .iter()
                    .find(|i| &i.proposal.relative_path == relative_path)
                {
                    entries.push(UndoEntry {
                        relative_path: relative_path.clone(),
                        previous_content: if item.proposal.is_new_file {
                            None
                        } else {
                            Some(item.proposal.original_content.clone())
                        },
                        applied_sha256: new_sha256.clone(),
                        was_new_file: item.proposal.is_new_file,
                    });
                }
            }
        }
        entries
    }

    pub fn to_decision_records(&self, panel: &ReviewPanelState) -> Vec<DiffDecisionRecord> {
        panel
            .items
            .iter()
            .map(|item| {
                let applied = self.outcomes.iter().any(|o| {
                    matches!(
                        o,
                        FileApplyOutcome::Applied { relative_path, .. }
                            if relative_path == &item.proposal.relative_path
                    )
                });
                DiffDecisionRecord {
                    relative_path: item.proposal.relative_path.clone(),
                    accepted: item.decision == ReviewDecision::Accepted,
                    applied,
                    snapshot_sha256: item.proposal.snapshot_sha256.clone(),
                }
            })
            .collect()
    }
}

/// Re-validates path + grant (or new-file containment), checks SHA-256 against the snapshot,
/// and replaces or creates the file atomically.
pub fn apply_single_proposal(
    policy: &ContextPolicy,
    proposal: &ValidatedProposal,
) -> Result<String, ApplyError> {
    let target_path = if proposal.is_new_file {
        let (path, _) = policy.validate_new_file_target(&proposal.relative_path)?;
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|source| ApplyError::Io {
                path: proposal.relative_path.clone(),
                source,
            })?;
        }
        path
    } else {
        let canonical = policy.validate_granted_target(&proposal.relative_path)?;
        let current_bytes = fs::read(&canonical).map_err(|source| ApplyError::Io {
            path: proposal.relative_path.clone(),
            source,
        })?;
        let actual_sha256 = sha256_hex(&current_bytes);
        if actual_sha256 != proposal.snapshot_sha256 {
            return Err(ApplyError::Conflict {
                path: proposal.relative_path.clone(),
                expected_sha256: proposal.snapshot_sha256.clone(),
                actual_sha256,
            });
        }
        canonical
    };

    let existing_perms = if !proposal.is_new_file {
        Some(
            fs::metadata(&target_path)
                .map_err(|source| ApplyError::Io {
                    path: proposal.relative_path.clone(),
                    source,
                })?
                .permissions(),
        )
    } else {
        None
    };

    let parent = target_path.parent().ok_or_else(|| ApplyError::Io {
        path: proposal.relative_path.clone(),
        source: std::io::Error::other("File tidak memiliki direktori induk"),
    })?;

    let mut temp = NamedTempFile::new_in(parent).map_err(|source| ApplyError::Io {
        path: proposal.relative_path.clone(),
        source,
    })?;
    temp.write_all(proposal.proposed_content.as_bytes())
        .map_err(|source| ApplyError::Io {
            path: proposal.relative_path.clone(),
            source,
        })?;
    temp.as_file().sync_all().map_err(|source| ApplyError::Io {
        path: proposal.relative_path.clone(),
        source,
    })?;

    if proposal.is_new_file {
        temp.persist_noclobber(&target_path)
            .map_err(|e| ApplyError::Io {
                path: proposal.relative_path.clone(),
                source: e.error,
            })?;
    } else {
        #[cfg(unix)]
        if let Some(ref perms) = existing_perms {
            let _ = temp.as_file().set_permissions(perms.clone());
        }
        #[cfg(windows)]
        #[allow(clippy::permissions_set_readonly_false)]
        if let Some(ref perms) = existing_perms {
            if perms.readonly() {
                let mut writable = perms.clone();
                writable.set_readonly(false);
                let _ = fs::set_permissions(&target_path, writable);
            }
        }
        temp.persist(&target_path).map_err(|e| ApplyError::Io {
            path: proposal.relative_path.clone(),
            source: e.error,
        })?;
        #[cfg(windows)]
        if let Some(perms) = existing_perms {
            let _ = fs::set_permissions(&target_path, perms);
        }
    }

    Ok(sha256_hex(proposal.proposed_content.as_bytes()))
}

/// Reverts previously applied files ONLY if ALL entries' current disk SHA-256 still match `applied_sha256`.
pub fn undo_applied_changes(
    policy: &ContextPolicy,
    entries: &[UndoEntry],
) -> Result<Vec<String>, ApplyError> {
    let mut validated = Vec::with_capacity(entries.len());
    for entry in entries {
        let (canonical, _) =
            policy.validate_candidate(std::path::Path::new(&entry.relative_path))?;
        let current_bytes = fs::read(&canonical).map_err(|source| ApplyError::Io {
            path: entry.relative_path.clone(),
            source,
        })?;
        let actual_sha256 = sha256_hex(&current_bytes);
        if actual_sha256 != entry.applied_sha256 {
            return Err(ApplyError::Conflict {
                path: entry.relative_path.clone(),
                expected_sha256: entry.applied_sha256.clone(),
                actual_sha256,
            });
        }
        let perms = fs::metadata(&canonical)
            .map_err(|source| ApplyError::Io {
                path: entry.relative_path.clone(),
                source,
            })?
            .permissions();
        validated.push((canonical, perms, entry));
    }

    let mut reverted = Vec::with_capacity(validated.len());
    for (canonical, perms, entry) in validated {
        if entry.was_new_file {
            #[cfg(windows)]
            #[allow(clippy::permissions_set_readonly_false)]
            if perms.readonly() {
                let mut writable = perms.clone();
                writable.set_readonly(false);
                let _ = fs::set_permissions(&canonical, writable);
            }
            fs::remove_file(&canonical).map_err(|source| ApplyError::Io {
                path: entry.relative_path.clone(),
                source,
            })?;
        } else if let Some(prev) = &entry.previous_content {
            let parent = canonical.parent().ok_or_else(|| ApplyError::Io {
                path: entry.relative_path.clone(),
                source: std::io::Error::other("File tidak memiliki direktori induk"),
            })?;
            let mut temp = NamedTempFile::new_in(parent).map_err(|source| ApplyError::Io {
                path: entry.relative_path.clone(),
                source,
            })?;
            temp.write_all(prev.as_bytes())
                .map_err(|source| ApplyError::Io {
                    path: entry.relative_path.clone(),
                    source,
                })?;
            temp.as_file().sync_all().map_err(|source| ApplyError::Io {
                path: entry.relative_path.clone(),
                source,
            })?;
            #[cfg(unix)]
            {
                let _ = temp.as_file().set_permissions(perms.clone());
            }
            #[cfg(windows)]
            #[allow(clippy::permissions_set_readonly_false)]
            if perms.readonly() {
                let mut writable = perms.clone();
                writable.set_readonly(false);
                let _ = fs::set_permissions(&canonical, writable);
            }
            temp.persist(&canonical).map_err(|e| ApplyError::Io {
                path: entry.relative_path.clone(),
                source: e.error,
            })?;
            #[cfg(windows)]
            {
                let _ = fs::set_permissions(&canonical, perms);
            }
        }
        reverted.push(entry.relative_path.clone());
    }
    Ok(reverted)
}

/// Applies ONLY proposals marked `ReviewDecision::Accepted` in `panel`.
pub fn apply_reviewed_changes(policy: &ContextPolicy, panel: &ReviewPanelState) -> ApplyReport {
    let mut report = ApplyReport::default();
    for item in &panel.items {
        let rel = item.proposal.relative_path.clone();
        match item.decision {
            ReviewDecision::Accepted => match apply_single_proposal(policy, &item.proposal) {
                Ok(new_sha256) => report.outcomes.push(FileApplyOutcome::Applied {
                    relative_path: rel,
                    new_sha256,
                }),
                Err(error) => report.outcomes.push(FileApplyOutcome::Failed {
                    relative_path: rel,
                    error,
                }),
            },
            ReviewDecision::Rejected => {
                report
                    .outcomes
                    .push(FileApplyOutcome::SkippedRejected { relative_path: rel });
            }
            ReviewDecision::Pending => {
                report
                    .outcomes
                    .push(FileApplyOutcome::SkippedPending { relative_path: rel });
            }
        }
    }
    report
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::change::proposal::validate_batch;
    use crate::provider::FileProposal;
    use std::path::Path;

    #[test]
    fn detects_conflict_when_disk_changes_after_snapshot() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("x.txt");
        fs::write(&file, "v1\n").unwrap();

        let mut policy = ContextPolicy::new(dir.path()).unwrap();
        policy.grant_file(Path::new("x.txt")).unwrap();
        let snaps = policy.read_all_granted().unwrap();

        let (valid, _) = validate_batch(
            &policy,
            &snaps,
            &[FileProposal {
                relative_path: "x.txt".into(),
                proposed_content: "v2-ai\n".into(),
                rationale: None,
            }],
        );
        let mut panel = ReviewPanelState::new(valid, vec![]);
        panel.accept_current();

        // User edits file externally before confirming apply.
        fs::write(&file, "v2-human\n").unwrap();

        let report = apply_reviewed_changes(&policy, &panel);
        assert!(!report.all_accepted_succeeded());
        assert_eq!(report.failed_files().len(), 1);
        assert!(matches!(
            report.failed_files()[0].1,
            ApplyError::Conflict { .. }
        ));
        assert_eq!(fs::read_to_string(&file).unwrap(), "v2-human\n");
    }

    #[test]
    fn creates_new_file_and_reverts_cleanly_with_undo() {
        let dir = tempfile::tempdir().unwrap();
        let existing = dir.path().join("old.txt");
        fs::write(&existing, "before\n").unwrap();

        let mut policy = ContextPolicy::new(dir.path()).unwrap();
        policy.grant_file(Path::new("old.txt")).unwrap();
        let snaps = policy.read_all_granted().unwrap();

        let (valid, blocked) = crate::change::proposal::validate_batch_with_options(
            &policy,
            &snaps,
            &[
                FileProposal {
                    relative_path: "old.txt".into(),
                    proposed_content: "after\n".into(),
                    rationale: None,
                },
                FileProposal {
                    relative_path: "sub/new.txt".into(),
                    proposed_content: "brand new\n".into(),
                    rationale: None,
                },
            ],
            true,
        );
        assert!(blocked.is_empty());
        assert_eq!(valid.len(), 2);

        let mut panel = ReviewPanelState::new(valid, blocked);
        panel.set_decision("old.txt", ReviewDecision::Accepted);
        panel.set_decision("sub/new.txt", ReviewDecision::Accepted);

        let report = apply_reviewed_changes(&policy, &panel);
        assert!(report.all_accepted_succeeded());
        assert_eq!(fs::read_to_string(&existing).unwrap(), "after\n");
        assert_eq!(
            fs::read_to_string(dir.path().join("sub/new.txt")).unwrap(),
            "brand new\n"
        );

        let undo = report.undo_entries(&panel);
        let reverted = undo_applied_changes(&policy, &undo).unwrap();
        assert_eq!(reverted.len(), 2);
        assert_eq!(fs::read_to_string(&existing).unwrap(), "before\n");
        assert!(!dir.path().join("sub/new.txt").exists());
    }

    #[test]
    fn undo_prevalidates_all_entries_before_mutating_disk() {
        let dir = tempfile::tempdir().unwrap();
        let a = dir.path().join("a.txt");
        let b = dir.path().join("b.txt");
        fs::write(&a, "a1\n").unwrap();
        fs::write(&b, "b1\n").unwrap();

        let mut policy = ContextPolicy::new(dir.path()).unwrap();
        policy.grant_file(Path::new("a.txt")).unwrap();
        policy.grant_file(Path::new("b.txt")).unwrap();
        let snaps = policy.read_all_granted().unwrap();

        let (valid, blocked) = crate::change::proposal::validate_batch_with_options(
            &policy,
            &snaps,
            &[
                FileProposal {
                    relative_path: "a.txt".into(),
                    proposed_content: "a2\n".into(),
                    rationale: None,
                },
                FileProposal {
                    relative_path: "b.txt".into(),
                    proposed_content: "b2\n".into(),
                    rationale: None,
                },
                FileProposal {
                    relative_path: "a.txt".into(),
                    proposed_content: "a3\n".into(),
                    rationale: None,
                },
            ],
            false,
        );
        assert_eq!(valid.len(), 2);
        assert_eq!(blocked.len(), 1);

        let mut panel = ReviewPanelState::new(valid, blocked);
        panel.set_decision("a.txt", ReviewDecision::Accepted);
        panel.set_decision("b.txt", ReviewDecision::Accepted);
        let report = apply_reviewed_changes(&policy, &panel);
        assert!(report.all_accepted_succeeded());

        // External edit to b.txt after apply
        fs::write(&b, "b-external\n").unwrap();
        let undo = report.undo_entries(&panel);
        let err = undo_applied_changes(&policy, &undo).unwrap_err();
        assert!(matches!(err, ApplyError::Conflict { .. }));
        // a.txt must NOT have been reverted since b.txt conflicted
        assert_eq!(fs::read_to_string(&a).unwrap(), "a2\n");
    }

    #[test]
    fn undo_handles_readonly_files_on_windows_and_unix() {
        let dir = tempfile::tempdir().unwrap();
        let existing = dir.path().join("ro.txt");
        fs::write(&existing, "before\n").unwrap();

        let mut ro_perms = fs::metadata(&existing).unwrap().permissions();
        ro_perms.set_readonly(true);
        fs::set_permissions(&existing, ro_perms).unwrap();

        let mut policy = ContextPolicy::new(dir.path()).unwrap();
        policy.grant_file(Path::new("ro.txt")).unwrap();
        let snaps = policy.read_all_granted().unwrap();

        let (valid, blocked) = crate::change::proposal::validate_batch_with_options(
            &policy,
            &snaps,
            &[
                FileProposal {
                    relative_path: "ro.txt".into(),
                    proposed_content: "after\n".into(),
                    rationale: None,
                },
                FileProposal {
                    relative_path: "new_ro.txt".into(),
                    proposed_content: "fresh\n".into(),
                    rationale: None,
                },
            ],
            true,
        );
        assert!(blocked.is_empty());

        let mut panel = ReviewPanelState::new(valid, blocked);
        panel.set_decision("ro.txt", ReviewDecision::Accepted);
        panel.set_decision("new_ro.txt", ReviewDecision::Accepted);
        let report = apply_reviewed_changes(&policy, &panel);
        assert!(report.all_accepted_succeeded());

        let new_path = dir.path().join("new_ro.txt");
        let mut new_perms = fs::metadata(&new_path).unwrap().permissions();
        new_perms.set_readonly(true);
        fs::set_permissions(&new_path, new_perms).unwrap();

        let undo = report.undo_entries(&panel);
        let reverted = undo_applied_changes(&policy, &undo).unwrap();
        assert_eq!(reverted.len(), 2);
        assert_eq!(fs::read_to_string(&existing).unwrap(), "before\n");
        assert!(!new_path.exists());

        // Clear readonly before tempdir cleanup.
        #[allow(clippy::permissions_set_readonly_false)]
        {
            let mut cleanup_perms = fs::metadata(&existing).unwrap().permissions();
            cleanup_perms.set_readonly(false);
            let _ = fs::set_permissions(&existing, cleanup_perms);
        }
    }
}
