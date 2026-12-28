//! What the user has allowed for good. OpenCode stores this for each project,
//! and also uses it outside the panel.

use std::path::Path;

use serde::Deserialize;

use super::{ApiError, opencode};

#[derive(Debug, PartialEq, Deserialize)]
pub struct Approval {
    pub id: String,
    /// The kind of permission, such as `shell`.
    pub action: String,
    /// What it covers, such as `git status *`.
    pub resource: String,
}

/// May take a few seconds.
pub fn list(folder: &Path) -> Result<Vec<Approval>, ApiError> {
    let json = opencode::api(folder, &["permission.saved.list"])?;
    parse(&json).ok_or(ApiError::Failed)
}

/// Works at once, even for an agent that is already running.
pub fn remove(folder: &Path, id: &str) -> Result<(), ApiError> {
    if !is_id(id) {
        return Err(ApiError::Failed);
    }
    let param = format!("id={id}");
    opencode::api(folder, &["permission.saved.remove", "--param", &param])?;
    Ok(())
}

fn parse(json: &[u8]) -> Option<Vec<Approval>> {
    #[derive(Deserialize)]
    struct Response {
        data: Vec<Approval>,
    }
    let response: Response = serde_json::from_slice(json).ok()?;
    Some(response.data)
}

/// The ID becomes part of a command line.
fn is_id(id: &str) -> bool {
    !id.is_empty() && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_answer_of_opencode() {
        let json = br#"{"data":[{"id":"psv_1","projectID":"p","action":"shell",
            "resource":"echo *","time":{"created":1,"updated":1}}]}"#;
        let approvals = parse(json).unwrap();
        assert_eq!(approvals[0].resource, "echo *");
        assert_eq!(parse(br#"{"data":[]}"#), Some(Vec::new()));
        assert_eq!(parse(b"error"), None, "not the same as an empty list");
    }

    #[test]
    fn only_passes_on_real_ids() {
        assert!(is_id("psv_2a2da27c5002SFzfauVWu2uB5W"));
        for bad in ["", "a b", "a&calc", "a\"", "../x"] {
            assert!(!is_id(bad), "{bad}");
        }
    }
}
