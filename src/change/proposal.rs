use std::collections::HashSet;
use std::path::{Path, PathBuf};

use similar::TextDiff;
use thiserror::Error;

use crate::context::policy::{normalize_rel_path, ContextPolicy, PolicyError};
use crate::provider::{ContextFileSnapshot, FileProposal};

#[derive(Debug, Error)]
pub enum ProposalError {
    #[error(transparent)]
    Policy(#[from] PolicyError),

    #[error("Snapshot awal untuk '{0}' tidak tersedia; usulan tidak dapat dibandingkan.")]
    MissingSnapshot(String),

    #[error("Usulan duplikat untuk '{0}' dalam satu batch ditolak.")]
    DuplicateTarget(String),
}

/// A validated file change proposal bound to the SHA-256 hash of the read snapshot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ValidatedProposal {
    pub relative_path: String,
    pub canonical_path: PathBuf,
    pub snapshot_sha256: String,
    pub original_content: String,
    pub proposed_content: String,
    pub unified_diff: String,
    pub rationale: Option<String>,
    pub is_new_file: bool,
}

/// Validates a model's file proposal against `ContextPolicy` (must be an existing, granted file
/// inside the project root) and builds a unified diff against the read snapshot.
pub fn validate_proposal(
    policy: &ContextPolicy,
    snapshots: &[ContextFileSnapshot],
    proposal: &FileProposal,
) -> Result<ValidatedProposal, ProposalError> {
    let norm = normalize_rel_path(Path::new(&proposal.relative_path));
    let canonical_path = policy.validate_granted_target(&norm)?;

    let snapshot = snapshots
        .iter()
        .find(|s| s.relative_path == norm)
        .ok_or_else(|| ProposalError::MissingSnapshot(norm.clone()))?;

    let diff = TextDiff::from_lines(&snapshot.content, &proposal.proposed_content);
    let unified_diff = diff
        .unified_diff()
        .context_radius(3)
        .header(&format!("a/{norm}"), &format!("b/{norm}"))
        .to_string();

    Ok(ValidatedProposal {
        relative_path: norm,
        canonical_path,
        snapshot_sha256: snapshot.sha256.clone(),
        original_content: snapshot.content.clone(),
        proposed_content: proposal.proposed_content.clone(),
        unified_diff,
        rationale: proposal.rationale.clone(),
        is_new_file: false,
    })
}

/// Partitions a batch of proposals into valid reviewable proposals and rejected targets
/// (strict mode: existing granted files only).
pub fn validate_batch(
    policy: &ContextPolicy,
    snapshots: &[ContextFileSnapshot],
    proposals: &[FileProposal],
) -> (Vec<ValidatedProposal>, Vec<(String, ProposalError)>) {
    validate_batch_with_options(policy, snapshots, proposals, false)
}

/// Validates a batch of proposals with optional opt-in support for creating brand-new files
/// inside the project root (still subject to explicit per-file user approval in `/review`).
pub fn validate_batch_with_options(
    policy: &ContextPolicy,
    snapshots: &[ContextFileSnapshot],
    proposals: &[FileProposal],
    allow_create_new: bool,
) -> (Vec<ValidatedProposal>, Vec<(String, ProposalError)>) {
    let mut valid = Vec::new();
    let mut rejected = Vec::new();
    let mut seen = HashSet::new();
    for p in proposals {
        match validate_proposal(policy, snapshots, p) {
            Ok(v) => {
                if !seen.insert(v.relative_path.clone()) {
                    rejected.push((
                        v.relative_path.clone(),
                        ProposalError::DuplicateTarget(v.relative_path),
                    ));
                } else {
                    valid.push(v);
                }
            }
            Err(err) => {
                if allow_create_new {
                    if let Ok((target_path, norm)) =
                        policy.validate_new_file_target(&p.relative_path)
                    {
                        if !seen.insert(norm.clone()) {
                            rejected.push((
                                norm.clone(),
                                ProposalError::DuplicateTarget(norm),
                            ));
                            continue;
                        }
                        let diff = TextDiff::from_lines("", &p.proposed_content);
                        let unified_diff = diff
                            .unified_diff()
                            .context_radius(3)
                            .header("/dev/null", &format!("b/{norm}"))
                            .to_string();
                        valid.push(ValidatedProposal {
                            relative_path: norm,
                            canonical_path: target_path,
                            snapshot_sha256: String::new(),
                            original_content: String::new(),
                            proposed_content: p.proposed_content.clone(),
                            unified_diff,
                            rationale: p.rationale.clone(),
                            is_new_file: true,
                        });
                        continue;
                    }
                }
                rejected.push((p.relative_path.clone(), err));
            }
        }
    }
    (valid, rejected)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn generates_unified_diff_for_granted_file_and_rejects_ungranted() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("a.rs"), "fn a() {\n    1\n}\n").unwrap();
        fs::write(dir.path().join("b.rs"), "fn b() {}\n").unwrap();

        let mut policy = ContextPolicy::new(dir.path()).unwrap();
        policy.grant_file(Path::new("a.rs")).unwrap();
        let snaps = policy.read_all_granted().unwrap();

        let good = FileProposal {
            relative_path: "a.rs".into(),
            proposed_content: "fn a() {\n    2\n}\n".into(),
            rationale: Some("update return".into()),
        };
        let bad = FileProposal {
            relative_path: "b.rs".into(),
            proposed_content: "fn b() { panic!() }\n".into(),
            rationale: None,
        };

        let (valid, rejected) = validate_batch(&policy, &snaps, &[good, bad]);
        assert_eq!(valid.len(), 1);
        assert!(valid[0].unified_diff.contains("-    1"));
        assert!(valid[0].unified_diff.contains("+    2"));
        assert_eq!(rejected.len(), 1);
        assert_eq!(rejected[0].0, "b.rs");
    }
}
